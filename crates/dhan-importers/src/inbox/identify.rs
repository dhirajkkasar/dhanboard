//! What a file is, whose it is, and how to open it. Ported from
//! `app/services/inbox/identify.py`. Pure functions over bytes; nothing touches the disk.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use dhan_pdf::{Pdf, PdfError};
use dhan_pytext::{decode_utf8_sig_lossy, lower, py_regex, py_word_view, splitlines};
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;

use super::has_ext;

use super::message::ORDER_EMAIL;

/// Kinds an importer can read today. The value is the importer's source name.
pub const IMPORTABLE: [&str; 15] = [
    "paasa",
    "paasa_order",
    "cas",
    "cdsl",
    "mfcentral",
    "epf",
    "ppf",
    "nps",
    "zerodha",
    "ibkr",
    "fidelity_open",
    "fidelity_closed",
    "sbi_fd",
    "icici_fd",
    "hdfc_fd",
];

/// Why a file could not be opened. Safe to show.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CannotRead(pub &'static str);

/// The file prints the PAN of someone who is not in the household.
pub const NOT_A_MEMBER: &str = "it belongs to a PAN that is not in the tracker";

/// The file prints a holder's name, and it is nobody's in the household.
pub const UNKNOWN_HOLDER: &str = "the holder's name is not a member's";

/// Nothing in the file says whose it is.
pub const UNCLEAR: &str = "cannot tell whose it is";

/// The file is locked, and no password tried opens it.
pub const LOCKED: CannotRead = CannotRead("no saved password opens it");

const DAMAGED: CannotRead = CannotRead("the file is damaged or not a real PDF");

/// A member, as the inbox needs them: what statements are locked with and addressed to.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub id: i64,
    pub pan: String,
    pub name: String,
    pub birth_date: Option<Date>,
    /// One spelling each.
    pub addresses: Vec<String>,
}

impl std::fmt::Debug for Person {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Person")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A file opened.
#[derive(Clone, PartialEq, Eq)]
pub struct Opened {
    /// Without its password.
    pub content: Vec<u8>,
    pub text: String,
    /// Members whose details made the password that worked.
    pub password_owners: BTreeSet<i64>,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("bytes", &self.content.len())
            .field("password_owners", &self.password_owners)
            .finish_non_exhaustive()
    }
}

fn letters(name: &str) -> String {
    lower(name)
        .chars()
        .filter(char::is_ascii_lowercase)
        .take(4)
        .collect()
}

/// Every password a provider might have used, with the members it is made from, in the
/// order they are tried.
fn passwords(people: &[Person], cams_password: Option<&str>) -> IndexMap<String, BTreeSet<i64>> {
    let mut found: IndexMap<String, BTreeSet<i64>> = IndexMap::new();
    let mut add = |pw: String, id: i64| {
        found.entry(pw).or_default().insert(id);
    };
    for p in people {
        add(dhan_pytext::upper(&p.pan), p.id); // CDSL
        add(lower(&p.pan), p.id); // MFU
        if let Some(born) = p.birth_date {
            let l = letters(&p.name);
            add(format!("{l}{}", born.strftime("%d%m")), p.id); // NPS
            add(format!("{l}{}", born.strftime("%Y")), p.id); // Paasa
        }
    }
    // ICICI: a HUF's file has the karta's name with the HUF's own date.
    for p in people {
        for other in people {
            if let Some(born) = p.birth_date
                && p.pan.get(3..4).is_some_and(|c| c.eq_ignore_ascii_case("H"))
            {
                found
                    .entry(format!("{}{}", letters(&other.name), born.strftime("%d%m")))
                    .or_insert_with(|| BTreeSet::from([p.id]));
            }
        }
    }
    if let Some(cams) = cams_password {
        found.entry(cams.to_owned()).or_default(); // CAMS
    }
    found
}

/// Opens a file: a PDF with no password or with one made from a member's details. A CSV or
/// text file is read as it is.
///
/// # Errors
/// Why it cannot be opened.
pub fn open_file(
    filename: &str,
    content: &[u8],
    people: &[Person],
    cams_password: Option<&str>,
) -> Result<Opened, CannotRead> {
    if !has_ext(filename, ".pdf") {
        return Ok(Opened {
            content: content.to_vec(),
            text: decode_utf8_sig_lossy(content),
            password_owners: BTreeSet::new(),
        });
    }
    let found = passwords(people, cams_password);
    let candidates: Vec<&str> = found.keys().map(String::as_str).collect();
    let (pdf, which) = match Pdf::open_with_any(content, &candidates) {
        Ok(opened) => opened,
        Err(PdfError::WrongPassword) => return Err(LOCKED),
        Err(_) => return Err(DAMAGED),
    };
    let text = pdf.texts().join("\n");
    let (content, owners) = match which {
        Some(i) => (pdf.unlocked().map_err(|_| DAMAGED)?, found[i].clone()),
        None => (content.to_vec(), BTreeSet::new()),
    };
    Ok(Opened {
        content,
        text,
        password_owners: owners,
    })
}

