//! Which emails to trust, and the files inside them. Ported from
//! `app/services/inbox/message.py` and the header reading of `mailbox.py`. Pure functions:
//! an email's text is never acted on.

use std::collections::HashSet;
use std::sync::LazyLock;

use dhan_pytext::py_regex;
use jiff::Timestamp;
use mail_parser::{MessageParser, MessagePart, PartKind};
use regex::Regex;

use super::has_ext;

/// Providers whose emails are used, by the domain that must have signed them.
pub const PROVIDER_DOMAINS: [&str; 7] = [
    "cdslstatement.com",
    "proteantech.in",
    "camsonline.com",
    "interactivebrokers.com",
    "paasa.co",
    "mfcentral.com",
    "reportsmailer.zerodha.net",
];

/// Gmail writes its own Authentication-Results header first.
const RESULTS_FROM: &str = "mx.google.com";

/// The longest Authentication-Results header read: Gmail's are under 2 KB.
const MAX_RESULTS_LEN: usize = 8 << 10;

/// An email inside an email inside an email.
const MAX_DEPTH: u32 = 3;

/// Paasa's "order executed" email: the trade is in its text, not in an attachment.
pub static ORDER_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    py_regex(
        r"(?m)^(BUY|SELL) ([A-Z][A-Z.]{0,9})\s*\n.*summary of your recent (?:buy|sell) order for",
    )
});

/// What a check needs to know of an email before opening it.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageHeader {
    /// Stays the same between checks.
    pub key: String,
    pub sender: String,
    pub subject: String,
    pub received_at: Option<Timestamp>,
    /// Domains Gmail confirmed as having signed the message.
    pub dkim_domains: Vec<String>,
    /// Gmail has it under Sent: written by this account, not only claiming to be.
    pub sent_from_here: bool,
    /// Its type says it carries a file. Only a hint: the email itself was not read.
    pub may_have_file: bool,
}

/// Says only which email it is: a subject or sender can name a person or an account.
impl std::fmt::Debug for MessageHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageHeader")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// A PDF or CSV in an email.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub filename: String,
    pub content: Vec<u8>,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment")
            .field("bytes", &self.content.len())
            .finish_non_exhaustive()
    }
}

const GMAIL: [&str; 2] = ["gmail.com", "googlemail.com"];

/// One spelling per mailbox. Gmail ignores dots and anything after a plus, and
/// googlemail.com is gmail.com.
pub fn mailbox(address: &str) -> String {
    let lowered = dhan_pytext::lower(dhan_pytext::strip(address));
    let (local, domain) = lowered.rsplit_once('@').unwrap_or(("", lowered.as_str()));
    if GMAIL.contains(&domain) {
        let local = local.split('+').next().unwrap_or("").replace('.', "");
        return format!("{local}@gmail.com");
    }
    if local.is_empty() {
        domain.to_owned()
    } else {
        format!("{local}@{domain}")
    }
}

fn within(domain: &str, parent: &str) -> bool {
    domain == parent || domain.ends_with(&format!(".{parent}"))
}

/// Why this email must not be used, or `None`. The sender's own domain has to have signed
/// it.
pub fn distrust_reason(
    header: &MessageHeader,
    member_addresses: &[String],
) -> Option<&'static str> {
    if header.sent_from_here {
        // Gmail does not sign what an account sends to itself.
        return None;
    }
    let sender = dhan_pytext::lower(&header.sender);
    let domain = sender.rsplit_once('@').map_or(sender.as_str(), |(_, d)| d);
    let own: HashSet<String> = member_addresses.iter().map(|a| mailbox(a)).collect();
    // A member's own address is trusted when its own domain signed it, not any subdomain
    // of it (owner's decision, migration log item 17; Python took a subdomain too).
    let (expected, exact) = if own.contains(&mailbox(&sender)) {
        (domain, true)
    } else {
        match PROVIDER_DOMAINS.iter().find(|p| within(domain, p)) {
            Some(p) => (*p, false),
            None => return Some("sender is not on the list"),
        }
    };
    if header.dkim_domains.iter().any(|signed| {
        if exact {
            dhan_pytext::lower(signed) == expected
        } else {
            within(signed, expected)
        }
    }) {
        None
    } else {
        Some("the sender's signature could not be verified")
    }
}

