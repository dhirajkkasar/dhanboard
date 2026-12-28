//! `tools/login_agent.sh` finds the server beside itself, as in a download, and otherwise in
//! the repository's `target/release`, with the same label and working folder as before.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // a test file

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/login_agent.sh");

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

/// The script copied to `at`, run with `where`: its label, server and folder lines.
fn where_from(at: &Path) -> String {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::copy(SCRIPT, at).unwrap();
    let out = Command::new("sh").arg(at).arg("where").output().unwrap();
    assert!(
        out.status.success(),
        "where failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_download_uses_the_server_and_folder_beside_the_script() {
    let dir = scratch("download");
    fake_server(&dir.join("dhanboard-server"));
    let shown = where_from(&dir.join("login_agent.sh"));
    assert_eq!(
        shown,
        format!(
            "Label: local.dhanboard.server\nServer: {0}/dhanboard-server\nFolder: {0}\n",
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
            "Label: local.dhanboard.server\nServer: {0}/target/release/dhanboard-server\nFolder: {0}\n",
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
