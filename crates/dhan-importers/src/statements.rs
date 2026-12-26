//! Reads a Form 26AS, an income-tax challan receipt or an Annual Information Statement
//! (`app/engine/tax_statement_parser.py`). All three are text PDFs from government portals.
//! Error messages are Python's, word for word.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use dhan_domain::py_max;
use dhan_domain::statements::{AnnualInformation, ChallanReceipt, Form26As, TaxCredit};
use dhan_pytext::{self as pytext, float_or_error, py_regex, thousands};
use indexmap::IndexMap;
use regex::Regex;

use crate::text::pdf_text;

/// A statement that could not be read; the message is shown to the user. Debug output
/// leaves it out, as it can quote the file.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StatementError(pub String);

impl std::fmt::Debug for StatementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StatementError(..)")
    }
}

impl From<String> for StatementError {
    fn from(message: String) -> StatementError {
        StatementError(message)
    }
}

fn fail<T>(message: &str) -> Result<T, StatementError> {
    Err(StatementError(message.to_owned()))
}

/// One of the three statements.
#[derive(Clone, Debug, PartialEq)]
pub enum TaxStatement {
    Form26As(Form26As),
    Challan(ChallanReceipt),
    Ais(AnnualInformation),
}

impl TaxStatement {
    /// The PAN the statement is for.
    pub fn pan(&self) -> &str {
        match self {
            TaxStatement::Form26As(s) => &s.pan,
            TaxStatement::Challan(s) => &s.pan,
            TaxStatement::Ais(s) => &s.pan,
        }
    }

    /// The financial year, as printed (`2025-26`).
    pub fn fy_label(&self) -> &str {
        match self {
            TaxStatement::Form26As(s) => &s.fy_label,
            TaxStatement::Challan(s) => &s.fy_label,
            TaxStatement::Ais(s) => &s.fy_label,
        }
    }
}

// Limits that no real statement comes near, so that a crafted file cannot use up memory.
// Python had none; past them a name stops growing, further warnings are dropped, and a
// Form 26AS with more rows is refused.
/// Characters of a deductor's name, wrapped lines included.
const MAX_NAME: usize = 1000;
/// Rows of one deductor and section in a Form 26AS.
const MAX_CREDITS: usize = 10_000;
/// Bytes of warnings from one statement.
const MAX_WARNINGS: usize = 1 << 20;

/// A statement's warnings, up to [`MAX_WARNINGS`] bytes of them.
#[derive(Default)]
struct Warnings {
    list: Vec<String>,
    bytes: usize,
}

impl Warnings {
    fn push(&mut self, message: String) {
        if self.bytes + message.len() <= MAX_WARNINGS {
            self.bytes += message.len();
            self.list.push(message);
        }
    }
}

/// The first [`MAX_NAME`] characters.
fn capped(name: &str) -> String {
    name.chars().take(MAX_NAME).collect()
}

const PAN: &str = r"[A-Z]{5}\d{4}[A-Z]";
const AMOUNT: &str = r"\(?-?[\d,]+\.\d{2}\)?";
const DATE: &str = r"\d{2}-[A-Z][a-z]{2}-\d{4}";

/// Reads the statement in a PDF.
///
/// # Errors
/// Python's message when the PDF cannot be opened or is none of the three.
pub fn parse_tax_statement(file: &[u8]) -> Result<TaxStatement, StatementError> {
    parse_tax_statement_text(&pdf_text(file)?)
}

/// Reads the statement in a PDF's text.
///
/// # Errors
/// Python's message when the text is none of the three or cannot be read.
pub fn parse_tax_statement_text(text: &str) -> Result<TaxStatement, StatementError> {
    static CHALLAN: LazyLock<Regex> = LazyLock::new(|| py_regex("(?i)Challan Receipt"));
    if text.contains("Annual Tax Statement") {
        return parse_26as(text).map(TaxStatement::Form26As);
    }
    if CHALLAN.is_match(text) {
        return parse_challan(text).map(TaxStatement::Challan);
    }
    if text.contains("Annual Information Statement") {
        return parse_ais(text).map(TaxStatement::Ais);
    }
    fail("This is not a Form 26AS, an AIS or an income tax challan receipt")
}