/// Domains whose DKIM signature Gmail verified, from the Authentication-Results headers.
///
/// Gmail puts its own header first; any below may have been written by the sender. Quoted
/// text and comments are dropped before reading it, because they can repeat the sender's
/// own words.
pub fn dkim_domains(results: &[String]) -> Vec<String> {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| py_regex(r#""(?:\\.|[^"\\])*""#));
    static PASS: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"(?s)\A\s*dkim=pass\s(?:.*\s)?header\.[id]=(?:[^\s@]*@)?([\w.-]+)(?:\s|$)")
    });
    let Some(first) = results.first() else {
        return Vec::new();
    };
    // Gmail's own header is short; a long one is not Gmail's.
    if first.len() > MAX_RESULTS_LEN {
        return Vec::new();
    }
    let unquoted = QUOTED.replace_all(first, "");
    // Comments, nested or not, left out in one pass.
    let mut text = String::with_capacity(unquoted.len());
    let mut depth = 0usize;
    for c in unquoted.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Vec::new(),
            ')' => depth -= 1,
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    if depth > 0 || text.contains('"') {
        // Unbalanced: cannot tell what is a result and what is not.
        return Vec::new();
    }
    let mut parts = text.split(';');
    if parts
        .next()
        .map(|s| dhan_pytext::lower(dhan_pytext::strip(s)))
        .as_deref()
        != Some(RESULTS_FROM)
    {
        return Vec::new();
    }
    let mut found: Vec<String> = Vec::new();
    for part in parts {
        if let Some(m) = PASS.captures(part) {
            let domain = dhan_pytext::lower(&m[1]);
            if !found.contains(&domain) {
                found.push(domain);
            }
        }
    }
    found
}

fn header_text(value: &[u8]) -> String {
    String::from_utf8_lossy(value).into_owned()
}

/// An email's sender, subject, date and signatures, from its header block. As Python's
/// `email` package does, the first From, Subject and Date are read, and a From that is not
/// one plain address gives no sender.
pub fn parse_header(key: &str, raw: &[u8], sent_from_here: bool) -> MessageHeader {
    let parsed = MessageParser::new().parse_headers(raw);
    let (sender, subject, received_at, results, may_have_file) = parsed.as_ref().map_or_else(
        || (String::new(), String::new(), None, Vec::new(), false),
        |m| {
            let headers = m.headers();
            let first = |name: &str| headers.all(name).next();
            let sender =
                first("From").map_or_else(String::new, |h| sender_of(&header_text(h.raw_value())));
            let subject = first("Subject")
                .and_then(|h| h.value().as_text().map(str::to_owned))
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let received = first("Date").and_then(|h| received_at(&header_text(h.raw_value())));
            // Mail Gmail fetched from another account (POP) can carry a header its sender
            // wrote first, so none of its results is Gmail's own (owner's decision,
            // migration log item 15; Python trusted the first).
            let fetched = headers.all("X-Gmail-Fetch-Info").next().is_some();
            let results = if fetched {
                Vec::new()
            } else {
                headers
                    .all("Authentication-Results")
                    .map(|h| header_text(h.raw_value()))
                    .collect()
            };
            let mixed = first("Content-Type").is_some_and(|h| {
                dhan_pytext::lower(dhan_pytext::strip(&header_text(h.raw_value())))
                    .starts_with("multipart/mixed")
            });
            (sender, subject, received, results, mixed)
        },
    );
    MessageHeader {
        key: key.to_owned(),
        sender,
        subject,
        received_at,
        dkim_domains: dkim_domains(&results),
        sent_from_here,
        may_have_file,
    }
}

