//! Gmail over IMAP with an app password, read only. Ported from
//! `app/services/inbox/mailbox.py`. The inbox is opened with EXAMINE, so Gmail itself
//! refuses any change, even marking a message as read.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use dhan_ports::{ADDRESS, APP_PASSWORD, Mailbox, MailboxError, RawHeader, SecretStore};

const HOST: &str = "imap.gmail.com";
const PORT: u16 = 993;
const TIMEOUT: Duration = Duration::from_secs(30);
const BATCH: usize = 200;
/// The largest message or line read: Gmail takes messages up to 25 MB, and attachments grow
/// by a third in base64.
const MAX_LITERAL: usize = 64 << 20;
const MAX_LINE: usize = 1 << 20;
/// The most answer lines and bytes taken for one command.
const MAX_LINES: usize = 200_000;
const MAX_ANSWER: usize = 128 << 20;
/// The longest a whole conversation may take, however slowly the server answers.
const DEADLINE: Duration = Duration::from_mins(15);

fn error(text: &str) -> MailboxError {
    MailboxError(text.to_owned())
}

const NOT_SET_UP: &str = "The mailbox is not set up yet. Run: dhan inbox setup";
const UNEXPECTED: &str = "Gmail sent an unexpected answer while reading the mailbox.";
const DROPPED: &str = "Gmail dropped the connection. Try again in a minute.";

fn io_problem(e: &std::io::Error) -> MailboxError {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => {
            error("Gmail took too long to answer. Try again in a minute.")
        }
        ErrorKind::UnexpectedEof
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe => error(DROPPED),
        _ if e
            .get_ref()
            .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some()) =>
        {
            error(
                "Could not confirm Gmail's identity, so nothing was sent. A VPN, proxy or antivirus may be in the way.",
            )
        }
        _ => error("Could not reach Gmail. Check the internet connection and try again."),
    }
}

/// One answer line of the server, with the literals it carried (`{n}` and n bytes).
#[derive(Default)]
struct Line {
    text: Vec<u8>,
    literals: Vec<Vec<u8>>,
}

/// An IMAP conversation over any stream: TLS to Gmail, or a script in tests.
struct Session<T: Read + Write> {
    io: BufReader<T>,
    tag: u32,
    started: std::time::Instant,
}

/// A string as an IMAP quoted string. Line breaks cannot be sent in one.
fn quoted(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_ascii_control()) {
        return None;
    }
    Some(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

fn literal_size(line: &[u8]) -> Option<usize> {
    let body = line
        .strip_suffix(b"\r\n")
        .or_else(|| line.strip_suffix(b"\n"))?;
    let open = body.strip_suffix(b"}")?;
    let start = open.iter().rposition(|b| *b == b'{')?;
    std::str::from_utf8(&open[start + 1..]).ok()?.parse().ok()
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Line")
            .field("literals", &self.literals.len())
            .finish_non_exhaustive()
    }
}

impl<T: Read + Write> Session<T> {
    fn new(stream: T) -> Session<T> {
        Session {
            io: BufReader::new(stream),
            tag: 0,
            started: std::time::Instant::now(),
        }
    }

    fn raw_line(&mut self) -> Result<Vec<u8>, MailboxError> {
        if self.started.elapsed() > DEADLINE {
            return Err(error(
                "Gmail took too long to answer. Try again in a minute.",
            ));
        }
        let mut buf = Vec::new();
        let read = (&mut self.io)
            .take(MAX_LINE as u64)
            .read_until(b'\n', &mut buf)
            .map_err(|e| io_problem(&e))?;
        if read == 0 {
            return Err(error(DROPPED));
        }
        if !buf.ends_with(b"\n") {
            return Err(error(UNEXPECTED));
        }
        Ok(buf)
    }

    /// A whole answer line, literals included.
    fn line(&mut self) -> Result<Line, MailboxError> {
        let mut out = Line::default();
        loop {
            let part = self.raw_line()?;
            let size = literal_size(&part);
            out.text.extend_from_slice(&part);
            let Some(size) = size else {
                return Ok(out);
            };
            if size > MAX_LITERAL {
                return Err(error(UNEXPECTED));
            }
            // Read as it comes, not set aside up front: the size is only the server's word.
            let mut data = Vec::new();
            let got = (&mut self.io)
                .take(size as u64)
                .read_to_end(&mut data)
                .map_err(|e| io_problem(&e))?;
            if got != size {
                return Err(error(DROPPED));
            }
            out.literals.push(data);
        }
    }

