//! EPFO member passbooks as PDF (`app/importers/epf_pdf_importer.py`). Only page 1 is read:
//! page 2 holds the taxable breakdown, whose interest splits would add rows twice.
//!
//! Each row becomes contributions (employee, employer, pension), transfers in, interest,
//! TDS or a withdrawal on the one EPF asset of the member ID. The rows are checked against
//! the printed totals and closing balance: a small shortfall on the employee side is TDS that
//! EPFO deducted without listing it; anything else they do not explain is a warning.

use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType, py_sum, sha256_hex};
use dhan_pdf::{Pdf, PdfError};
use dhan_pytext::{self as pytext, py_float, py_regex, round_to_int, thousands};
use jiff::civil::Date;
use regex::{Captures, Regex};

use crate::importer::{ImportOptions, Importer};
use crate::result::{EpfClosing, Format, ImportResult, ParsedTransaction, Source};
use crate::text::clip;
use crate::zerodha::civil;

const COLUMNS: [&str; 3] = ["employee", "employer", "pension"];
/// s.206AA, without a valid PAN; otherwise 10%.
const TDS_MAX_RATE: f64 = 0.20;

/// The most rows read from one passbook. A year's passbook has about forty and the old
/// layout covered at most a working life; a crafted file could otherwise make millions.
/// Python had no limit.
const MAX_ROWS: usize = 10_000;

/// What a passbook holds beyond its rows (`EPFImportResult`).
#[derive(Clone, PartialEq)]
pub struct EpfPassbook {
    pub result: ImportResult,
    pub member_id: String,
    pub establishment_name: String,
    pub print_date: Option<Date>,
    pub grand_total_emp_deposit: f64,
    pub grand_total_er_deposit: f64,
}

impl std::fmt::Debug for EpfPassbook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EpfPassbook")
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

/// `prefix_` and the SHA-256 of the parts joined by `|` (`_sha256_id`).
pub fn epf_txn_id(parts: &[&str]) -> String {
    format!("epf_{}", sha256_hex(&parts.join("|")))
}

/// `'1,234'` as a number; `None` where Python's `float()` fails (`_parse_amount`).
fn amount(text: &str) -> Option<f64> {
    let cleaned = text.replace(',', "");
    let cleaned = pytext::strip(&cleaned);
    if cleaned.is_empty() {
        return None;
    }
    py_float(cleaned)
}

fn amount_or_zero(text: &str, errors: &mut Vec<String>, what: &str) -> f64 {
    amount(text).unwrap_or_else(|| {
        errors.push(format!("Unparseable amount for {what}"));
        0.0
    })
}

/// `MMYYYY` as the last day of that month.
fn month_end(text: &str) -> Option<Date> {
    let text = pytext::strip(text);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() != 6 {
        return None;
    }
    let month = pytext::py_int(&chars[..2].iter().collect::<String>())?;
    let year = pytext::py_int(&chars[2..].iter().collect::<String>())?;
    let first = civil(i32::try_from(year).ok()?, u8::try_from(month).ok()?, 1)?;
    // Python's `calendar.monthrange` refuses year 0.
    (year >= 1).then(|| first.last_of_month())
}

/// `DD/MM/YYYY` or `DD-MM-YYYY` at the start.
fn day(text: &str) -> Option<Date> {
    static DAY: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A(\d{2})[/\-](\d{2})[/\-](\d{4})"));
    let m = DAY.captures(pytext::strip(text))?;
    let part = |i: usize| pytext::py_int(&m[i]);
    let (d, mon, year) = (part(1)?, part(2)?, part(3)?);
    if year < 1 {
        return None;
    }
    civil(
        i32::try_from(year).ok()?,
        u8::try_from(mon).ok()?,
        u8::try_from(d).ok()?,
    )
}

/// `strftime("%Y-%m-%d")`: an early year unpadded, as on Linux.
fn strftime_day(d: Date) -> String {
    format!("{}-{:02}-{:02}", d.year(), d.month(), d.day())
}

