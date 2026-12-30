//! Sends the monthly summary from the statements mailbox, over SMTP with its app password.
//! Ported from `GmailSender` in `app/services/inbox/summary.py`: one email with a plain
//! text part and an HTML part.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dhan_ports::{ADDRESS, APP_PASSWORD, LOGO, MailSender, MailboxError, SecretStore};

use crate::tls;

const HOST: &str = "smtp.gmail.com";
const PORT: u16 = 465;
const TIMEOUT: Duration = Duration::from_secs(60);
/// The longest answer line, and the most lines of one answer, taken from the server.
const MAX_LINE: usize = 4096;
const MAX_LINES: usize = 100;
/// The longest a whole conversation may take, however slowly the server answers.
const DEADLINE: Duration = Duration::from_mins(5);
/// Never part of base64, so the boundary cannot occur in a part.
const BOUNDARY: &str = "=_dhanboard_part_=";
const WITH_LOGO: &str = "=_dhanboard_page_=";
/// The app's icon: the middle of `web/public/apple-touch-icon.png`. Its background is solid, so it
/// shows in dark mode too.
const LOGO_PNG: &[u8] = include_bytes!("logo.png");

const NOT_SET_UP: &str =
    "The mailbox is not set up yet. Set it up on the Imports page, under Statements by email.";

fn error(text: &str) -> MailboxError {
    MailboxError(text.to_owned())
}

/// Gmail's SMTP server, as the statements mailbox.
pub struct GmailSender {
    secrets: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for GmailSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GmailSender").finish_non_exhaustive()
    }
}

impl GmailSender {
    pub fn new(secrets: Arc<dyn SecretStore>) -> GmailSender {
        GmailSender { secrets }
    }
}

impl MailSender for GmailSender {
    fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<(), MailboxError> {
        let get = |name: &str| self.secrets.get(name).map_err(|e| MailboxError(e.0));
        let (Some(from), Some(password)) = (get(ADDRESS)?, get(APP_PASSWORD)?) else {
            return Err(error(NOT_SET_UP));
        };
        if from.is_empty() || password.is_empty() {
            return Err(error(NOT_SET_UP));
        }
        let message = message(&from, to, subject, text, html)?;
        let stream = tls::connect(HOST, PORT, TIMEOUT).map_err(error)?;
        let mut s = Session::new(stream);
        s.send(&from, &password, to, &message)
    }
}

/// A mailbox fit for an envelope and a header: plain ASCII, one `@`, and only the
/// characters an unquoted address may hold. Anything else is refused, not sent.
fn plain_address(address: &str) -> Result<&str, MailboxError> {
    let local_ok = |c: char| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c);
    let domain_ok = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let ok = address.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && local.chars().all(local_ok)
            && domain.chars().all(domain_ok)
    });
    if ok {
        Ok(address)
    } else {
        Err(error("The email address cannot be used to send to."))
    }
}

/// A header value: as it is when plain ASCII, or as UTF-8 encoded words. Line breaks and
/// other control characters become spaces.
fn header_text(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if value.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) && !value.contains("=?") {
        return value;
    }
    // Encoded words of at most 75 characters: 45 bytes of text each, cut between characters.
    let mut words = Vec::new();
    let mut chunk = String::new();
    for c in value.chars() {
        if chunk.len() + c.len_utf8() > 45 {
            words.push(format!("=?utf-8?b?{}?=", STANDARD.encode(&chunk)));
            chunk.clear();
        }
        chunk.push(c);
    }
    if !chunk.is_empty() {
        words.push(format!("=?utf-8?b?{}?=", STANDARD.encode(&chunk)));
    }
    words.join("\r\n ")
}

/// A part's text in base64, in lines of 76 characters.
fn base64_lines(text: impl AsRef<[u8]>) -> String {
    let encoded = STANDARD.encode(text);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / 38 + 2);
    for line in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        out.push_str("\r\n");
    }
    out
}