    /// Sends a command and reads its answer: the untagged lines, and whether it was OK.
    fn command(&mut self, text: &str) -> Result<(Vec<Line>, bool), MailboxError> {
        self.tag += 1;
        let tag = format!("A{}", self.tag);
        let stream = self.io.get_mut();
        stream
            .write_all(format!("{tag} {text}\r\n").as_bytes())
            .map_err(|e| io_problem(&e))?;
        stream.flush().map_err(|e| io_problem(&e))?;
        let mut untagged = Vec::new();
        let mut bytes = 0usize;
        loop {
            let line = self.line()?;
            bytes += line.text.len() + line.literals.iter().map(Vec::len).sum::<usize>();
            if untagged.len() > MAX_LINES || bytes > MAX_ANSWER {
                return Err(error(UNEXPECTED));
            }
            if line.text.starts_with(format!("{tag} ").as_bytes()) {
                let ok = line.text[tag.len() + 1..].starts_with(b"OK");
                return Ok((untagged, ok));
            }
            if line.text.starts_with(b"* BYE") {
                return Err(error(DROPPED));
            }
            untagged.push(line);
        }
    }

    fn greeting(&mut self) -> Result<(), MailboxError> {
        let line = self.line()?;
        if line.text.starts_with(b"* OK") {
            Ok(())
        } else {
            Err(error(UNEXPECTED))
        }
    }

    fn login(&mut self, address: &str, password: &str) -> Result<(), MailboxError> {
        let (Some(a), Some(p)) = (quoted(address), quoted(password)) else {
            return Err(error(NOT_SET_UP));
        };
        let (_, ok) = self.command(&format!("LOGIN {a} {p}"))?;
        if ok {
            Ok(())
        } else {
            Err(error(
                "Gmail refused the sign-in. Check the address, and create a new app password if this one was \
                 removed or the Google password was changed.",
            ))
        }
    }

    /// Opens the inbox read only; message numbers are unique only with the value given.
    fn open(&mut self) -> Result<String, MailboxError> {
        static VALIDITY: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
            regex::bytes::Regex::new(r"\[UIDVALIDITY (\d+)\]").expect("fixed pattern")
        });
        let (lines, ok) = self.command("EXAMINE \"INBOX\"")?;
        if !ok {
            return Err(error("Gmail did not open the inbox."));
        }
        lines
            .iter()
            .find_map(|l| {
                VALIDITY
                    .captures(&l.text)
                    .map(|c| String::from_utf8_lossy(&c[1]).into_owned())
            })
            .ok_or_else(|| error(UNEXPECTED))
    }

    fn search(&mut self, criteria: &str) -> Result<Vec<String>, MailboxError> {
        let (lines, ok) = self.command(&format!("UID SEARCH {criteria}"))?;
        if !ok {
            return Err(error("Gmail did not list the inbox."));
        }
        Ok(lines
            .iter()
            .filter_map(|l| l.text.strip_prefix(b"* SEARCH"))
            .flat_map(|rest| {
                String::from_utf8_lossy(rest)
                    .split_whitespace()
                    .filter(|u| u.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect())
    }

    /// Each message's part asked for, by UID.
    fn fetch(
        &mut self,
        uids: &[String],
        what: &str,
    ) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
        static UID: LazyLock<regex::bytes::Regex> =
            LazyLock::new(|| regex::bytes::Regex::new(r"UID (\d+)").expect("fixed pattern"));
        let (lines, ok) = self.command(&format!("UID FETCH {} (UID {what})", uids.join(",")))?;
        if !ok {
            return Err(error("Gmail did not return the messages."));
        }
        Ok(lines
            .into_iter()
            .filter_map(|mut l| {
                let uid = UID
                    .captures(&l.text)
                    .map(|c| String::from_utf8_lossy(&c[1]).into_owned())?;
                (!l.literals.is_empty()).then(|| (uid, l.literals.swap_remove(0)))
            })
            .collect())
    }

    fn logout(&mut self) {
        // Must not hide the real reason of a failure before it.
        let _ = self.command("LOGOUT");
    }
}

fn headers_of<T: Read + Write>(
    s: &mut Session<T>,
    validity: &str,
    skip: &HashSet<String>,
) -> Result<Vec<RawHeader>, MailboxError> {
    let uids: Vec<String> = s
        .search("ALL")?
        .into_iter()
        .filter(|u| !skip.contains(&format!("{validity}:{u}")))
        .collect();
    let sent: HashSet<String> = if uids.is_empty() {
        HashSet::new()
    } else {
        s.search("X-GM-RAW \"in:sent\"")?.into_iter().collect()
    };
    let mut found = Vec::new();
    for batch in uids.chunks(BATCH) {
        let mut fetched = s.fetch(batch, "BODY.PEEK[HEADER]")?;
        // In the order Gmail listed them, oldest first, as Python reads them.
        for uid in batch {
            if let Some(raw) = fetched.remove(uid) {
                found.push(RawHeader {
                    key: format!("{validity}:{uid}"),
                    sent_from_here: sent.contains(uid),
                    raw,
                });
            }
        }
    }
    Ok(found)
}

fn fetch_of<T: Read + Write>(
    s: &mut Session<T>,
    validity: &str,
    keys: &[String],
) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
    if keys
        .iter()
        .any(|k| k.split_once(':').map(|(v, _)| v) != Some(validity))
    {
        return Err(error(
            "Gmail renumbered the mailbox. Check again to read it afresh.",
        ));
    }
    let mut found = BTreeMap::new();
    // One at a time: statements are large.
    for key in keys {
        let uid = key.split_once(':').map_or("", |(_, u)| u).to_owned();
        if !uid.bytes().all(|b| b.is_ascii_digit()) || uid.is_empty() {
            return Err(error(UNEXPECTED));
        }
        if let Some(raw) = s
            .fetch(std::slice::from_ref(&uid), "BODY.PEEK[]")?
            .remove(&uid)
        {
            found.insert(key.clone(), raw);
        }
    }
    Ok(found)
}