/// Which statement this is, from its content. Names of senders and files are not relied
/// on.
pub fn file_kind(filename: &str, text: &str) -> Option<&'static str> {
    if has_ext(filename, ".txt") {
        return ORDER_EMAIL.is_match(text).then_some("paasa_order");
    }
    if has_ext(filename, ".pdf") {
        pdf_kind(text)
    } else {
        csv_kind(text)
    }
}

fn csv_kind(text: &str) -> Option<&'static str> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| py_regex(r"<[^>]+>"));
    static PPF: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)product\s*:.*ppf"));
    let lines: Vec<&str> = splitlines(text).collect();
    let first = lines.first().copied().unwrap_or("");
    let header = lower(&TAG.replace_all(first, "")).replace(['"', ' '], "");
    let columns: BTreeSet<&str> = header.split(',').collect();
    let has = |names: &[&str]| names.iter().all(|n| columns.contains(n));
    if has(&["dateacquired", "datesoldortransferred"]) {
        return Some("fidelity_closed");
    }
    if has(&["dateacquired", "costbasis", "sharesource"]) {
        return Some("fidelity_open");
    }
    if has(&["tradeid", "transactiontype", "tradeprice"]) {
        return Some("ibkr");
    }
    if has(&["symbol", "trade_type", "trade_id"]) {
        return Some("zerodha");
    }
    if lower(first).contains("nps transaction statement") {
        return Some("nps");
    }
    let head = lines
        .iter()
        .take(15)
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    if PPF.is_match(&head) {
        return Some("ppf");
    }
    None
}

fn pdf_kind(text: &str) -> Option<&'static str> {
    static SPACE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s+"));
    static EPF: LazyLock<Regex> = LazyLock::new(|| py_regex(r"provident fund|epfo"));
    static DEPOSIT: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(fixed|term) deposit"));
    let t = lower(&SPACE.replace_all(text, " "));
    let has = |s: &str| t.contains(s);
    if has("opening unit balance") && has("folio no") {
        return Some("cas");
    }
    if has("consolidated account statement") && has("cdsl demat account") {
        return Some("cdsl");
    }
    if has("consolidated transaction statement (cots)") {
        return Some("mfu");
    }
    if has("consolidated account statement")
        && has("summary of holdings as on")
        && has("during the period")
    {
        return Some("mfcentral");
    }
    if has("contract note") && has("trade no") {
        return Some(if has("zerodha broking") {
            "zerodha"
        } else {
            "contract_note"
        });
    }
    if has("nps transaction statement") {
        return Some("nps");
    }
    if has("passbook") && EPF.is_match(&t) {
        return Some("epf");
    }
    if has("paasa") || (has("weekly snapshot") && has("direct investing")) {
        return Some("paasa");
    }
    // One layout comes out without spaces.
    if t.replace(' ', "")
        .contains("depositconfirmation/renewaladvice")
    {
        return Some("hdfc_fd");
    }
    if DEPOSIT.is_match(&t) {
        for (bank, kind) in [
            ("hdfc bank", "hdfc_fd"),
            ("icici bank", "icici_fd"),
            ("state bank of india", "sbi_fd"),
        ] {
            if has(bank) {
                return Some(kind);
            }
        }
    }
    None
}

const PAN: &str = r"[A-Z]{5}\d{4}[A-Z]";

/// The most holder lines looked at in one file: a statement has a handful.
const MAX_HOLDERS: usize = 1000;

fn is_huf(pan: &str) -> bool {
    pan.get(3..4).is_some_and(|c| c.eq_ignore_ascii_case("H"))
}

/// A member's name as patterns, built once per file: anywhere, and at the start.
struct NamePattern<'p> {
    person: &'p Person,
    anywhere: Option<Regex>,
    at_start: Option<Regex>,
}

fn patterns(people: &[Person]) -> Vec<NamePattern<'_>> {
    people
        .iter()
        .map(|p| {
            let escaped = regex::escape(&p.name);
            NamePattern {
                person: p,
                anywhere: Regex::new(&format!("(?i){escaped}")).ok(),
                at_start: Regex::new(&format!(r"(?i)\A{escaped}")).ok(),
            }
        })
        .collect()
}

/// Python's `\b` at a byte offset: a word character on one side and not on the other.
fn boundary(text: &str, at: usize) -> bool {
    let before = text[..at]
        .chars()
        .next_back()
        .is_some_and(dhan_pytext::is_word);
    let after = text[at..].chars().next().is_some_and(dhan_pytext::is_word);
    before != after
}

/// Whether the name stands in the text with Python's word boundaries on both sides
/// (`\bname\b`). The boundaries are checked on the text itself, so that combining marks
/// in a name match as Python matches them.
fn has_word(re: &Regex, text: &str) -> bool {
    let mut from = 0;
    while let Some(m) = re.find_at(text, from) {
        if boundary(text, m.start()) && boundary(text, m.end()) {
            return true;
        }
        let Some(c) = text[m.start()..].chars().next() else {
            break;
        };
        from = m.start() + c.len_utf8();
    }
    false
}