/// The address of a From that is one plain address (`a@b`, or `Name <a@b>`), else empty:
/// Python's strict `parseaddr` gives nothing for several addresses, a group, or junk.
fn sender_of(value: &str) -> String {
    let parsed = mail_parser::HeaderForm::Addresses.parse(value.as_bytes());
    let Some(list) = parsed.value().as_address() else {
        return String::new();
    };
    if list.has_groups() || value.matches('<').count() > 1 || value.matches('>').count() > 1 {
        return String::new();
    }
    let mut boxes = list.mailboxes();
    match (boxes.next(), boxes.next()) {
        (Some(only), None) if only.name().is_none_or(|n| !n.contains(['@', '<', '>'])) => {
            only.address().unwrap_or("").to_owned()
        }
        _ => String::new(),
    }
}

/// When an email was sent, read as Python's `parsedate_to_datetime` reads its Date: with
/// its zone when it has a numeric one other than `-0000` or one Python knows by name, else
/// as this computer's local time. An impossible date gives none.
fn received_at(value: &str) -> Option<Timestamp> {
    static DATE: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?i)(\d{1,2})\s+([a-z]{3})[a-z]*\.?\s+(\d{2,4})\s+(\d{1,2}):(\d{2})(?::(\d{2}))?(?:\.\d+)?\s*([A-Za-z]+|[+-]\d{4})?",
        )
    });
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let c = DATE.captures(value)?;
    let num = |i: usize| c.get(i).map_or(Some(0), |m| m.as_str().parse::<i16>().ok());
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(&c[2]))?;
    let mut year = num(3)?;
    if c[3].len() <= 2 {
        // Python's reading of a two-digit year.
        year += if year > 68 { 1900 } else { 2000 };
    }
    let small = |v: i16| i8::try_from(v).ok();
    let civil = jiff::civil::DateTime::new(
        year,
        i8::try_from(month + 1).ok()?,
        small(num(1)?)?,
        small(num(4)?)?,
        small(num(5)?)?,
        small(num(6)?)?,
        0,
    )
    .ok()?;
    let zone = c.get(7).map(|m| m.as_str().to_owned());
    let offset_minutes = match zone.as_deref() {
        Some("-0000") | None => None,
        Some(z) if z.starts_with(['+', '-']) => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let hours: i32 = z[1..3].parse().ok()?;
            let minutes: i32 = z[3..5].parse().ok()?;
            // Python refuses an offset of a day or more.
            if hours * 60 + minutes >= 24 * 60 {
                return None;
            }
            Some(sign * (hours * 60 + minutes))
        }
        Some(z) => match dhan_pytext::upper(z).as_str() {
            "UT" | "UTC" | "GMT" | "Z" => Some(0),
            // Python's table of zone names, in hours from UTC.
            "ADT" => Some(-3 * 60),
            "AST" | "EDT" => Some(-4 * 60),
            "EST" | "CDT" => Some(-5 * 60),
            "CST" | "MDT" => Some(-6 * 60),
            "MST" | "PDT" => Some(-7 * 60),
            "PST" => Some(-8 * 60),
            _ => None,
        },
    };
    match offset_minutes {
        Some(m) => {
            let offset = jiff::tz::Offset::from_seconds(m * 60).ok()?;
            jiff::tz::TimeZone::fixed(offset).to_timestamp(civil).ok()
        }
        None => jiff::tz::TimeZone::system().to_timestamp(civil).ok(),
    }
}