/// The statements mailbox in Gmail. The address and app password are read from the
/// secret store for each use, never kept.
pub struct GmailMailbox {
    secrets: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for GmailMailbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GmailMailbox").finish_non_exhaustive()
    }
}

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

fn connect() -> Result<Tls, MailboxError> {
    let reach = || error("Could not reach Gmail. Check the internet connection and try again.");
    // Each address in turn, as Python's `create_connection` tries them.
    let mut last = reach();
    let mut tcp = None;
    for addr in (HOST, PORT).to_socket_addrs().map_err(|_| reach())? {
        match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(t) => {
                tcp = Some(t);
                break;
            }
            Err(e) => last = io_problem(&e),
        }
    }
    let tcp = tcp.ok_or(last)?;
    tcp.set_read_timeout(Some(TIMEOUT))
        .map_err(|e| io_problem(&e))?;
    tcp.set_write_timeout(Some(TIMEOUT))
        .map_err(|e| io_problem(&e))?;
    // The certificate is checked against the bundled roots, so the password goes to Gmail
    // and no one else.
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| reach())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(HOST).map_err(|_| reach())?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|_| reach())?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

impl GmailMailbox {
    pub fn new(secrets: Arc<dyn SecretStore>) -> GmailMailbox {
        GmailMailbox { secrets }
    }

    fn with_inbox<R>(
        &self,
        work: impl FnOnce(&mut Session<Tls>, &str) -> Result<R, MailboxError>,
    ) -> Result<R, MailboxError> {
        let get = |name: &str| self.secrets.get(name).map_err(|e| MailboxError(e.0));
        let (Some(address), Some(password)) = (get(ADDRESS)?, get(APP_PASSWORD)?) else {
            return Err(error(NOT_SET_UP));
        };
        if address.is_empty() || password.is_empty() {
            return Err(error(NOT_SET_UP));
        }
        let mut s = Session::new(connect()?);
        s.greeting()?;
        let result = s.login(&address, &password).and_then(|()| {
            let validity = s.open()?;
            work(&mut s, &validity)
        });
        s.logout();
        result
    }
}

impl Mailbox for GmailMailbox {
    fn headers(&self, skip: &HashSet<String>) -> Result<Vec<RawHeader>, MailboxError> {
        self.with_inbox(|s, validity| headers_of(s, validity, skip))
    }