/// Each wrapped contribution on one line, its due month as MMYYYY, as in the earlier layout
/// (`_join_wrapped`).
fn join_wrapped(lines: &[&str]) -> Vec<String> {
    static START: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?i)\ACont\.\s+For\s+(?:the\s+)?Due-Month$"));
    static CREDIT: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"\A([A-Za-z]{3}-\d{4}\s+\d{2}-\d{2}-\d{4}\s+CR)\s+([\d,\s]+)$"));
    static DUE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\A(\d{4})(\d{2})\z"));
    let lines: Vec<&str> = lines.iter().map(|l| pytext::strip(l)).collect();
    let mut joined = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let row = (i + 2 < lines.len() && START.is_match(lines[i]))
            .then(|| CREDIT.captures(lines[i + 1]))
            .flatten();
        let due = row.as_ref().and_then(|_| DUE.captures(lines[i + 2]));
        if let (Some(row), Some(due)) = (row, due) {
            joined.push(format!(
                "{} Cont. For Due-Month {}{} {}",
                &row[1], &due[2], &due[1], &row[2]
            ));
            i += 3;
        } else {
            joined.push(lines[i].to_owned());
            i += 1;
        }
    }
    joined
}

/// The printed totals, by kind (`_printed_totals`); a later line wins.
#[derive(Debug, Default)]
struct Printed {
    opening: Option<[f64; 3]>,
    contributions: Option<[f64; 3]>,
    transfers: Option<[f64; 3]>,
    withdrawals: Option<[f64; 3]>,
    closing: Option<[f64; 3]>,
}

fn printed_totals(lines: &[String]) -> Printed {
    const THREE: &str = r".*?\s([\d,]+)\s+([\d,]+)\s+([\d,]+)$";
    static PATTERNS: LazyLock<[Regex; 5]> = LazyLock::new(|| {
        [
            format!(r"\AOB\s+Int\.\s+Updated upto\b{THREE}"),
            format!(r"(?i)\ATotal\s+Contributions\b{THREE}"),
            format!(r"(?i)\ATotal\s+Transfer-Ins\b{THREE}"),
            format!(r"(?i)\ATotal\s+Withdrawals\b{THREE}"),
            format!(r"(?i)\AClosing Balance\b{THREE}"),
        ]
        .map(|p| py_regex(&p))
    });
    let mut found = Printed::default();
    for line in lines {
        let view = pytext::py_word_view(line);
        for (k, pattern) in PATTERNS.iter().enumerate() {
            if let Some(m) = pattern.captures(&view) {
                let three = [1, 2, 3].map(|i| amount(&m[i]).filter(|v| *v != 0.0).unwrap_or(0.0));
                let slot = match k {
                    0 => &mut found.opening,
                    1 => &mut found.contributions,
                    2 => &mut found.transfers,
                    3 => &mut found.withdrawals,
                    _ => &mut found.closing,
                };
                *slot = Some(three);
            }
        }
    }
    found
}

/// The column of a row's share: pension, employer or employee (`_column`).
fn column(notes: &str) -> usize {
    if notes.contains("EPS") {
        2
    } else {
        usize::from(notes.contains("Employer"))
    }
}

/// Reads EPFO member passbooks.
#[derive(Clone, Copy, Debug, Default)]
pub struct EpfImporter;

impl EpfImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(EpfImporter)
    }

    /// The passbook and what it holds beyond its rows.
    pub fn read(file: &[u8]) -> EpfPassbook {
        match Pdf::open(file, None) {
            Ok(pdf) if pdf.page_count() == 0 => {
                let mut book = EpfPassbook::empty();
                book.result.errors.push("PDF has no pages".into());
                book
            }
            Ok(pdf) => parse_epf_text(&pdf.first_text()),
            Err(e) => {
                let mut book = EpfPassbook::empty();
                // pdfminer's words for a file that is no PDF; a locked one has none.
                let why = match e {
                    PdfError::NotPdf => "No /Root object! - Is this really a PDF?",
                    PdfError::WrongPassword | PdfError::UnsupportedEncryption => "",
                };
                book.result.errors.push(format!("Parse error: {why}"));
                book
            }
        }
    }
}

impl EpfPassbook {
    fn empty() -> EpfPassbook {
        EpfPassbook {
            result: ImportResult::new(Source::EpfPdf),
            member_id: String::new(),
            establishment_name: String::new(),
            print_date: None,
            grand_total_emp_deposit: 0.0,
            grand_total_er_deposit: 0.0,
        }
    }
}

impl Importer for EpfImporter {
    fn source(&self) -> Source {
        Source::Epf
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Epf
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        EpfImporter::read(file).result
    }
}