/// The addresses an email was sent to, one spelling each. Python also lists an empty one
/// for a group with no members (`undisclosed-recipients:;`), which matches no member.
pub fn recipients(raw: &[u8]) -> Vec<String> {
    let Some(m) = MessageParser::new().parse_headers(raw) else {
        return Vec::new();
    };
    m.all_to()
        .flat_map(|list| {
            list.mailboxes()
                .filter_map(|b| b.address().map(mailbox))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// PDF and CSV files in the email, including those in emails attached to it.
pub fn attachments(raw: &[u8]) -> Vec<Attachment> {
    files(raw, MAX_DEPTH)
}

fn file_name(part: &MessagePart<'_>) -> String {
    // Content-Disposition's filename, else Content-Type's name, as Python takes them. A name
    // written as an RFC 2047 encoded word (`=?utf-8?b?...?=`, which some mailers use for names
    // that are not plain ASCII) is read as the name it encodes, so such a file is taken
    // (owner's decision, migration log item 14; Python skipped it).
    // A decoded name is the sender's text: no control or formatting characters (which can
    // make `pdf.exe` read as `exe.pdf`), no path, and not past what is stored.
    part.attachment_name()
        .unwrap_or("")
        .chars()
        .filter(|c| !invisible(*c))
        .map(|c| match c {
            '/' | '\\' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .rev()
        .take(MAX_NAME)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// The longest file name kept; a longer one keeps its end, where its kind is.
const MAX_NAME: usize = 255;

/// Characters that change how text around them shows but show nothing themselves.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Python's `binascii.a2b_qp`: unlike mail-parser, it keeps spaces at the end of a line.
fn a2b_qp(data: &[u8]) -> Vec<u8> {
    let hex = |b: u8| char::from(b).to_digit(16);
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] != b'=' {
            out.push(data[i]);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&next) = data.get(i) else { break };
        if next == b'\n' || next == b'\r' {
            // A soft line break.
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            i += 1;
        } else if next == b'=' {
            out.push(b'=');
            i += 1;
        } else if let (Some(h), Some(l)) = (hex(next), data.get(i + 1).copied().and_then(hex)) {
            out.push(u8::try_from(h * 16 + l).unwrap_or(0));
            i += 2;
        } else {
            out.push(b'=');
        }
    }
    out
}

/// A part's content as sent, before any charset: Python's `get_payload(decode=True)`.
fn payload(part: &MessagePart<'_>) -> Vec<u8> {
    if part.encoding() == mail_parser::Encoding::QuotedPrintable {
        a2b_qp(part.raw_body())
    } else {
        part.decoded().into_owned()
    }
}

/// Text in a part's charset, as Python's `decode(charset, errors="replace")`.
fn decoded_text(part: &MessagePart<'_>, bytes: &[u8]) -> String {
    let charset = part
        .content_type()
        .and_then(|c| c.attribute("charset"))
        .map_or_else(String::new, dhan_pytext::lower);
    match charset.as_str() {
        "us-ascii" | "ascii" => bytes
            .iter()
            .map(|&b| if b < 0x80 { char::from(b) } else { '\u{FFFD}' })
            .collect(),
        "" | "utf-8" | "utf8" => String::from_utf8_lossy(bytes).into_owned(),
        other => mail_parser::Charset::from_label(other.as_bytes()).map_or_else(
            || String::from_utf8_lossy(bytes).into_owned(),
            |c| c.decode(bytes).into_owned(),
        ),
    }
}

/// A part with no content type, or `text` with no subtype, is `text/plain` to Python.
fn is_plain_text(part: &MessagePart<'_>) -> bool {
    part.content_type().is_none_or(|c| {
        c.ctype().eq_ignore_ascii_case("text")
            && c.subtype().is_none_or(|s| s.eq_ignore_ascii_case("plain"))
    })
}

fn files(raw: &[u8], depth: u32) -> Vec<Attachment> {
    let Some(message) = MessageParser::new().parse(raw) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for part in message.parts() {
        // Attached emails are walked into, as Python's `walk` does.
        if part.is_multipart() || part.is_message() && part.nested().is_some() {
            continue;
        }
        let name = file_name(&part);
        let content = payload(&part);
        if has_ext(&name, ".eml") && depth > 0 {
            found.extend(files(&content, depth - 1));
        } else if has_ext(&name, ".pdf") || has_ext(&name, ".csv") {
            found.push(Attachment {
                filename: name,
                content,
            });
        } else if name.is_empty()
            && matches!(part.kind(), PartKind::Text)
            && is_plain_text(&part)
            && let text = decoded_text(&part, &content)
            && let Some(order) = ORDER_EMAIL.captures(&text)
        {
            // The email itself is the statement: Paasa's "order executed".
            found.push(Attachment {
                filename: format!("{} order executed.txt", &order[2]),
                content: text.as_bytes().to_vec(),
            });
        }
    }
    found
}