// ── Form 26AS ─────────────────────────────────────────────────────────────────

/// `(285.00)` and `-285.00` both mean a reversal.
fn money(text: &str) -> Result<f64, StatementError> {
    let digits: String = text.chars().filter(|c| !"(),-".contains(*c)).collect();
    let value = float_or_error(&digits)?;
    Ok(if text.contains(['(', '-']) {
        -value
    } else {
        value
    })
}

/// The text after each `PART-I`, `PART II`... heading at the start of a line; the first
/// part of each name only.
fn parts(text: &str) -> HashMap<String, &str> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?m)^PART[ -]([IVX]+)\b"));
    let heads: Vec<_> = HEAD.captures_iter(text).collect();
    let mut out = HashMap::new();
    for (i, head) in heads.iter().enumerate() {
        let start = head.get(0).map_or(0, |m| m.end());
        let end = heads
            .get(i + 1)
            .and_then(|next| next.get(0))
            .map_or(text.len(), |m| m.start());
        out.entry(head[1].to_owned()).or_insert(&text[start..end]);
    }
    out
}

/// Each deductor's credits under each section in one part of the Form 26AS.
fn credits(body: &str, warnings: &mut Warnings) -> Result<Vec<TaxCredit>, StatementError> {
    static PARTY: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(&format!(
            r"^\d+ (.+) ([A-Z]{{4}}\d{{5}}[A-Z]) ({AMOUNT}) ({AMOUNT}) ({AMOUNT})$"
        ))
    });
    // The status column is absent from Part II (Form 15G and 15H), where no tax is deducted.
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(&format!(
            r"^\d+ (\S+) {DATE} (?:([A-Z]) )?(?:{DATE}|-) (?:\S+ )?({AMOUNT}) ({AMOUNT}) ({AMOUNT})$"
        ))
    });
    let mut found: Vec<TaxCredit> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut party: Option<(String, String)> = None;
    let (mut stated, mut seen) = (0.0, 0.0);
    // A long name goes on below the line with its figures.
    let mut naming = false;
    let close = |party: &Option<(String, String)>, stated: f64, seen: f64, w: &mut Warnings| {
        if let Some((name, _)) = party
            && (stated - seen).abs() > 1.0
        {
            w.push(format!(
                "{name}: the entries read from Form 26AS do not add up to its total; check them"
            ));
        }
    };
    for line in pytext::splitlines(body) {
        let line = pytext::strip(line);
        if let Some(m) = PARTY.captures(line) {
            close(&party, stated, seen, warnings);
            let total = money(&m[3])?;
            party = Some((capped(&m[1]), m[2].to_owned()));
            (stated, seen, naming) = (total, 0.0, true);
        } else if line.starts_with("Sr. No.") || line.starts_with("Assessee PAN") {
            naming = false;
        } else if let (Some((name, tan)), Some(m)) = (&party, ENTRY.captures(line)) {
            naming = false;
            let key = (tan.clone(), m[1].to_owned());
            if !index.contains_key(&key) && found.len() >= MAX_CREDITS {
                return fail("Could not read this Form 26AS");
            }
            let at = *index.entry(key).or_insert_with(|| {
                found.push(TaxCredit {
                    name: name.clone(),
                    tan: tan.clone(),
                    section: m[1].to_owned(),
                    ..TaxCredit::default()
                });
                found.len() - 1
            });
            let gross = money(&m[3])?;
            let deducted = money(&m[4])?;
            let deposited = money(&m[5])?;
            seen += gross;
            let row = &mut found[at];
            row.gross += gross;
            let booked = match m.get(2).map(|s| s.as_str()) {
                // Booked against the PAN: Final, or Provisional (government).
                None | Some("F" | "P") => deposited,
                _ => 0.0,
            };
            row.tax += booked;
            row.unconfirmed += deducted - booked;
        } else if naming
            && let Some((name, _)) = &mut party
            && !line.is_empty()
        {
            let room = MAX_NAME.saturating_sub(name.chars().count());
            if room > 0 {
                name.push(' ');
                name.extend(line.chars().take(room - 1));
            }
        }
    }
    close(&party, stated, seen, warnings);
    Ok(found)
}