    fn fetch(&self, keys: &[String]) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
        if keys.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.with_inbox(|s, validity| fetch_of(s, validity, keys))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The server's side, written ahead; what the client sends is kept.
    struct Script {
        answers: Cursor<Vec<u8>>,
        sent: Vec<u8>,
    }

    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.answers.read(buf)
        }
    }

    impl Write for Script {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn session(answers: &str) -> Session<Script> {
        Session::new(Script {
            answers: Cursor::new(answers.as_bytes().to_vec()),
            sent: Vec::new(),
        })
    }

    #[test]
    fn reads_headers_read_only() {
        let header = "From: noreply@example.com\r\nSubject: x\r\n\r\n";
        let answers = format!(
            "* OK Gimap ready\r\n\
             A1 OK signed in\r\n\
             * FLAGS ()\r\n* OK [UIDVALIDITY 7] UIDs valid\r\nA2 OK [READ-ONLY] examined\r\n\
             * SEARCH 3 4 5\r\nA3 OK done\r\n\
             * SEARCH 5\r\nA4 OK done\r\n\
             * 1 FETCH (UID 4 BODY[HEADER] {{{n}}}\r\n{header})\r\n* 2 FETCH (UID 5 BODY[HEADER] {{{n}}}\r\n{header})\r\nA5 OK done\r\n\
             * BYE\r\nA6 OK bye\r\n",
            n = header.len()
        );
        let mut s = session(&answers);
        s.greeting().expect("greeting");
        s.login("noreply@example.com", "abcdefghijklmnop")
            .expect("login");
        let validity = s.open().expect("open");
        assert_eq!(validity, "7");
        let skip: HashSet<String> = ["7:3".to_owned()].into();
        let found = headers_of(&mut s, &validity, &skip).expect("headers");
        assert_eq!(
            found
                .iter()
                .map(|h| (h.key.as_str(), h.sent_from_here))
                .collect::<Vec<_>>(),
            [("7:4", false), ("7:5", true)]
        );
        assert_eq!(found[0].raw, header.as_bytes());
        let sent = String::from_utf8(s.io.get_ref().sent.clone()).expect("text");
        assert!(
            sent.contains("A2 EXAMINE \"INBOX\"\r\n"),
            "read only: {sent}"
        );
        assert!(
            sent.contains("A5 UID FETCH 4,5 (UID BODY.PEEK[HEADER])\r\n"),
            "{sent}"
        );
        assert!(!sent.contains("STORE") && !sent.contains("SELECT"));
    }

    #[test]
    fn emails_come_in_the_order_gmail_lists_them() {
        let h = "From: x@example.com\r\n\r\n";
        let answers = format!(
            "* SEARCH 9 10\r\nA1 OK\r\n* SEARCH\r\nA2 OK\r\n\
             * 2 FETCH (UID 10 BODY[HEADER] {{{n}}}\r\n{h})\r\n* 1 FETCH (UID 9 BODY[HEADER] {{{n}}}\r\n{h})\r\nA3 OK\r\n",
            n = h.len()
        );
        let found = headers_of(&mut session(&answers), "7", &HashSet::new()).expect("headers");
        assert_eq!(
            found.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(),
            ["7:9", "7:10"]
        );
    }

    #[test]
    fn refusals_and_odd_answers() {
        let mut s = session("* OK\r\nA1 NO [AUTHENTICATIONFAILED] Invalid credentials\r\n");
        s.greeting().expect("greeting");
        assert!(
            s.login("noreply@example.com", "x")
                .expect_err("refused")
                .0
                .contains("refused the sign-in")
        );
        assert_eq!(quoted("a\"b\\c"), Some("\"a\\\"b\\\\c\"".into()));
        assert_eq!(quoted("a\r\nA9 DELETE"), None);
        assert_eq!(quoted("a\u{0}b"), None);
        let mut s = session("* OK\r\n");
        s.greeting().expect("greeting");
        assert_eq!(s.command("NOOP").expect_err("closed").0, DROPPED);
        let mut s = session("* 1 FETCH (UID 1 BODY[] {99999999999}\r\n");
        assert_eq!(s.line().err().map(|e| e.0).as_deref(), Some(UNEXPECTED));
        assert!(
            fetch_of(&mut session(""), "7", &["8:1".to_owned()])
                .expect_err("renumbered")
                .0
                .contains("renumbered")
        );
    }
}
