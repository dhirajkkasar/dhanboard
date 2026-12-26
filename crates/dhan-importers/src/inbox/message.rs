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
    let expected = if own.contains(&mailbox(&sender)) {
        domain
    } else {
        match PROVIDER_DOMAINS.iter().find(|p| within(domain, p)) {
            Some(p) => p,
            None => return Some("sender is not on the list"),
        }
    };
    if header
        .dkim_domains
        .iter()
        .any(|signed| within(signed, expected))
    {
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
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\([^()]*\)"));
    static PASS: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"(?s)\A\s*dkim=pass\s(?:.*\s)?header\.[id]=(?:[^\s@]*@)?([\w.-]+)(?:\s|$)")
    });
    let Some(first) = results.first() else {
        return Vec::new();
    };
    let mut text = QUOTED.replace_all(first, "").into_owned();
    loop {
        let stripped = COMMENT.replace_all(&text, "").into_owned();
        if stripped == text {
            break;
        }
        text = stripped;
    }
    if text.contains(['"', '(', ')']) {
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

/// An email's sender, subject, date and signatures, from its header block.
pub fn parse_header(key: &str, raw: &[u8], sent_from_here: bool) -> MessageHeader {
    let parsed = MessageParser::new().parse_headers(raw);
    let (sender, subject, received_at, results) = parsed.as_ref().map_or_else(
        || (String::new(), String::new(), None, Vec::new()),
        |m| {
            let sender = m
                .from()
                .and_then(|f| f.first())
                .and_then(|b| b.address())
                .unwrap_or("")
                .to_owned();
            let subject = m
                .subject()
                .unwrap_or("")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let received = m
                .date()
                .and_then(|d| Timestamp::from_second(d.to_timestamp()).ok());
            let results = m
                .headers()
                .all("Authentication-Results")
                .map(|h| header_text(h.raw_value()))
                .collect();
            (sender, subject, received, results)
        },
    );
    MessageHeader {
        key: key.to_owned(),
        sender,
        subject,
        received_at,
        dkim_domains: dkim_domains(&results),
        sent_from_here,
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
    // Python reads a name written as an RFC 2047 encoded word (`=?utf-8?b?...?=`) as it
    // stands, so such a file is never taken; the name is kept as written here too.
    static ENCODED: LazyLock<Regex> = LazyLock::new(|| py_regex(r#"(?i)name\*?\s*=\s*"?\s*=\?"#));
    if ENCODED.is_match(&String::from_utf8_lossy(part.raw_headers())) {
        return "=?".to_owned();
    }
    part.attachment_name()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
        let content = part.decoded();
        if has_ext(&name, ".eml") && depth > 0 {
            found.extend(files(&content, depth - 1));
        } else if has_ext(&name, ".pdf") || has_ext(&name, ".csv") {
            found.push(Attachment {
                filename: name,
                content: content.into_owned(),
            });
        } else if name.is_empty()
            && matches!(part.kind(), PartKind::Text)
            && part.is_content_type("text", "plain")
            && let Some(text) = part.text()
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