fn parse_26as(text: &str) -> Result<Form26As, StatementError> {
    static PAN_AT: LazyLock<Regex> = LazyLock::new(|| py_regex(&format!(r"\(PAN\)\s*({PAN})")));
    static YEAR: LazyLock<Regex> = LazyLock::new(|| py_regex(r"Financial Year\s*(\d{4}-\d{2})"));
    let pan = PAN_AT.captures(text);
    let year = YEAR.captures(text);
    let parts = parts(text);
    let (Some(pan), Some(year), Some(first)) = (pan, year, parts.get("I")) else {
        return fail("Could not read this Form 26AS");
    };
    let mut warnings = Warnings::default();
    let mut tds = credits(first, &mut warnings)?;
    tds.extend(credits(
        parts.get("II").copied().unwrap_or(""),
        &mut warnings,
    )?);
    let tcs = credits(parts.get("VI").copied().unwrap_or(""), &mut warnings)?;
    for (name, what) in [
        ("III", "winnings or benefits (Part III)"),
        ("IV", "property, rent or crypto tax (Part IV)"),
        ("V", "crypto sales (Part V)"),
    ] {
        if parts
            .get(name)
            .is_some_and(|body| !body.contains("No Transactions Present"))
        {
            warnings.push(format!(
                "Form 26AS also lists {what}, which this app cannot read; add it by hand"
            ));
        }
    }
    Ok(Form26As {
        pan: pan[1].to_owned(),
        fy_label: year[1].to_owned(),
        tds,
        tcs,
        warnings: warnings.list,
    })
}

// ── Challan receipt ───────────────────────────────────────────────────────────

fn parse_challan(text: &str) -> Result<ChallanReceipt, StatementError> {
    let value = |label: &str, pattern: &str| -> Result<String, StatementError> {
        let re = pytext::py_regex_cached(&format!(r"(?mi)^{label}\s*:\s*{pattern}"));
        re.captures(text)
            .map(|m| m[1].to_owned())
            .ok_or_else(|| StatementError("Could not read this challan receipt".into()))
    };
    if value("Major Head", r".*\((\d{4})\)")? != "0021"
        || !matches!(
            value("Minor Head", r".*\((\d{3})\)")?.as_str(),
            "100" | "300"
        )
    {
        return fail("This challan is not advance or self-assessment income tax");
    }
    let pan = value("PAN", &format!("({PAN})"))?;
    let fy_label = value("Financial Year", r"(\d{4}-\d{2})")?;
    let bsr_code = value("BSR code", r"(\w{7})")?;
    let (y, m, d) = pytext::strptime_d_b_y(&value("Date of Deposit", &format!("({DATE})"))?)?;
    let serial = value("Challan No", r"(\d{1,5})\b")?;
    let amount =
        float_or_error(&value(r"Amount \(in Rs\.\)", r"\D*([\d,]+(?:\.\d+)?)")?.replace(',', ""))?;
    Ok(ChallanReceipt {
        pan,
        fy_label,
        bsr_code,
        date: format!("{y:04}-{m:02}-{d:02}"),
        serial,
        amount,
    })
}

// ── Annual Information Statement ──────────────────────────────────────────────

/// Drops a trailing `(TAN)` or `(PAN.code)` from a payer's name.
static TRAILING_ID: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\([^()]*\d[^()]*\)?$"));

