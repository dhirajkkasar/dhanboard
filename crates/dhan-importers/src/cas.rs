//! CAMS and `KFintech` consolidated account statements (`app/importers/cas_importer.py`).

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType};
use dhan_pdf::{Pdf, PdfError};
use dhan_pytext::{self as pytext, py_float, py_regex, strptime};
use jiff::civil::Date;
use regex::Regex;

use crate::importer::{ImportOptions, Importer};
use crate::mf::{
    CAS_ID_PREFIX, Scheme, UNIT_TOLERANCE, build, figures, transaction_type, txn_id, without_code,
};
use crate::result::{Format, ImportResult, ParsedFundSnapshot, ParsedTransaction, Source};
use crate::zerodha::civil;

/// The owner's wording for a locked statement. Python meant to show it, but its test of the
/// error text never matched, so it showed pdfminer's empty error instead (fixed on request).
pub const CAS_LOCKED: &str =
    "CAS PDF is password-protected \u{2013} remove password (PAN+DOB) before import";

/// Reads a CAMS or `KFintech` CAS PDF.
#[derive(Clone, Copy, Debug, Default)]
pub struct CasImporter;

impl CasImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(CasImporter)
    }
}

impl Importer for CasImporter {
    fn source(&self) -> Source {
        Source::Cas
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Mf
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let text = match Pdf::open(file, None) {
            Ok(pdf) => {
                let pages: Vec<String> =
                    pdf.texts().into_iter().filter(|t| !t.is_empty()).collect();
                pages.join("\n")
            }
            Err(PdfError::NotPdf) => return failed("No /Root object! - Is this really a PDF?"),
            Err(PdfError::WrongPassword | PdfError::UnsupportedEncryption) => {
                let mut result = ImportResult::new(Source::Cas);
                result.errors.push(CAS_LOCKED.to_owned());
                return result;
            }
        };
        parse_cas_text(&text).unwrap_or_else(|e| failed(&e))
    }
}

/// Python's result when reading stopped: nothing but the error.
fn failed(error: &str) -> ImportResult {
    let mut result = ImportResult::new(Source::Cas);
    result
        .errors
        .push(format!("Failed to parse CAS PDF: {error}"));
    result
}

/// Reads statement text, as pdfplumber extracts it from the PDF (`parse_text`).
///
/// # Errors
/// The message of the exception Python raised, for a figure it could not read or an amount
/// too large to round.
pub fn parse_cas_text(text: &str) -> Result<ImportResult, String> {
    static FOLIO: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"Folio No:\s*(.+?)\s*(?:PAN:\s*([A-Z]{5}\d{4}[A-Z])?.*)?$"));
    static SPACES: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s+"));
    let mut result = ImportResult::new(Source::Cas);
    let mut scheme: Option<Scheme> = None;
    let mut seen = HashMap::new();
    for line in text.split('\n').map(pytext::strip) {
        if line.is_empty() {
            continue;
        }
        if let Some(m) = FOLIO.captures(line) {
            let folio = SPACES.replace_all(&m[1], "").into_owned();
            scheme = Some(Scheme::new(&folio, m.get(2).map(|p| p.as_str().to_owned())));
            continue;
        }
        let Some(s) = scheme.as_mut() else {
            continue;
        };
        if line.contains("Opening Unit Balance:") {
            read_header(s);
            s.balance = Some(figures(line).first().map_or(0.0, |f| f.1));
        } else if s.balance.is_none() {
            s.header.push(line.to_owned());
        } else if line.contains("Closing Unit Balance:") {
            close(s, line, &mut result);
            scheme = None;
        } else if s.isin.is_some() && !line.contains("***") {
            // `***` marks notices, stamp duty and STT.
            for mut txn in parse_row(line, s)? {
                txn.txn_id = txn_id(CAS_ID_PREFIX, &s.folio, &txn, &mut seen)?;
                result.transactions.push(txn);
            }
        }
    }
    Ok(result)
}

/// Scheme name and ISIN from the lines between the folio and the nominees. A column break
/// can put "Registrar : CAMS" in the middle of a wrapped line, so the block is joined and the
/// registrar taken out first.
fn read_header(scheme: &mut Scheme) {
    static REGISTRAR: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"\s*Registrar\s*:\s*(CAMS\b)?|\bKFINTECH\b"));
    static ISIN: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"ISIN:\s*(I\s*N\s*F\s*(?:[A-Z0-9]\s*){9})"));
    static BEFORE_ISIN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s*-?\s*ISIN:"));
    static DEMAT: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"\s*\(\s*(?:Non\s*-?\s*)?Demat\s*\)"));
    static SPACE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s"));
    static SPACES: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\s+"));
    let mut lines: Vec<&str> = scheme
        .header
        .iter()
        .map(String::as_str)
        .take_while(|l| !l.starts_with("Nominee"))
        .collect();
    if lines.len() > 1 && !lines[0].contains("ISIN:") {
        lines.remove(0); // the holder's name
    }
    let block = pytext::py_sub_words(&REGISTRAR, &lines.join(" "), " ");
    scheme.isin = ISIN
        .captures(&block)
        .map(|m| SPACE.replace_all(&m[1], "").into_owned());
    let name = BEFORE_ISIN.split(&block).next().unwrap_or("");
    let name = without_code(pytext::strip(name));
    let name = DEMAT.replace_all(name, "");
    let name = SPACES.replace_all(&name, " ");
    let name = pytext::strip(pytext::strip(&name).trim_end_matches('-'));
    let name = if name.is_empty() {
        scheme.isin.clone().unwrap_or_default()
    } else {
        name.to_owned()
    };
    scheme.set_name(&name);
}

