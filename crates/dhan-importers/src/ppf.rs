//! SBI PPF account statements as CSV (`app/importers/ppf_csv_importer.py`).

use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType, py_float_str, sha256_hex};
use dhan_pytext::{self as pytext, py_float, py_regex, round_to_int, strptime};
use jiff::civil::Date;
use regex::Regex;

use crate::importer::{ImportOptions, Importer};
use crate::pycsv::Reader;
use crate::result::{Format, ImportResult, ParsedTransaction, Source};
use crate::zerodha::civil;

/// The bank named by an IFSC's first four letters.
const IFSC_BANKS: [(&str, &str); 10] = [
    ("SBIN", "SBI"),
    ("HDFC", "HDFC Bank"),
    ("ICIC", "ICICI Bank"),
    ("PUNB", "Punjab National Bank"),
    ("BKID", "Bank of India"),
    ("UTIB", "Axis Bank"),
    ("BARB", "Bank of Baroda"),
    ("CNRB", "Canara Bank"),
    ("UBIN", "Union Bank of India"),
    ("IOBA", "Indian Overseas Bank"),
];

/// Reads a PPF statement: contributions, interest and withdrawals, and the closing balance.
#[derive(Clone, Copy, Debug, Default)]
pub struct PpfImporter;

impl PpfImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(PpfImporter)
    }
}

/// Removes `n` characters from the end.
fn drop_last(s: &str, n: usize) -> &str {
    let keep = s.chars().count().saturating_sub(n);
    s.char_indices().nth(keep).map_or(s, |(at, _)| &s[..at])
}

/// Removes `n` characters from the start.
fn drop_first(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or("", |(at, _)| &s[at..])
}

/// An amount as Indian statements print it: `1,50,000.00`, `1,00,000.00CR`, a debit marked
/// `Dr` or `DB` before or after, in brackets, or with a minus. `None` when there is none.
fn inr_amount(s: &str) -> Option<f64> {
    let raw = pytext::strip(s);
    if raw.is_empty() || raw == "-" {
        return None;
    }
    let mut raw = raw.to_owned();
    let mut negative = false;
    if raw.starts_with('(') && raw.ends_with(')') {
        negative = true;
        raw = pytext::strip(drop_last(drop_first(&raw, 1), 1)).to_owned();
    }
    let upper = pytext::upper(&raw);
    if upper.ends_with("DR") || upper.ends_with("DB") {
        negative = true;
        raw = pytext::strip(drop_last(&raw, 2)).to_owned();
    } else if upper.starts_with("DR") || upper.starts_with("DB") {
        negative = true;
        raw = pytext::strip(drop_first(&raw, 2)).to_owned();
    }
    if let Some(rest) = raw.strip_prefix('-') {
        negative = true;
        raw = pytext::strip(rest).to_owned();
    }
    let mut cleaned = raw.replace(',', "");
    for mark in ["CR", "Cr", "cr", "$", "₹"] {
        cleaned = cleaned.replace(mark, "");
    }
    let mut cleaned = pytext::strip(&cleaned).to_owned();
    let upper = pytext::upper(&cleaned);
    if upper.ends_with("DR") || upper.ends_with("DB") {
        negative = true;
        cleaned = pytext::strip(drop_last(&cleaned, 2)).to_owned();
    }
    if cleaned.is_empty() || cleaned == "-" {
        return None;
    }
    py_float(&cleaned).map(|v| if negative { -v } else { v })
}

/// `DD/MM/YYYY` or `DD-MM-YYYY`.
fn date_dmy(s: &str) -> Option<Date> {
    let s = pytext::strip(s);
    ["%d/%m/%Y", "%d-%m-%Y"]
        .iter()
        .find_map(|f| strptime(s, f).ok())
        .and_then(|t| civil(t.year, t.month, t.day))
}

/// The text after a cell's last colon.
fn after_colon(cell: &str) -> Option<&str> {
    cell.rsplit_once(':').map(|(_, rest)| pytext::strip(rest))
}

/// What the lines above the transactions say.
#[derive(Default)]
struct Header {
    row: Option<usize>,
    account: Option<String>,
    ifsc: Option<String>,
    balance: Option<f64>,
    balance_date: Option<Date>,
}