/// Reads the text of a passbook's first page.
pub fn parse_epf_text(page: &str) -> EpfPassbook {
    let mut book = EpfPassbook::empty();
    let raw: Vec<&str> = pytext::splitlines(page).collect();
    let lines = join_wrapped(&raw);
    let Some(member_id) = member_id(&lines) else {
        book.result
            .errors
            .push("Could not extract Member ID from PDF".into());
        return book;
    };
    // Each row copies both: a crafted passbook could otherwise fill memory.
    let member_id = clip(&member_id).to_owned();
    book.member_id.clone_from(&member_id);
    clip(&establishment_name(&lines).unwrap_or_default()).clone_into(&mut book.establishment_name);
    book.print_date = print_date(&lines);
    let mut reader = Rows {
        member_id: &member_id,
        asset_name: format!("EPF \u{2014} {}", book.establishment_name),
        print_date: book.print_date,
        transactions: Vec::new(),
        errors: Vec::new(),
        grand_total_emp: 0.0,
        grand_total_er: 0.0,
        sentinel_seq: 0,
        last_interest: None,
        too_many: false,
    };
    if let Err(e) = reader.read(&lines) {
        book.result.errors.push(format!("Parse error: {e}"));
        return book;
    }
    if reader.too_many {
        book.result.errors.push(format!(
            "This passbook has more than {MAX_ROWS} entries, more than a real one has; it was not read."
        ));
        return book;
    }
    book.result.errors.extend(reader.errors);
    book.result.transactions = reader.transactions;
    book.grand_total_emp_deposit = reader.grand_total_emp;
    book.grand_total_er_deposit = reader.grand_total_er;
    if let Err(e) = check_against_totals(&mut book.result, &member_id, &lines) {
        book.result.errors.push(format!("Parse error: {e}"));
    }
    book
}

fn member_id(lines: &[String]) -> Option<String> {
    static MEMBER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"Member ID/Name\s+(\w+)\s*/"));
    lines
        .iter()
        .find_map(|l| MEMBER.captures(l).map(|m| pytext::strip(&m[1]).to_owned()))
}

/// The establishment's name: on its label's line in the old layout, and in the new one
/// split between the line before (`CODE / NAME`) and the line after.
fn establishment_name(lines: &[String]) -> Option<String> {
    static SAME_LINE: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Establishment ID/Name\s+\S+\s*/\s*(.+)"));
    static AFTER_SLASH: LazyLock<Regex> = LazyLock::new(|| py_regex(r"/\s*(.+)"));
    static SKIP: LazyLock<Regex> =
        LazyLock::new(|| py_regex("Member|lnL;|UAN|Date of Birth|EPF Passbook|fo\u{d9}kh"));
    for (i, line) in lines.iter().enumerate() {
        if !line.contains("Establishment ID/Name") {
            continue;
        }
        if let Some(m) = SAME_LINE.captures(line) {
            return Some(pytext::strip(&m[1]).to_owned());
        }
        let mut parts = Vec::new();
        if i > 0
            && let Some(m) = AFTER_SLASH.captures(pytext::strip(&lines[i - 1]))
        {
            parts.push(pytext::strip(&m[1]).to_owned());
        }
        if let Some(next) = lines.get(i + 1).map(|l| pytext::strip(l))
            && !next.is_empty()
            && !SKIP.is_match(next)
        {
            parts.push(next.to_owned());
        }
        if !parts.is_empty() {
            return Some(parts.join(" "));
        }
    }
    None
}

fn print_date(lines: &[String]) -> Option<Date> {
    static PRINTED: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?:eqfnzr|Printed On)[^0-9]*(\d{2}-\d{2}-\d{4})"));
    lines
        .iter()
        .find_map(|l| PRINTED.captures(l))
        .and_then(|m| day(&m[1]))
}

/// The state of reading the rows (`_parse_transactions`).
struct Rows<'a> {
    member_id: &'a str,
    asset_name: String,
    print_date: Option<Date>,
    transactions: Vec<ParsedTransaction>,
    errors: Vec<String>,
    grand_total_emp: f64,
    grand_total_er: f64,
    /// Tells apart rows with no date to go by, which all fall on 1 January 1970.
    sentinel_seq: u32,
    last_interest: Option<Date>,
    /// Rows past [`MAX_ROWS`] were met and dropped.
    too_many: bool,
}

/// `round(x * 100)` as text, or Python's `OverflowError` message.
fn paise(x: f64) -> Result<String, String> {
    round_to_int(x * 100.0)
}