/// One spelling per company: the same payer appears under its TAN and its PAN.
fn company(name: &str) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| py_regex("[a-z0-9]+"));
    let plain = pytext::lower(&TRAILING_ID.replace_all(name, ""));
    WORD.find_iter(&plain)
        .map(|w| {
            if w.as_str() == "ltd" {
                "limited"
            } else {
                w.as_str()
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    RefundInterest,
    SavingsInterest,
    DepositInterest,
    OtherInterest,
    Dividends,
    Sales,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Kind::RefundInterest => "refund_interest",
            Kind::SavingsInterest => "savings_interest",
            Kind::DepositInterest => "deposit_interest",
            Kind::OtherInterest => "other_interest",
            Kind::Dividends => "dividends",
            Kind::Sales => "sales",
        }
    }

    fn total(self, out: &mut AnnualInformation) -> &mut f64 {
        match self {
            Kind::RefundInterest => &mut out.refund_interest,
            Kind::SavingsInterest => &mut out.savings_interest,
            Kind::DepositInterest => &mut out.deposit_interest,
            Kind::OtherInterest => &mut out.other_interest,
            Kind::Dividends => &mut out.dividends,
            Kind::Sales => &mut out.sales,
        }
    }
}

fn ais_kind(code: &str, description: &str) -> Option<Kind> {
    let low = pytext::lower(description);
    if low.contains("interest") && low.contains("refund") {
        Some(Kind::RefundInterest)
    } else if code == "SFT-016(SB)" {
        Some(Kind::SavingsInterest)
    } else if code.starts_with("SFT-016") || code == "TDS-194A" {
        Some(Kind::DepositInterest)
    } else if code == "TDS-193" {
        Some(Kind::OtherInterest)
    } else if matches!(code, "SFT-015" | "TDS-194" | "TDS-194K") {
        Some(Kind::Dividends)
    } else if (code.starts_with("SFT-17") || code.starts_with("SFT-18")) && low.starts_with("sale")
    {
        Some(Kind::Sales)
    } else {
        None
    }
}

/// The item whose entries are being added up: payer, `TDS` or `SFT`, stated total.
struct Checking {
    payer: String,
    source: String,
    stated: f64,
}

/// Amounts by source (`TDS`, `SFT`), in the order first seen as a Python dict keeps them.
type BySource = IndexMap<String, f64>;

/// `parse_ais`'s state as it goes through the lines.
struct AisReader {
    out: AnnualInformation,
    /// (kind, company) to amounts by source.
    reported: IndexMap<(Kind, String), BySource>,
    warnings: Warnings,
    checking: Option<Checking>,
    seen: f64,
    entries: HashSet<String>,
    /// One display name per company, the first seen.
    names: HashMap<String, String>,
}

// "1 SFT-015 Dividend income (SFT-015) SOME COMPANY LIMITED (AAACX0000X.AZ000) 2 1,251"
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| py_regex(r"^\d+ ([A-Z]{2,}-\S+) (.+) (\d+) ([\d,]+(?:\.\d+)?)$"));
static ENTRY: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^\d+ .*\bActive$"));

impl AisReader {
    fn close(&mut self) {
        if let Some(c) = &self.checking
            && (c.stated - self.seen).abs() > 1.0
        {
            self.warnings.push(format!(
                "{}: the entries read from the AIS do not add up to its total; check them",
                c.payer
            ));
        }
    }