/// The whole email, lines ending CRLF.
fn message(
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
    html: &str,
) -> Result<String, MailboxError> {
    let (from, to) = (plain_address(from)?, plain_address(to)?);
    let part = |kind: &str, body: &str| {
        format!(
            "Content-Type: text/{kind}; charset=\"utf-8\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}",
            base64_lines(body)
        )
    };
    let mut page = part("html", html);
    if html.contains(LOGO) {
        page = format!(
            "Content-Type: multipart/related; boundary=\"{WITH_LOGO}\"\r\n\r\n\
             --{WITH_LOGO}\r\n{page}--{WITH_LOGO}\r\n\
             Content-Type: image/png; name=\"dhanboard.png\"\r\n\
             Content-Transfer-Encoding: base64\r\nContent-ID: <{}>\r\n\
             Content-Disposition: inline; filename=\"dhanboard.png\"\r\n\r\n{}--{WITH_LOGO}--\r\n",
            LOGO.trim_start_matches("cid:"),
            base64_lines(LOGO_PNG),
        );
    }
    Ok(format!(
        "From: Dhanboard <{from}>\r\nTo: {to}\r\nSubject: {}\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/alternative; boundary=\"{BOUNDARY}\"\r\n\r\n\
         --{BOUNDARY}\r\n{}--{BOUNDARY}\r\n{page}--{BOUNDARY}--\r\n",
        header_text(subject),
        part("plain", text),
    ))
}

struct Session<T: Read + Write> {
    io: BufReader<T>,
    started: std::time::Instant,
}

impl<T: Read + Write> Session<T> {
    fn new(stream: T) -> Session<T> {
        Session {
            io: BufReader::new(stream),
            started: std::time::Instant::now(),
        }
    }