impl Rows<'_> {
    fn push(&mut self, kind: TxnType, day: Date, amount: f64, txn_id: String, notes: &str) {
        if self.transactions.len() >= MAX_ROWS {
            self.too_many = true;
            return;
        }
        let mut t = ParsedTransaction::new(
            Source::EpfPdf,
            AssetType::Epf,
            &self.asset_name,
            self.member_id,
            kind,
            day,
        );
        t.amount_inr = amount;
        t.txn_id = txn_id;
        t.notes = Some(notes.to_owned());
        self.transactions.push(t);
    }

    /// A day to file a row under when the row has none: the last interest, the print date,
    /// or 1 January 1970 with a count.
    fn fallback(&mut self, with_interest: bool) -> (Date, String) {
        let found = if with_interest {
            self.last_interest.or(self.print_date)
        } else {
            self.print_date
        };
        if let Some(d) = found {
            return (d, String::new());
        }
        self.sentinel_seq += 1;
        (
            Date::constant(1970, 1, 1),
            format!("|{}", self.sentinel_seq),
        )
    }

    fn read(&mut self, lines: &[String]) -> Result<(), String> {
        for line in lines {
            let line = pytext::strip(line);
            if !line.is_empty() {
                self.line(line)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn line(&mut self, line: &str) -> Result<(), String> {
        static GRAND: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\AGrand Total\b"));
        static GRAND_FIGURES: LazyLock<Regex> = LazyLock::new(|| {
            py_regex(r"\AGrand Total\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)")
        });
        static TOTAL: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"(?i)\ATotal\s+(Contributions|Transfer|Withdrawals)\b"));
        static CONTRIBUTION: LazyLock<Regex> = LazyLock::new(|| {
            py_regex(
                r"Cont\.\s+For\s+(?:Due-Month\s+)?(\d{6})\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)",
            )
        });
        static INTEREST: LazyLock<Regex> = LazyLock::new(|| {
            py_regex(
                r"\AInt\.\s+Updated upto\s+(\d{2}/\d{2}/\d{4})\s+([\d,]+)\s+([\d,]+)\s+([\d,]+)",
            )
        });
        static TDS: LazyLock<Regex> = LazyLock::new(|| {
            py_regex(r"\ADeduction of TDS\b.*?([-\d,]+)\s+([-\d,]+)\s+([-\d,]+)\s*$")
        });
        static CLAIM: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"\AClaim:\s+Against PARA 57\(1\)\s+([\d,]+)\s+([\d,]+)"));
        static CREDIT: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"\A[A-Za-z]{3}-\d{4}\s+(\d{2}-\d{2}-\d{4})\s+CR\b"));
        static FIGURE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"[\d,]+"));
        let view = pytext::py_word_view(line);
        if GRAND.is_match(&view) {
            if let Some(m) = GRAND_FIGURES.captures(line) {
                self.grand_total_emp =
                    amount_or_zero(&m[1], &mut self.errors, "Grand Total employee deposit");
                self.grand_total_er =
                    amount_or_zero(&m[2], &mut self.errors, "Grand Total employer deposit");
            }
            return Ok(());
        }
        if TOTAL.is_match(&view) {
            return Ok(());
        }
        if let Some(m) = CONTRIBUTION.captures(line) {
            return self.contribution(&m);
        }
        if let Some(m) = INTEREST.captures(line) {
            return self.interest(&m);
        }
        if let Some(m) = TDS.captures(&view) {
            return self.tds(&m, line);
        }
        if let Some(m) = CLAIM.captures(line) {
            return self.claim(&m, line);
        }
        if let Some(m) = CREDIT.captures(&view)
            && !pytext::lower(line).contains("cont. for")
        {
            let Some(day) = day(&m[1]) else {
                return Ok(());
            };
            let tokens: Vec<&str> = FIGURE.find_iter(line).map(|t| t.as_str()).collect();
            if tokens.len() < 5 {
                return Ok(());
            }
            let last = &tokens[tokens.len() - 5..];
            let figures = [last[2], last[3], last[4]].map(amount);
            if figures.iter().all(Option::is_none) {
                self.errors
                    .push(format!("Unparseable transfer-in amounts for line: {line}"));
                return Ok(());
            }
            let [emp, er, eps] = figures.map(|f| f.unwrap_or(0.0));
            if emp == 0.0 && er == 0.0 && eps == 0.0 {
                return Ok(());
            }
            let key = day.to_string();
            for (value, tag, notes) in [
                (emp, "TRANSFER_IN_EMP", "Transfer In - Employee Share"),
                (er, "TRANSFER_IN_ER", "Transfer In - Employer Share"),
                (eps, "TRANSFER_IN_EPS", "Transfer In - Pension (EPS)"),
            ] {
                if value > 0.0 {
                    let txn_id = epf_txn_id(&[self.member_id, tag, &key, &paise(value)?]);
                    self.push(TxnType::Contribution, day, -value, txn_id, notes);
                }
            }
        }
        Ok(())
    }

    fn contribution(&mut self, m: &Captures) -> Result<(), String> {
        let due = &m[1];
        let emp = amount_or_zero(
            &m[4],
            &mut self.errors,
            &format!("contribution {due} employee"),
        );
        let er = amount_or_zero(
            &m[5],
            &mut self.errors,
            &format!("contribution {due} employer"),
        );
        let eps = amount_or_zero(&m[6], &mut self.errors, &format!("contribution {due} EPS"));
        let Some(day) = month_end(due) else {
            return Ok(());
        };
        for (value, tag, notes) in [
            (emp, "CONTRIB_EMP", "Employee Share"),
            (er, "CONTRIB_ER", "Employer Share"),
            (eps, "CONTRIB_EPS", "Pension Contribution (EPS)"),
        ] {
            if value > 0.0 {
                let txn_id = epf_txn_id(&[self.member_id, tag, due, &paise(value)?]);
                self.push(TxnType::Contribution, day, -value, txn_id, notes);
            }
        }
        Ok(())
    }

    fn interest(&mut self, m: &Captures) -> Result<(), String> {
        let Some(day) = day(&m[1]) else {
            return Ok(());
        };
        let printed = &m[1];
        let emp = amount_or_zero(
            &m[2],
            &mut self.errors,
            &format!("interest {printed} employee"),
        );
        let er = amount_or_zero(
            &m[3],
            &mut self.errors,
            &format!("interest {printed} employer"),
        );
        let eps = amount_or_zero(&m[4], &mut self.errors, &format!("interest {printed} EPS"));
        // Not yet credited.
        if emp == 0.0 && er == 0.0 && eps == 0.0 {
            return Ok(());
        }
        self.last_interest = Some(day);
        let key = strftime_day(day);
        // The pension interest is recorded even when it is 0.
        for (value, tag, notes) in [
            (emp, "INTEREST_EMP", "Employee Interest"),
            (er, "INTEREST_ER", "Employer Interest"),
            (eps, "INTEREST_EPS", "EPS Interest"),
        ] {
            let txn_id = epf_txn_id(&[self.member_id, tag, &key, &paise(value)?]);
            self.push(TxnType::Interest, day, value, txn_id, notes);
        }
        Ok(())
    }

    fn tds(&mut self, m: &Captures, line: &str) -> Result<(), String> {
        let figures = [&m[1], &m[2], &m[3]].map(amount);
        if figures.iter().all(Option::is_none) {
            self.errors
                .push(format!("Unparseable TDS amounts for line: {line}"));
            return Ok(());
        }
        let [emp, er, _] = figures.map(|f| f.unwrap_or(0.0));
        let (day, suffix) = self.fallback(true);
        let key = strftime_day(day);
        for (value, tag) in [(emp, "TDS_EMP"), (er, "TDS_ER")] {
            if value != 0.0 {
                let txn_id =
                    epf_txn_id(&[self.member_id, tag, &key, &paise(value.abs())?, &suffix]);
                self.push(TxnType::Interest, day, value, txn_id, "TDS Deduction");
            }
        }
        Ok(())
    }

    fn claim(&mut self, m: &Captures, line: &str) -> Result<(), String> {
        let (emp, er) = (amount(&m[1]), amount(&m[2]));
        if emp.is_none() && er.is_none() {
            self.errors
                .push(format!("Unparseable claim amounts for line: {line}"));
            return Ok(());
        }
        let (emp, er) = (emp.unwrap_or(0.0), er.unwrap_or(0.0));
        let (day, suffix) = self.fallback(false);
        let txn_id = epf_txn_id(&[
            self.member_id,
            "TRANSFER",
            &day.to_string(),
            &paise(emp)?,
            &paise(er)?,
            &suffix,
        ]);
        self.push(
            TxnType::Transfer,
            day,
            emp + er,
            txn_id,
            "Claim: Against PARA 57(1)",
        );
        Ok(())
    }
}