    fn item(&mut self, m: &regex::Captures<'_>) -> Result<(), StatementError> {
        static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
            py_regex(
                r"^(.*\((?:Section |SFT).*?\)+)(?: - (?:Savings|Term Deposit|Recurring Deposit|Others?))? (.+)$",
            )
        });
        // Reported again elsewhere (Form 16, Form 26AS), or not income at all.
        static EXPECTED: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^TDS-(192|192A|Ann\..*)$"));
        static NAME_ID: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s*\([^()]*\d[^()]*\)?$"));
        self.close();
        self.checking = None;
        self.seen = 0.0;
        self.entries.clear();
        let (code, label) = (&m[1], &m[2]);
        let amount = money(&m[4])?;
        let (description, payer) = SOURCE.captures(label).map_or((label, label), |s| {
            let text = |i| s.get(i).map_or("", |g: regex::Match<'_>| g.as_str());
            (text(1), text(2))
        });
        match ais_kind(code, description) {
            Some(Kind::Sales) => self.out.sales += amount,
            Some(kind) => {
                let source: String = code.chars().take(3).collect();
                let key = company(payer);
                self.names
                    .entry(key.clone())
                    .or_insert_with(|| NAME_ID.replace_all(payer, "").into_owned());
                *self
                    .reported
                    .entry((kind, key))
                    .or_default()
                    .entry(source.clone())
                    .or_insert(0.0) += amount;
                self.checking = Some(Checking {
                    payer: payer.to_owned(),
                    source,
                    stated: amount,
                });
            }
            None => {
                if amount != 0.0
                    && !EXPECTED.is_match(code)
                    && !pytext::lower(description).starts_with("purchase")
                {
                    self.warnings.push(
                        format!(
                            "The AIS also lists Rs {}: {label}. This app does not fill that in; check whether it is income",
                            thousands(amount)
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    fn entry(&mut self, line: &str) -> Result<(), StatementError> {
        let Some(c) = &self.checking else {
            return Ok(());
        };
        let entry = line.split_once(' ').map_or("", |(_, rest)| rest);
        if !self.entries.insert(entry.to_owned()) {
            self.warnings.push(format!(
                "{}: the AIS lists the same entry twice; check it is not a duplicate",
                c.payer
            ));
        }
        let words: Vec<&str> = pytext::split(line).collect();
        let numbers = &words[..words.len().saturating_sub(1)];
        // A TDS entry ends "paid, deducted, deposited"; the others end with the amount.
        let back = if c.source == "TDS" { 3 } else { 1 };
        // Python crashed here; the AIS is reported unreadable instead.
        let Some(at) = numbers.len().checked_sub(back) else {
            return fail("Could not read this AIS");
        };
        self.seen += money(numbers[at])?;
        Ok(())
    }

    /// A payer that deducts tax reports the same income twice, so the larger report counts.
    fn finish(mut self) -> AnnualInformation {
        self.close();
        let mut out = self.out;
        out.warnings = self.warnings.list;
        let mut payers: IndexMap<&str, IndexMap<String, f64>> = IndexMap::new();
        for ((kind, key), by_source) in self.reported {
            let amount = by_source.values().copied().reduce(py_max).unwrap_or(0.0);
            *kind.total(&mut out) += amount;
            let name = self.names.get(&key).cloned().unwrap_or_default();
            payers.entry(kind.name()).or_default().insert(name, amount);
        }
        out.payers = payers
            .into_iter()
            .map(|(kind, by_name)| (kind.to_owned(), by_name.into_iter().collect()))
            .collect();
        out
    }
}

/// Reads the AIS's income totals. A starting point only: the AIS can repeat, misstate or
/// miss income.
///
/// # Errors
/// Python's message when the PAN or year is missing or a figure is not a number. Where
/// Python crashed (an entry line with too few figures), the AIS is reported unreadable.
pub fn parse_ais(text: &str) -> Result<AnnualInformation, StatementError> {
    static PAN_ANY: LazyLock<Regex> = LazyLock::new(|| py_regex(&format!(r"\b{PAN}\b")));
    static YEAR: LazyLock<Regex> = LazyLock::new(|| py_regex(r"Financial Year\s*(\d{4}-\d{2})"));
    let (Some(pan), Some(year)) = (PAN_ANY.find(text), YEAR.captures(text)) else {
        return fail("Could not read this AIS");
    };
    let mut reader = AisReader {
        out: AnnualInformation {
            pan: pan.as_str().to_owned(),
            fy_label: year[1].to_owned(),
            ..AnnualInformation::default()
        },
        reported: IndexMap::new(),
        warnings: Warnings::default(),
        checking: None,
        seen: 0.0,
        entries: HashSet::new(),
        names: HashMap::new(),
    };
    for line in pytext::splitlines(text) {
        let line = pytext::strip(line);
        if let Some(m) = ITEM.captures(line) {
            reader.item(&m)?;
        } else if reader.checking.is_some() && ENTRY.is_match(line) {
            reader.entry(line)?;
        }
    }
    Ok(reader.finish())
}
