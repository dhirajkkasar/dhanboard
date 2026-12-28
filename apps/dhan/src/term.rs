//! The terminal: lines out, answers in.

use std::io::{BufRead, IsTerminal, Write};

/// Where a command writes and asks. Tests give it a script.
pub trait Term {
    /// Writes one line.
    fn say(&mut self, line: &str);
    /// Whether someone is there to answer.
    fn interactive(&self) -> bool;
    /// A line typed after `prompt`; `None` at the end of input.
    fn ask(&mut self, prompt: &str) -> Option<String>;
    /// As [`Term::ask`], without showing what is typed.
    fn secret(&mut self, prompt: &str) -> Option<String>;
    /// Opens an https address in the browser; whether one was started.
    fn open(&mut self, url: &str) -> bool;
}

/// Text with control characters taken out but for tabs and line breaks: a file name from an
/// email or a server message cannot move the cursor or rewrite the screen.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .collect()
}

/// The real terminal.
#[derive(Debug, Default)]
pub struct Terminal;

// A command line answers on the terminal.
#[allow(clippy::print_stdout)]
impl Term for Terminal {
    fn say(&mut self, line: &str) {
        println!("{}", printable(line));
    }

    fn interactive(&self) -> bool {
        std::io::stdin().is_terminal()
    }

    fn ask(&mut self, prompt: &str) -> Option<String> {
        print!("{prompt}");
        std::io::stdout().flush().ok()?;
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_owned()),
        }
    }

    fn secret(&mut self, prompt: &str) -> Option<String> {
        rpassword::prompt_password(prompt).ok()
    }

    fn open(&mut self, url: &str) -> bool {
        // Only an https address: it cannot be read as an option or name a file.
        if !url.starts_with("https://") {
            return false;
        }
        // Windows: the URL handler itself, so no shell reads the address.
        let (program, before): (&str, &[&str]) = if cfg!(target_os = "macos") {
            ("open", &[])
        } else if cfg!(windows) {
            ("rundll32.exe", &["url.dll,FileProtocolHandler"])
        } else {
            ("xdg-open", &[])
        };
        // Not waited for: without a desktop, xdg-open runs the browser in the foreground.
        std::process::Command::new(program)
            .args(before)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    }
}
