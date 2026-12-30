//! Starting at login, through the script that comes with a download: `login_agent.sh` on macOS
//! and Linux, `login_task.ps1` on Windows. Only the script in the server's own folder is run,
//! with one of three fixed words: nothing a page sends reaches it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use dhan_ports::{LoginStatus, StartAtLogin};

const SCRIPT: &str = if cfg!(windows) {
    "login_task.ps1"
} else {
    "login_agent.sh"
};
/// `PowerShell` can take several seconds to start.
const WAIT: Duration = Duration::from_secs(30);

const OTHER: &str =
    "Dhanboard in another folder starts at login now. Turning this on starts this one instead.";
const GUARDED: &str = "Dhanboard is in Downloads, Desktop or Documents, where macOS may not let it start at login. Move its folder, for example into your home folder, and start it from there first.";
const NO_SYSTEMD: &str =
    "This computer has no systemd user services, which starting at login needs here.";
const FAILED: &str = "Your computer did not allow the change.";

/// The script of the download the server runs from.
#[derive(Clone, Debug)]
pub struct LoginScript {
    script: PathBuf,
}

impl LoginScript {
    /// The one in `folder`; `None` when there is none, as in Docker or a source build.
    #[must_use]
    pub fn beside(folder: &Path) -> Option<LoginScript> {
        let script = folder.join(SCRIPT);
        script.is_file().then_some(LoginScript { script })
    }

    fn run(&self, word: &str) -> std::io::Result<Output> {
        let mut command = command(&self.script);
        let mut child = command
            .arg(word)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let start = Instant::now();
        while child.try_wait()?.is_none() {
            if start.elapsed() > WAIT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        // The script says a few lines at most, which the pipe holds.
        child.wait_with_output()
    }
}

#[cfg(not(windows))]
fn command(script: &Path) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg(script);
    c
}

#[cfg(windows)]
fn command(script: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    /// No console window flashes up.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut c = Command::new("powershell.exe");
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(script)
    .creation_flags(CREATE_NO_WINDOW);
    c
}

/// What the script's `status` says.
fn read(said: &str) -> LoginStatus {
    let mut lines = said.lines().map(str::trim);
    let (available, on, note) = match lines.next() {
        Some("on") => (true, true, None),
        Some("off") => (true, false, None),
        Some("other") => (true, false, Some(OTHER)),
        Some("unavailable") => (false, false, Some(NO_SYSTEMD)),
        _ => (
            false,
            false,
            Some("Whether Dhanboard starts at login could not be read."),
        ),
    };
    let guarded = lines.any(|l| l == "protected");
    LoginStatus {
        available,
        on,
        note: if guarded { Some(GUARDED) } else { note }.map(str::to_owned),
    }
}

impl StartAtLogin for LoginScript {
    fn status(&self) -> LoginStatus {
        match self.run("status") {
            Ok(out) if out.status.success() => read(&String::from_utf8_lossy(&out.stdout)),
            Ok(out) => {
                tracing::warn!(said = %String::from_utf8_lossy(&out.stderr), "the login script failed");
                read("")
            }
            Err(error) => {
                tracing::warn!(%error, "the login script did not run");
                read("")
            }
        }
    }

    fn set(&self, on: bool) -> Result<(), String> {
        let out = self
            .run(if on { "enable" } else { "disable" })
            .map_err(|error| {
                tracing::warn!(%error, "the login script did not run");
                FAILED.to_owned()
            })?;
        if out.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        tracing::warn!(said, "the login script failed");
        // PowerShell adds where in the script it stopped, which helps nobody on a page.
        Err(if said.is_empty() || cfg!(windows) {
            FAILED.to_owned()
        } else {
            said
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_script_says_is_read() {
        assert!(read("on\r\n").on);
        assert_eq!(
            read("off\n"),
            LoginStatus {
                available: true,
                ..LoginStatus::default()
            }
        );
        assert_eq!(read("other\n").note.as_deref(), Some(OTHER));
        assert!(!read("other\n").on);
        let guarded = read("on\nprotected\n");
        assert!(guarded.on);
        assert_eq!(guarded.note.as_deref(), Some(GUARDED));
        for lost in ["", "unavailable\n", "odd\n"] {
            let s = read(lost);
            assert!(!s.available && !s.on && s.note.is_some(), "{lost}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_script_beside_the_server_is_run() {
        let dir = std::env::temp_dir().join(format!("login-script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        assert!(LoginScript::beside(&dir).is_none());
        std::fs::write(
            dir.join(SCRIPT),
            "cd \"$(dirname \"$0\")\"\ncase $1 in status) cat now;; enable) echo on > now;; disable) echo 'No room.' >&2; exit 1;; esac\n",
        )
        .expect("script");
        let s = LoginScript::beside(&dir).expect("found");
        assert!(!s.status().available, "a script that fails");
        s.set(true).expect("on");
        assert!(s.status().on);
        assert_eq!(s.set(false), Err("No room.".to_owned()));
        std::fs::remove_dir_all(dir).expect("removed");
    }
}