fn read_header(rows: &[Vec<String>]) -> Header {
    static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(\d{8,})"));
    static IFSC: LazyLock<Regex> = LazyLock::new(|| py_regex(r"([A-Z]{4}\d{7})"));
    static BALANCE: LazyLock<Regex> = LazyLock::new(|| py_regex(r":\s*([\d,]+\.?\d*)\s*CR"));
    let mut h = Header::default();
    for (at, row) in rows.iter().enumerate() {
        // The transactions' header: its first cell is "Date".
        if row.first().is_some_and(|c| pytext::strip(c) == "Date") && row.len() >= 7 {
            h.row = Some(at);
            break;
        }
        for cell in row {
            let cell = pytext::strip(cell);
            if cell.is_empty() {
                continue;
            }
            if h.account.is_none() && cell.contains("Account No") {
                h.account = after_colon(cell)
                    .filter(|v| !v.is_empty())
                    .and_then(|v| ACCOUNT.captures(v).map(|m| m[1].to_owned()));
            }
            if h.ifsc.is_none() && cell.contains("IFSC Code") {
                h.ifsc = after_colon(cell)
                    .filter(|v| !v.is_empty())
                    .and_then(|v| IFSC.captures(v).map(|m| m[1].to_owned()));
            }
            if h.balance.is_none() && cell.contains("Clear Balance") {
                h.balance = BALANCE.captures(cell).and_then(|m| inr_amount(&m[1]));
            }
            if h.balance_date.is_none() && cell.contains("Date of Statement") {
                h.balance_date = after_colon(cell)
                    .filter(|v| !v.is_empty())
                    .and_then(date_dmy);
            }
        }
    }
    h
}

impl Importer for PpfImporter {
    fn source(&self) -> Source {
        Source::Ppf
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Ppf
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut result = ImportResult::new(Source::PpfCsv);
        let text = pytext::decode_utf8_sig_lossy(file);
        let rows: Result<Vec<Vec<String>>, String> = Reader::new(&text).collect();
        let rows = match rows {
            Ok(rows) => rows,
            Err(e) => {
                result.errors.push(format!("CSV read error: {e}"));
                return result;
            }
        };
        let header = read_header(&rows);
        let Some(account) = header.account else {
            result
                .errors
                .push("Could not extract account number from CSV".into());
            return result;
        };
        let Some(start) = header.row else {
            result
                .errors
                .push("Could not find transaction table in CSV".into());
            return result;
        };
        let code: String = header
            .ifsc
            .as_deref()
            .map_or_else(String::new, |i| i.chars().take(4).collect());
        let bank = IFSC_BANKS.iter().find(|(c, _)| *c == code).map_or_else(
            || {
                if code.is_empty() {
                    "Unknown Bank".to_owned()
                } else {
                    code.clone()
                }
            },
            |(_, name)| (*name).to_owned(),
        );
        let asset_name = format!("PPF - {bank}");
        match transactions(&rows[start + 1..], &account, &asset_name) {
            Ok(txns) => result.transactions = txns,
            // Python stopped with an exception here.
            Err(e) => {
                result.errors.push(e);
                return result;
            }
        }
        if result.transactions.is_empty() {
            result
                .errors
                .push("No transactions found in PPF CSV".into());
        }
        result.closing_valuation_inr = header.balance;
        result.closing_valuation_date = header.balance_date;
        result.closing_valuation_source = Some("ppf_csv".into());
        result.closing_valuation_notes = Some(format!(
            "Closing balance from CSV import (account {account})"
        ));
        result
    }
}

fn transactions(
    rows: &[Vec<String>],
    account: &str,
    asset_name: &str,
) -> Result<Vec<ParsedTransaction>, String> {
    let cell = |row: &[String], i: usize| row.get(i).map_or("", |c| pytext::strip(c)).to_owned();
    let mut out = Vec::new();
    for row in rows {
        // A blank row is skipped, not the end: rows may follow a gap.
        if row.iter().all(|c| pytext::strip(c).is_empty()) {
            continue;
        }
        let Some(day) = row
            .first()
            .filter(|c| !c.is_empty())
            .and_then(|c| date_dmy(c))
        else {
            continue;
        };
        let details = cell(row, 1);
        let debit = inr_amount(&cell(row, 5)).map(f64::abs);
        let credit = inr_amount(&cell(row, 6)).map(f64::abs);
        // The balance tells apart rows of the same day and amount.
        let balance = inr_amount(&cell(row, 7));
        let interest = pytext::upper(&details).contains("INTEREST");
        let (txn_type, amount) = match (credit, debit) {
            (Some(c), _) if c > 0.0 => {
                if interest {
                    (TxnType::Interest, c)
                } else {
                    (TxnType::Contribution, -c)
                }
            }
            (_, Some(d)) if d > 0.0 => (TxnType::Withdrawal, d),
            _ => continue,
        };
        let paise = round_to_int(amount.abs() * 100.0)?;
        let balance = balance.map_or_else(|| "None".to_owned(), py_float_str);
        let key = format!("{account}|{txn_type}|{day}|{paise}|{balance}|{details}");
        let mut t = ParsedTransaction::new(
            Source::PpfCsv,
            AssetType::Ppf,
            asset_name,
            account,
            txn_type,
            day,
        );
        t.amount_inr = amount;
        t.txn_id = format!("ppf_csv_{}", sha256_hex(&key));
        out.push(t);
    }
    Ok(out)
}
