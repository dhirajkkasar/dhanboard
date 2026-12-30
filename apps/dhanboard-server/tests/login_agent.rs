//! `tools/login_agent.sh` finds the server beside itself, as in a download, and otherwise in
//! the repository's `target/release`, with the same label and working folder as before. On
//! macOS it is a login agent, on Linux a systemd user service.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // a test file

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/login_agent.sh");

/// What starts the server at login: the macOS login agent, or the Linux user service.
const LABEL: &str = if cfg!(target_os = "macos") {
    "local.dhanboard.server"
} else {
    "dhanboard.service"
};

/// A new empty folder of this test's own.
fn scratch(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder =
        std::env::temp_dir().join(format!("login-agent-{name}-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A stand-in server program at `path`, which the script only looks at.
fn fake_server(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The script copied to `at`, run with `command`: whether it succeeded, what it printed and
/// what it said went wrong.
fn run_from(at: &Path, command: &str) -> (bool, String, String) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::copy(SCRIPT, at).unwrap();
    let out = Command::new("sh").arg(at).arg(command).output().unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// The script copied to `at`, run with `where`: its label, server and folder lines.
fn where_from(at: &Path) -> String {
    let (ok, out, err) = run_from(at, "where");
    assert!(ok, "where failed: {err}");
    out
}

#[test]
fn a_download_uses_the_server_and_folder_beside_the_script() {
    let dir = scratch("download");
    fake_server(&dir.join("dhanboard-server"));
    let shown = where_from(&dir.join("login_agent.sh"));
    assert_eq!(
        shown,
        format!(
            "Label: {LABEL}\nServer: {0}/dhanboard-server\nFolder: {0}\n",
            dir.display()
        )
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_repository_keeps_target_release_and_the_repository_folder() {
    let repo = scratch("repo");
    fake_server(&repo.join("target/release/dhanboard-server"));
    let shown = where_from(&repo.join("tools/login_agent.sh"));
    assert_eq!(
        shown,
        format!(
            "Label: {LABEL}\nServer: {0}/target/release/dhanboard-server\nFolder: {0}\n",
            repo.display()
        )
    );
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_repository_without_a_build_still_points_at_target_release() {
    let repo = scratch("unbuilt");
    let shown = where_from(&repo.join("tools/login_agent.sh"));
    assert!(shown.contains(&format!(
        "Server: {}/target/release/dhanboard-server\n",
        repo.display()
    )));
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_server_that_cannot_run_is_not_taken_from_beside_the_script() {
    // A file named like the server but not executable is not a download.
    let repo = scratch("notexec");
    std::fs::create_dir_all(repo.join("tools")).unwrap();
    std::fs::write(repo.join("tools/dhanboard-server"), "").unwrap();
    let shown = where_from(&repo.join("tools/login_agent.sh"));
    assert!(shown.contains(&format!("Folder: {}\n", repo.display())));
    std::fs::remove_dir_all(&repo).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn the_linux_service_runs_the_server_in_its_folder_with_the_schedule_on() {
    let dir = scratch("unit with space");
    fake_server(&dir.join("dhanboard-server"));
    let (ok, unit, err) = run_from(&dir.join("login_agent.sh"), "unit");
    assert!(ok, "unit failed: {err}");
    let d = dir.display();
    for line in [
        "[Service]".to_owned(),
        format!("WorkingDirectory={d}"),
        format!("ExecStart=\"{d}/dhanboard-server\""),
        "Environment=INBOX_SYNC_ENABLED=1".to_owned(),
        "Environment=EPF_AUTOFILL_ON_STARTUP=1".to_owned(),
        "Restart=on-failure".to_owned(),
        "WantedBy=default.target".to_owned(),
    ] {
        assert!(
            unit.lines().any(|l| l == line),
            "{line} missing from:\n{unit}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_folder_the_service_file_cannot_hold_is_refused() {
    for name in ["per%cent", "dol$lar", "a${HOME}b", "quo\"te", "back\\slash"] {
        let dir = scratch(name);
        fake_server(&dir.join("dhanboard-server"));
        let (ok, unit, err) = run_from(&dir.join("login_agent.sh"), "unit");
        assert!(!ok, "{name}: {unit}");
        assert!(err.contains("cannot hold"), "{name}: {err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// `login_agent.sh` in a download at `dir`, with `home` as the home folder and stand-ins for
/// launchctl and systemctl: this computer's own login items are never touched.
fn at_login(dir: &Path, home: &Path, command: &str) -> (bool, String, String) {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let kept = home.join("enabled");
    let called = home.join("called");
    for (name, body) in [
        (
            "launchctl",
            format!("echo \"$@\" >> '{}'", called.display()),
        ),
        (
            "systemctl",
            format!(
                "echo \"$@\" >> '{1}'\ncase \"$*\" in\n*is-enabled*) [ -e '{0}' ] ;;\n*enable*--now*) exit 9 ;;\n*disable*) rm -f '{0}' ;;\n*enable*) touch '{0}' ;;\nesac",
                kept.display(),
                called.display()
            ),
        ),
    ] {
        fake_server(&bin.join(name));
        std::fs::write(bin.join(name), format!("#!/bin/sh\n{body}\n")).unwrap();
    }
    std::fs::copy(SCRIPT, dir.join("login_agent.sh")).unwrap();
    let out = Command::new("/bin/sh")
        .arg(dir.join("login_agent.sh"))
        .arg(command)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn enable_and_disable_change_the_next_login_only() {
    let dir = scratch("enable");
    let home = scratch("enable-home");
    fake_server(&dir.join("dhanboard-server"));
    let status = |dir: &Path| at_login(dir, &home, "status").1;
    assert_eq!(status(&dir), "off\n");
    let (ok, _, err) = at_login(&dir, &home, "enable");
    assert!(ok, "{err}");
    assert_eq!(status(&dir), "on\n");

    // The same page in another folder: it is that one that starts.
    let other = scratch("enable-other");
    fake_server(&other.join("dhanboard-server"));
    assert_eq!(status(&other), "other\n");

    let (ok, _, err) = at_login(&dir, &home, "disable");
    assert!(ok, "{err}");
    assert_eq!(status(&dir), "off\n");
    // Nothing was started or stopped.
    let called = std::fs::read_to_string(home.join("called")).unwrap_or_default();
    for word in ["bootstrap", "bootout", "--now", " start", " stop"] {
        assert!(!called.contains(word), "{word}: {called}");
    }
    for folder in [dir, home, other] {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn status_says_when_macos_guards_the_folder() {
    let home = scratch("guarded");
    let dir = home.join("Downloads/dhanboard");
    fake_server(&dir.join("dhanboard-server"));
    assert_eq!(at_login(&dir, &home, "status").1, "off\nprotected\n");
    std::fs::remove_dir_all(home).unwrap();
}