/// Members whose full name stands as words in the text.
fn named(text: &str, names: &[NamePattern<'_>]) -> BTreeSet<i64> {
    static HUF: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\bHUF\b"));
    // It is also in the karta's name.
    let huf = HUF.is_match(&py_word_view(text));
    names
        .iter()
        .filter(|n| !huf || is_huf(&n.person.pan))
        .filter(|n| n.anywhere.as_ref().is_some_and(|re| has_word(re, text)))
        .map(|n| n.person.id)
        .collect()
}

/// Whose name this is. The first name decides: a middle name is often another member's.
fn holder(printed: &str, names: &[NamePattern<'_>]) -> BTreeSet<i64> {
    static HUF: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\bHUF\b"));
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)\A(M/?S|MRS?|MISS|DR|SHRI|SMT)\b\.?\s*"));
    if !HUF.is_match(&py_word_view(printed)) {
        let stripped = dhan_pytext::strip(printed);
        let view = py_word_view(stripped);
        let name = TITLE.find(&view).map_or(stripped, |m| &stripped[m.end()..]);
        let whole_word = name.contains(' ');
        let first: BTreeSet<i64> = names
            .iter()
            .filter(|n| {
                n.at_start
                    .as_ref()
                    .and_then(|re| re.find(name))
                    .is_some_and(|m| !whole_word || boundary(name, m.end()))
            })
            .map(|n| n.person.id)
            .collect();
        if !first.is_empty() {
            return first;
        }
    }
    named(printed, names)
}

/// Whose file this is: `Ok(member ID)`, or `Err(why it is not certain)`.
///
/// PANs and the password that worked come first, then the printed holder name, then a name
/// in the subject (pass it only for emails the household wrote), then the email address. A
/// name elsewhere proves nothing by itself: nominees are members too.
///
/// # Errors
/// Why the member is not certain.
pub fn find_member(
    opened: &Opened,
    people: &[Person],
    sent_to_or_from: &[String],
    subject: &str,
) -> Result<i64, &'static str> {
    static PANS: LazyLock<Regex> = LazyLock::new(|| py_regex(&format!(r"\b{PAN}\b")));
    static PAN_LABEL: LazyLock<Regex> = LazyLock::new(|| py_regex(&format!(r"PAN\s*:?\s*{PAN}\b")));
    static HOLDER: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?i)(?:(?:subscriber|holder|customer|depositor|member)(?:'s)?\s+name|member\s+id\s*/\s*name)\W+(.+)",
        )
    });
    static FD_HOLDER: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"(?m)^(?:Name Customer Number\n(.+?) \d{6,}|(.+?) Primary Customer ID\b.*|Name ?and ?Holding ?pattern (.+))$",
        )
    });
    let text = &opened.text;
    let view = py_word_view(text);
    let names = patterns(people);
    let pans: BTreeSet<&str> = PANS.find_iter(&view).map(|m| &text[m.range()]).collect();
    let mut certain: BTreeSet<i64> = people
        .iter()
        .filter(|p| pans.contains(p.pan.as_str()))
        .map(|p| p.id)
        .collect();
    // A password opens the file of anyone who shares its letters and date, so it names the
    // member only when the file prints no PAN of someone else's (owner's decision, migration
    // log item 16; Python let the password decide).
    let strangers = PAN_LABEL.find_iter(&view).any(|m| {
        let pan = text.get(m.end().saturating_sub(10)..m.end()).unwrap_or("");
        !people.iter().any(|p| p.pan.as_str() == pan)
    });
    if certain.is_empty() && strangers {
        return Err(NOT_A_MEMBER);
    }
    certain.extend(&opened.password_owners);
    if certain.len() > 1 {
        return Err("it matches more than one member");
    }
    if let Some(id) = certain.pop_first() {
        return Ok(id);
    }
    if PAN_LABEL.is_match(&view) {
        return Err(NOT_A_MEMBER);
    }

    let mut holders: Vec<&str> = HOLDER
        .captures_iter(&view)
        .filter_map(|c| c.get(1).map(|m| &text[m.range()]))
        .collect();
    holders.extend(
        FD_HOLDER
            .captures_iter(&view)
            .filter_map(|c| (1..=3).find_map(|i| c.get(i)).map(|m| &text[m.range()])),
    );
    if !holders.is_empty() {
        let unique: BTreeSet<&str> = holders.into_iter().collect();
        let found: BTreeSet<i64> = unique
            .into_iter()
            .take(MAX_HOLDERS)
            .flat_map(|h| holder(h, &names))
            .collect();
        return match found.len() {
            1 => Ok(found.into_iter().next().unwrap_or_default()),
            0 => Err(UNKNOWN_HOLDER),
            _ => Err("it matches more than one member"),
        };
    }

    let mut by_address = named(subject, &names);
    if by_address.is_empty() {
        by_address = people
            .iter()
            .filter(|p| p.addresses.iter().any(|a| sent_to_or_from.contains(a)))
            .map(|p| p.id)
            .collect();
    }
    let mentioned = named(text, &names);
    if by_address.len() != 1 || (!mentioned.is_empty() && by_address.is_disjoint(&mentioned)) {
        return Err(UNCLEAR);
    }
    by_address.pop_first().ok_or(UNCLEAR)
}
