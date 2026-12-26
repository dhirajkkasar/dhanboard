//! A macOS notification, for something that needs the user. The text is passed as
//! arguments, never put into the script.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dhan_ports::Notifier;

const SCRIPT: &str =
    "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
const WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default)]
pub struct MacNotifier;

impl Notifier for MacNotifier {
    fn notify(&self, title: &str, message: &str) {
        let Ok(mut child) = Command::new("osascript")
            .args(["-e", SCRIPT, title, message])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            // Not on a Mac, or osascript is missing: nothing to show it with.
            return;
        };
        let start = Instant::now();
        while start.elapsed() < WAIT {
            if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}