    /// The server's answer: its code and its last line.
    fn answer(&mut self) -> Result<(u16, String), MailboxError> {
        for _ in 0..MAX_LINES {
            if self.started.elapsed() > DEADLINE {
                return Err(error(tls::SLOW));
            }
            let mut line = Vec::new();
            let read = (&mut self.io)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line)
                .map_err(|e| error(tls::io_problem(&e)))?;
            if read == 0 {
                return Err(error(tls::DROPPED));
            }
            let text = String::from_utf8_lossy(&line).trim_end().to_owned();
            let code = text
                .get(..3)
                .and_then(|c| c.parse::<u16>().ok())
                .ok_or_else(|| error("Gmail sent an unexpected answer while sending the email."))?;
            // `250-` goes on; `250 ` or `250` alone ends the answer.
            if text.as_bytes().get(3) != Some(&b'-') {
                return Ok((code, text));
            }
        }
        Err(error(
            "Gmail sent an unexpected answer while sending the email.",
        ))
    }

    fn command(&mut self, line: &str, expected: &[u16], refused: &str) -> Result<(), MailboxError> {
        let stream = self.io.get_mut();
        stream
            .write_all(format!("{line}\r\n").as_bytes())
            .and_then(|()| stream.flush())
            .map_err(|e| error(tls::io_problem(&e)))?;
        self.expect(expected, refused)
    }

    fn expect(&mut self, expected: &[u16], refused: &str) -> Result<(), MailboxError> {
        let (code, _) = self.answer()?;
        if expected.contains(&code) {
            Ok(())
        } else {
            Err(error(refused))
        }
    }

    fn send(
        &mut self,
        from: &str,
        password: &str,
        to: &str,
        message: &str,
    ) -> Result<(), MailboxError> {
        const REFUSED: &str = "Gmail did not take the email. Try again later.";
        self.expect(&[220], REFUSED)?;
        self.command("EHLO dhanboard", &[250], REFUSED)?;
        let login = format!(
            "AUTH PLAIN {}",
            STANDARD.encode(format!("\0{from}\0{password}"))
        );
        let signed_in = self.command(
            &login,
            &[235],
            "Gmail did not accept the mailbox's app password. Enter it again on the Imports page, under Statements by email.",
        );
        drop(login);
        signed_in?;
        self.command(&format!("MAIL FROM:<{from}>"), &[250], REFUSED)?;
        self.command(&format!("RCPT TO:<{to}>"), &[250, 251], REFUSED)?;
        self.command("DATA", &[354], REFUSED)?;
        // A line that starts with a dot gets a second one, so that it is not taken for the end.
        let mut body = String::with_capacity(message.len() + 8);
        for line in message.split_inclusive("\r\n") {
            if line.starts_with('.') {
                body.push('.');
            }
            body.push_str(line);
        }
        body.push('.');
        self.command(&body, &[250], REFUSED)?;
        // The email has gone; a goodbye that fails changes nothing.
        let _ = self.command("QUIT", &[221], REFUSED);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Script;

    const OK: &str = "220 smtp.gmail.com ready\r\n\
                      250-smtp.gmail.com at your service\r\n250-AUTH LOGIN PLAIN\r\n250 SMTPUTF8\r\n\
                      235 2.7.0 Accepted\r\n250 2.1.0 OK\r\n250 2.1.5 OK\r\n354 Go ahead\r\n\
                      250 2.0.0 OK queued\r\n221 2.0.0 closing\r\n";

    fn sent(answers: &str, message: &str) -> (Result<(), MailboxError>, String) {
        let mut s = Session::new(Script::new(answers));
        let result = s.send("box@example.com", "app-pass", "asha@example.com", message);
        (
            result,
            String::from_utf8(s.io.into_inner().sent).expect("text"),
        )
    }

    #[test]
    fn sends_both_parts_from_the_mailbox() {
        let m = message(
            "box@example.com",
            "asha@example.com",
            "Portfolio for December 2026",
            "Net worth ₹1\n",
            "<p>₹1</p>\n",
        )
        .expect("message");
        let (result, said) = sent(OK, &m);
        result.expect("sent");
        let lines: Vec<&str> = said.split("\r\n").take(5).collect();
        assert_eq!(
            lines,
            [
                "EHLO dhanboard",
                &format!(
                    "AUTH PLAIN {}",
                    STANDARD.encode("\0box@example.com\0app-pass")
                ),
                "MAIL FROM:<box@example.com>",
                "RCPT TO:<asha@example.com>",
                "DATA",
            ]
        );
        assert!(said.ends_with("\r\n.\r\nQUIT\r\n"));

        let parsed = mail_parser::MessageParser::default()
            .parse(m.as_bytes())
            .expect("email");
        assert_eq!(parsed.subject(), Some("Portfolio for December 2026"));
        assert_eq!(parsed.body_text(0).as_deref(), Some("Net worth ₹1\n"));
        assert_eq!(parsed.body_html(0).as_deref(), Some("<p>₹1</p>\n"));
        assert_eq!(
            parsed
                .to()
                .and_then(|a| a.first())
                .and_then(|a| a.address()),
            Some("asha@example.com")
        );
        let from = parsed.from().and_then(|a| a.first()).expect("from");
        assert_eq!(from.name(), Some("Dhanboard"));
        assert_eq!(from.address(), Some("box@example.com"));
        assert_eq!(parsed.attachments().len(), 0);
    }

    #[test]
    fn the_logo_travels_in_the_email_when_the_page_shows_it() {
        let html = format!("<img src=\"{LOGO}\"><p>₹1</p>\n");
        let m =
            message("box@example.com", "asha@example.com", "s", "₹1\n", &html).expect("message");
        let parsed = mail_parser::MessageParser::default()
            .parse(m.as_bytes())
            .expect("email");
        assert_eq!(parsed.body_text(0).as_deref(), Some("₹1\n"));
        assert_eq!(parsed.body_html(0).as_deref(), Some(html.as_str()));
        let picture = parsed
            .parts()
            .find(|p| p.content_id() == Some("logo@dhanboard"))
            .expect("the logo");
        assert_eq!(picture.decoded().as_ref(), LOGO_PNG);
        assert_eq!(picture.content_type().map(|t| t.ctype()), Some("image"));
        assert!(
            m.lines().all(|l| l.len() <= 200),
            "no line too long to send"
        );
    }

    #[test]
    fn subjects_and_addresses_are_kept_to_one_line() {
        let m = message(
            "box@example.com",
            "asha@example.com",
            "Portfolio ₹\r\nBcc: evil@example.com",
            "x",
            "y",
        )
        .expect("message");
        assert!(!m.contains("\r\nBcc:"));
        let parsed = mail_parser::MessageParser::default()
            .parse(m.as_bytes())
            .expect("email");
        assert_eq!(parsed.subject(), Some("Portfolio ₹  Bcc: evil@example.com"));
        for bad in [
            "a@example.com\r\nRCPT TO:<b@example.com>",
            "a@example.com>",
            "two@@example.com",
            "a b@example.com",
            "दीपक@example.com",
            "a;b@example.com",
            "a@exa(mple).com",
            "",
        ] {
            assert!(
                message("box@example.com", bad, "s", "x", "y").is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_line_that_starts_with_a_dot_is_sent_doubled() {
        let (result, said) = sent(OK, "Subject: s\r\n\r\n.hidden\r\n");
        result.expect("sent");
        assert!(said.contains("\r\n..hidden\r\n.\r\n"));
    }

    #[test]
    fn refusals_say_why() {
        let wrong = OK.replace(
            "235 2.7.0 Accepted",
            "535 5.7.8 Username and Password not accepted",
        );
        let (result, said) = sent(&wrong, "x\r\n");
        assert!(result.expect_err("refused").0.contains("app password"));
        assert!(
            !said.contains("MAIL FROM"),
            "nothing is sent after a refusal"
        );
        let (result, _) = sent("220 ready\r\n", "x\r\n");
        assert_eq!(result.expect_err("dropped").0, tls::DROPPED);
        let (result, _) = sent(&"250-x\r\n".repeat(200), "x\r\n");
        assert!(result.is_err());
    }
}