/// The rows must explain the printed closing balance; what they do not is TDS or a warning
/// (`_check_against_totals`).
///
/// # Errors
/// Python's `OverflowError` message, for an amount too large to round.
/// What the rows add up to: contributions, transfers in and interest, each by column.
fn sums_by_column(transactions: &[ParsedTransaction]) -> [[f64; 3]; 3] {
    let mut sums = [[0.0_f64; 3]; 3];
    for t in transactions {
        let notes = t.notes.as_deref().unwrap_or("");
        let row = match t.txn_type {
            TxnType::Contribution | TxnType::Interest if notes.starts_with("Transfer In") => 1,
            TxnType::Contribution => 0,
            TxnType::Interest => 2,
            _ => continue,
        };
        let value = if t.txn_type == TxnType::Contribution {
            -t.amount_inr
        } else {
            t.amount_inr
        };
        sums[row][column(notes)] += value;
    }
    sums
}

fn check_against_totals(
    result: &mut ImportResult,
    member_id: &str,
    lines: &[String],
) -> Result<(), String> {
    let printed = printed_totals(lines);
    let (Some(opening), Some(closing)) = (printed.opening, printed.closing) else {
        result.warnings.push(
            "The passbook shows no opening and closing balance to check its rows against.".into(),
        );
        return Ok(());
    };
    let sums = sums_by_column(&result.transactions);
    let mut problems = Vec::new();
    for (row, printed_row, what) in [
        (0, printed.contributions, "contributions"),
        (1, printed.transfers, "transfers in"),
    ] {
        let Some(printed_row) = printed_row else {
            continue;
        };
        for i in 0..3 {
            if (sums[row][i] - printed_row[i]).abs() > 1.0 {
                problems.push(format!(
                    "EPF {what}, {}: the rows add up to {}, the passbook says {}.",
                    COLUMNS[i],
                    thousands(sums[row][i]),
                    thousands(printed_row[i])
                ));
            }
        }
    }
    let withdrawn = printed.withdrawals.unwrap_or([0.0; 3]);
    let short: [f64; 3] = std::array::from_fn(|i| {
        opening[i] + py_sum(sums.iter().map(|s| s[i])) - withdrawn[i] - closing[i]
    });
    let interest: Vec<&ParsedTransaction> = result
        .transactions
        .iter()
        .filter(|t| t.notes.as_deref() == Some("Employee Interest"))
        .collect();
    let with_interest = !interest.is_empty();
    if problems.is_empty() && short.iter().any(|x| x.abs() > 1.0) {
        let unlisted_tds = interest.len() == 1
            && short[1].abs() <= 1.0
            && short[2].abs() <= 1.0
            && withdrawn.iter().all(|w| *w == 0.0)
            && 1.0 < short[0]
            && short[0] <= interest[0].amount_inr * TDS_MAX_RATE
            && !result
                .transactions
                .iter()
                .any(|t| t.notes.as_deref() == Some("TDS Deduction"));
        if unlisted_tds {
            // The same ID as a printed TDS row, should a later passbook list it.
            let mut tds = interest[0].clone();
            tds.amount_inr = -short[0];
            tds.notes = Some("TDS Deduction".into());
            tds.txn_id = epf_txn_id(&[
                member_id,
                "TDS_EMP",
                &tds.date.to_string(),
                &paise(short[0])?,
                "",
            ]);
            result.transactions.push(tds);
            result.notes.push(format!(
                "The employee balance is Rs {} less than its rows add up to. Recorded as TDS on \
                 interest: check it against Form 26AS.",
                thousands(short[0])
            ));
        } else {
            problems = (0..3)
                .filter(|&i| short[i].abs() > 1.0)
                .map(|i| {
                    format!(
                        "EPF closing balance, {}: the rows lead to {}, the passbook says {}.",
                        COLUMNS[i],
                        thousands(closing[i] + short[i]),
                        thousands(closing[i])
                    )
                })
                .collect();
        }
    }
    result.warnings.extend(problems);
    if let Some(day) = result.transactions.iter().map(|t| t.date).max() {
        result.epf_closing = Some(EpfClosing {
            account: member_id.to_owned(),
            day,
            epf_inr: closing[0] + closing[1],
            pension_inr: closing[2],
            with_interest,
        });
    }
    Ok(())
}
