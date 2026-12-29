//! `tools/login_task.ps1`, the Windows Task Scheduler entry: it finds the server beside itself,
//! as in a download, and otherwise in the repository's `target\release`; and what the task runs
//! holds every path as text, whatever the folder is called.
#![cfg(windows)]
#![allow(clippy::unwrap_used)] // a test file

use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/login_task.ps1");

/// A new empty folder of this test's own.
fn scratch(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder =
        std::env::temp_dir().join(format!("login-task-{name}-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // Its full name, as PowerShell gives it: the temporary folder can be a short name such as
    // C:\Users\RUNNER~1.
    let full = std::fs::canonicalize(&folder).unwrap();
    let shown = full.to_string_lossy();
    PathBuf::from(shown.strip_prefix(r"\\?\").unwrap_or(&shown))
}

/// The script copied to `at`, run with `command` in Windows PowerShell, its output in UTF-8 (a
/// console's own code page has no curly quotes). The path and command go in the environment.
fn output_from(at: &Path, command: &str) -> std::process::Output {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::copy(SCRIPT, at).unwrap();
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
             & $env:DHAN_TEST_SCRIPT $env:DHAN_TEST_COMMAND; exit $LASTEXITCODE",
        ])
        .env("DHAN_TEST_SCRIPT", at)
        .env("DHAN_TEST_COMMAND", command)
        .output()
        .unwrap()
}

/// The script copied to `at`, run with `command`: what it printed.
fn run_from(at: &Path, command: &str) -> String {
    let out = output_from(at, command);
    assert!(
        out.status.success(),
        "{command} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn a_download_uses_the_server_and_folder_beside_the_script() {
    let dir = scratch("download");
    std::fs::write(dir.join("dhanboard-server.exe"), "").unwrap();
    let shown = run_from(&dir.join("login_task.ps1"), "where");
    assert_eq!(
        shown,
        format!(
            "Task: Dhanboard server\nServer: {0}\\dhanboard-server.exe\nFolder: {0}\n",
            dir.display()
        )
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_repository_uses_target_release_and_the_repository_folder() {
    let repo = scratch("repo");
    let shown = run_from(&repo.join("tools").join("login_task.ps1"), "where");
    assert!(
        shown.contains(&format!(
            "Server: {}\\target\\release\\dhanboard-server.exe\n",
            repo.display()
        )),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("Folder: {}\n", repo.display())),
        "{shown}"
    );
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn the_task_holds_each_path_as_text_and_turns_the_schedule_on() {
    let dir = scratch("it's $(here)");
    std::fs::write(dir.join("dhanboard-server.exe"), "").unwrap();
    let run = run_from(&dir.join("login_task.ps1"), "command");
    let quoted = dir.display().to_string().replace('\'', "''");
    assert!(
        run.starts_with("$env:INBOX_SYNC_ENABLED = '1'; $env:EPF_AUTOFILL_ON_STARTUP = '1'; "),
        "{run}"
    );
    assert!(
        run.contains(&format!("Set-Location -LiteralPath '{quoted}';")),
        "{run}"
    );
    assert!(
        run.contains(&format!("& '{quoted}\\dhanboard-server.exe' *>> '")),
        "{run}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn curly_quotes_in_a_folder_name_stay_text_too() {
    // PowerShell reads ‘ ’ ‚ ‛ as single quotes as well: each is doubled like '.
    let dir = scratch("Ravi’s ‘apps’ ‚x‛");
    std::fs::write(dir.join("dhanboard-server.exe"), "").unwrap();
    let run = run_from(&dir.join("login_task.ps1"), "command");
    let mut quoted = String::new();
    for c in dir.display().to_string().chars() {
        quoted.push(c);
        if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
            quoted.push(c);
        }
    }
    assert!(
        run.contains(&format!("Set-Location -LiteralPath '{quoted}';")),
        "{run}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_with_a_percent_sign_is_refused_before_anything_is_registered() {
    let dir = scratch("per%cent%");
    std::fs::write(dir.join("dhanboard-server.exe"), "").unwrap();
    let out = output_from(&dir.join("login_task.ps1"), "install");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot hold"));
    std::fs::remove_dir_all(&dir).unwrap();
}
