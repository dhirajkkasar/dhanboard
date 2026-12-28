//! A notification on this computer, for something that needs the user: on macOS through
//! `osascript`, on Linux through `notify-send` (libnotify), on Windows as a toast shown by
//! Windows `PowerShell`. The text is always passed as arguments or in the environment, never put
//! into a script. Showing it may fail (no desktop, the program missing, the user's settings):
//! that is never an error, and a job waits for it a few seconds at most.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dhan_ports::Notifier;

const WAIT: Duration = Duration::from_secs(10);

#[cfg(target_os = "macos")]
const SCRIPT: &str =
    "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";

/// Builds the toast in `$toast`, from `DHANBOARD_NOTE_TITLE` and `DHANBOARD_NOTE_TEXT`, as text
/// nodes: nothing in them is read as XML or as script.
#[cfg(any(windows, test))]
const TOAST: &str = r"$ErrorActionPreference = 'Stop'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null
$xml = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$text = $xml.GetElementsByTagName('text')
$text.Item(0).AppendChild($xml.CreateTextNode($env:DHANBOARD_NOTE_TITLE)) > $null
$text.Item(1).AppendChild($xml.CreateTextNode($env:DHANBOARD_NOTE_TEXT)) > $null
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
";

/// Shows `$toast` as Windows `PowerShell`'s own: an app needs a registered ID to show one.
#[cfg(any(windows, test))]
const SHOW: &str = r"$app = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($app).Show($toast)
";

/// Notifications on this computer; where there is no way to show one, nothing happens.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemNotifier;

impl Notifier for SystemNotifier {
    fn notify(&self, title: &str, message: &str) {
        if let Some(command) = command(title, message) {
            show(command);
        }
    }
}

/// What shows a notification here.
#[cfg_attr(
    any(unix, windows),
    expect(
        clippy::unnecessary_wraps,
        reason = "None on systems with no way to notify"
    )
)]
fn command(title: &str, message: &str) -> Option<Command> {
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("osascript");
        c.args(["-e", SCRIPT, title, message]);
        Some(c)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// No console window flashes up.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("{TOAST}{SHOW}"),
        ])
        .env("DHANBOARD_NOTE_TITLE", title)
        .env("DHANBOARD_NOTE_TEXT", message)
        .creation_flags(CREATE_NO_WINDOW);
        Some(c)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut c = Command::new("notify-send");
        // `--`: a title starting with a dash is still text. Many notification servers read the
        // body as markup, and the text can hold a mail server's words: they stay text.
        c.args(["--app-name=Dhanboard", "--", title, &plain(message)]);
        Some(c)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (title, message);
        None
    }
}

/// Text as notification markup reads it as text.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn show(mut command: Command) {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        // The program is missing: nothing to show it with.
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

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: &str = "-n <b>Dhanboard</b> & 'more'";
    const TEXT: &str = "$(whoami) \"quoted\" `tick`";

    #[cfg(any(unix, windows))]
    fn args(c: &Command) -> Vec<String> {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_passes_the_text_as_its_own_arguments() {
        let c = command(TITLE, TEXT).unwrap();
        assert_eq!(c.get_program(), "notify-send");
        assert_eq!(args(&c), ["--app-name=Dhanboard", "--", TITLE, TEXT]);
        let marked = command(TITLE, "<a href=\"x\">here</a> & more").unwrap();
        assert_eq!(
            args(&marked)[3],
            "&lt;a href=\"x\"&gt;here&lt;/a&gt; &amp; more"
        );
    }

    #[test]
    fn markup_stays_text() {
        assert_eq!(plain("a < b && c > d"), "a &lt; b &amp;&amp; c &gt; d");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_passes_the_text_as_its_own_arguments() {
        let c = command(TITLE, TEXT).unwrap();
        assert_eq!(c.get_program(), "osascript");
        assert_eq!(args(&c)[2..], [TITLE, TEXT]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_passes_the_text_in_the_environment_only() {
        use std::ffi::OsStr;
        let c = command(TITLE, TEXT).unwrap();
        assert_eq!(c.get_program(), "powershell.exe");
        assert!(
            args(&c)
                .iter()
                .all(|a| !a.contains("Dhanboard</b>") && !a.contains("whoami"))
        );
        let env: Vec<(&OsStr, Option<&OsStr>)> = c.get_envs().collect();
        assert!(env.contains(&(OsStr::new("DHANBOARD_NOTE_TITLE"), Some(OsStr::new(TITLE)))));
        assert!(env.contains(&(OsStr::new("DHANBOARD_NOTE_TEXT"), Some(OsStr::new(TEXT)))));
    }

    /// Builds the toast for real, without showing it, and reads back its XML: the text is in
    /// it as text, escaped, and ran as nothing.
    #[cfg(windows)]
    #[test]
    fn the_windows_toast_holds_the_text_as_text() {
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("{TOAST}$toast.Content.GetXml()"),
            ])
            .env("DHANBOARD_NOTE_TITLE", TITLE)
            .env("DHANBOARD_NOTE_TEXT", TEXT)
            .output()
            .unwrap();
        let xml = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{xml} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            xml.contains("-n &lt;b&gt;Dhanboard&lt;/b&gt; &amp; 'more'"),
            "{xml}"
        );
        assert!(xml.contains("$(whoami)"), "{xml}");
        assert!(xml.contains("`tick`"), "{xml}");
    }

    #[test]
    fn the_toast_script_holds_no_text_of_its_own_making() {
        // The only text that reaches the toast comes from the two variables.
        assert_eq!(TOAST.matches("CreateTextNode(").count(), 2);
        assert!(TOAST.contains("CreateTextNode($env:DHANBOARD_NOTE_TITLE)"));
        assert!(TOAST.contains("CreateTextNode($env:DHANBOARD_NOTE_TEXT)"));
        assert!(SHOW.contains(".Show($toast)"));
    }

    #[test]
    fn a_missing_program_is_no_error() {
        show(Command::new("dhanboard-no-such-program"));
    }
}