/// The closing balance: the fund's snapshot, and a warning when its rows do not add up.
fn close(scheme: &mut Scheme, line: &str, result: &mut ImportResult) {
    if let Some(mut snap) = closing_balance(line, scheme) {
        snap.holder_pan.clone_from(&scheme.pan);
        if (scheme.balance.unwrap_or(0.0) - snap.closing_units).abs() > UNIT_TOLERANCE {
            scheme.unread += 1;
        }
        result.snapshots.push(snap);
    }
    if scheme.unread > 0 {
        result.warnings.push(format!(
            "{} (folio {}): {} row(s) could not be read, so its transactions do not add up to \
             the closing balance. Its returns may be wrong.",
            scheme.name, scheme.folio, scheme.unread
        ));
    }
}

fn closing_balance(line: &str, scheme: &Scheme) -> Option<ParsedFundSnapshot> {
    static CLOSING: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(
            r"Closing Unit Balance:\s*([\d,]+\.?\d*)\s+NAV on (\d{2}-[A-Za-z]+-\d{4}):\s*INR\s*([\d,]+\.?\d*)\s+Total Cost Value:\s*([\d,]+\.?\d*)\s+Market Value on \d{2}-[A-Za-z]+-\d{4}:\s*INR\s*([\d,]+\.?\d*)",
        )
    });
    let isin = scheme.isin.as_deref().filter(|i| !i.is_empty())?;
    let m = CLOSING.captures(line)?;
    let figure = |i: usize| py_float(&m[i].replace(',', ""));
    let closing_units = figure(1)?;
    let date = cas_date(&m[2])?;
    let nav_price_inr = figure(3)?;
    let total_cost_inr = figure(4)?;
    let market_value_inr = figure(5)?;
    Some(ParsedFundSnapshot {
        isin: isin.to_owned(),
        asset_name: if scheme.name.is_empty() {
            isin.to_owned()
        } else {
            scheme.name.clone()
        },
        date,
        closing_units,
        nav_price_inr,
        market_value_inr,
        total_cost_inr,
        holder_pan: None,
    })
}

/// `12-Jun-2018` or `12-June-2018`, the month in any case.
pub(crate) fn cas_date(text: &str) -> Option<Date> {
    let s = pytext::strip(text);
    let read = |s: &str| {
        ["%d-%b-%Y", "%d-%B-%Y"].iter().find_map(|f| {
            strptime(s, f)
                .ok()
                .and_then(|t| civil(t.year, t.month, t.day))
        })
    };
    if let Some(day) = read(s) {
        return Some(day);
    }
    let parts: Vec<&str> = s.split('-').collect();
    let [day, month, year] = parts.as_slice() else {
        return None;
    };
    let mut chars = month.chars();
    let first: String = chars
        .next()
        .map_or_else(String::new, |c| pytext::upper(&c.to_string()));
    let normal = format!("{first}{}", pytext::lower(chars.as_str()));
    read(&format!("{day}-{normal}-{year}"))
}

/// "date description [amount units price] balance", checked against the running balance.
fn parse_row(line: &str, scheme: &mut Scheme) -> Result<Vec<ParsedTransaction>, String> {
    static DATED: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^(\d{2}-[A-Za-z]+-\d{4})\s+(.+)"));
    let Some(m) = DATED.captures(line) else {
        return Ok(Vec::new());
    };
    let Some(day) = cas_date(&m[1]) else {
        return Ok(Vec::new());
    };
    let rest = m.get(2).map_or("", |g| g.as_str());
    let tokens = figures(rest);
    let values: Vec<f64> = tokens.iter().map(|t| t.1).collect();
    let mut price = None;
    let (description, amount, units, balance) = match values.len() {
        n if n >= 4 => {
            let [amount, units, p, balance] = values[n - 4..] else {
                unreachable!("four values")
            };
            price = Some(p);
            (
                pytext::strip(&rest[..tokens[n - 4].0]),
                amount,
                units,
                balance,
            )
        }
        2 => {
            let description = pytext::strip(&rest[..tokens[0].0]);
            let (amount, units) = if pytext::upper(description).contains("CREATION OF UNITS") {
                (0.0, values[0])
            } else {
                // Cash paid out, no units redeemed.
                (values[0], 0.0)
            };
            (description, amount, units, values[1])
        }
        n => {
            if n > 0 {
                scheme.unread += 1;
            }
            return Ok(Vec::new());
        }
    };
    let kind = transaction_type(description, units, amount);
    if kind != TxnType::Split
        && (scheme.balance.unwrap_or(0.0) + units - balance).abs() > UNIT_TOLERANCE
    {
        scheme.unread += 1;
    }
    scheme.balance = Some(balance);
    build(
        scheme,
        Source::Cas,
        day,
        kind,
        description,
        amount,
        units,
        price,
    )
}
