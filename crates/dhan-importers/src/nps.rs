//! NPS transaction statements as CSV (`app/importers/nps_csv_importer.py`): a section per
//! scheme, each with its rows and its opening and closing units.

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::{AssetType, PySum, TxnType, py_float_str, sha256_hex};
use dhan_pytext::{self as pytext, py_float, py_regex, strptime};
use jiff::civil::Date;
use regex::Regex;

use crate::importer::{ImportOptions, Importer};
use crate::pycsv::Reader;
use crate::result::{ClosingUnits, Format, ImportResult, ParsedTransaction, Source};
use crate::zerodha::civil;

/// Reads an NPS statement CSV.
#[derive(Clone, Copy, Debug, Default)]
pub struct NpsImporter;

impl NpsImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(NpsImporter)
    }
}

/// One row of a scheme's section, its cells stripped.
#[derive(Clone, Debug, Default)]
pub(crate) struct Row {
    pub date: String,
    pub description: String,
    pub amount: String,
    pub nav: String,
    pub units: String,
}

impl Importer for NpsImporter {
    fn source(&self) -> Source {
        Source::Nps
    }

    fn asset_type(&self) -> AssetType {
        AssetType::Nps
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut result = ImportResult::new(Source::Nps);
        if let Err(e) = parse(file, &mut result) {
            result.errors.push(format!("Failed to parse NPS file: {e}"));
        }
        result
    }
}

fn parse(file: &[u8], result: &mut ImportResult) -> Result<(), String> {
    let text = pytext::decode_utf8_sig(file)?;
    let lines: Vec<&str> = pytext::strip(&text).split('\n').collect();
    let tier = detect_tier(&lines);
    let Some(at) = lines
        .iter()
        .position(|l| pytext::strip(l).starts_with("Transaction Details"))
    else {
        result
            .warnings
            .push("No 'Transaction Details' section found".into());
        return Ok(());
    };
    let mut totals = UnitTotals::default();
    for (scheme, rows) in scheme_blocks(&lines[at + 1..])? {
        read_scheme(&scheme, &rows, tier, result, &mut totals);
    }
    Ok(())
}

fn detect_tier(lines: &[&str]) -> &'static str {
    for line in lines.iter().take(5) {
        if line.contains("Tier II") || line.contains("Tier 2") {
            return "II";
        }
        if line.contains("Tier I") || line.contains("Tier 1") {
            return "I";
        }
    }
    "I"
}

fn is_scheme_name(line: &str) -> bool {
    let upper = pytext::upper(line);
    !line.contains(',')
        && (upper.contains("SCHEME") || upper.contains("FUND"))
        && upper.contains("TIER")
        && !line.starts_with("Date")
}

/// (scheme, rows) for each scheme with rows, in the file's order.
fn scheme_blocks(lines: &[&str]) -> Result<Vec<(String, Vec<Row>)>, String> {
    let mut schemes = Vec::new();
    let mut current: Option<String> = None;
    let mut rows: Vec<Row> = Vec::new();
    let mut header_seen = false;
    for line in lines {
        let stripped = pytext::strip(line);
        if stripped.is_empty() {
            continue;
        }
        if is_scheme_name(stripped) {
            if let Some(name) = current.take()
                && !rows.is_empty()
            {
                schemes.push((name, std::mem::take(&mut rows)));
            }
            current = Some(stripped.to_owned());
            rows.clear();
            header_seen = false;
            continue;
        }
        if stripped.starts_with("Date,Description") {
            header_seen = true;
            continue;
        }
        if header_seen && current.is_some() && stripped.contains(',') {
            let parts = Reader::new(stripped)
                .next()
                .transpose()?
                .unwrap_or_default();
            if parts.len() >= 2 {
                let part = |i: usize| parts.get(i).map_or("", |p| pytext::strip(p)).to_owned();
                rows.push(Row {
                    date: part(0),
                    description: part(1),
                    amount: part(2),
                    nav: part(3),
                    units: part(4),
                });
            }
        }
    }
    if let Some(name) = current
        && !rows.is_empty()
    {
        schemes.push((name, rows));
    }
    Ok(schemes)
}

static BALANCE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)^(opening|closing) balance"));
static CLOSING: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)^closing balance"));

fn is_balance(row: &Row) -> bool {
    BALANCE.is_match(&row.description)
}

/// Each scheme's units moved by the transactions read so far, as `sum()` over them in order
/// would give: Python sums every transaction again for each block, which a file with many
/// blocks makes slow.
#[derive(Debug, Default)]
pub(crate) struct UnitTotals {
    counted: usize,
    by_scheme: HashMap<String, PySum>,
}

impl UnitTotals {
    fn moved(&mut self, scheme: &str, result: &ImportResult) -> f64 {
        for t in &result.transactions[self.counted..] {
            let units = t.units.unwrap_or(0.0);
            let signed = match t.txn_type {
                TxnType::Billing | TxnType::SwitchOut | TxnType::Withdrawal => -units,
                _ => units,
            };
            self.by_scheme
                .entry(t.asset_name.clone())
                .or_default()
                .add(signed);
        }
        self.counted = result.transactions.len();
        self.by_scheme.get(scheme).map_or(0.0, PySum::value)
    }
}

pub(crate) fn read_scheme(
    scheme: &str,
    rows: &[Row],
    tier: &str,
    result: &mut ImportResult,
    totals: &mut UnitTotals,
) {
    // Each transaction copies the name; real ones are well under the limit.
    let scheme = crate::text::clip(scheme);
    for row in rows {
        if let Some(txn) = transaction(row, scheme, tier) {
            result.transactions.push(txn);
        } else if !is_balance(row) && (!row.amount.is_empty() || !row.units.is_empty()) {
            result.warnings.push(format!(
                "{scheme}: row not understood and left out: {} {}",
                row.date, row.description
            ));
        }
    }
    check_total(scheme, rows, result, totals);
}

/// Opening units plus every row must give the closing units printed.
fn check_total(scheme: &str, rows: &[Row], result: &mut ImportResult, totals: &mut UnitTotals) {
    let (mut opening, mut closing_units) = (None, None);
    let (mut seen_opening, mut seen_closing) = (false, false);
    for row in rows.iter().filter(|r| is_balance(r)) {
        let word = pytext::split(&row.description).next().unwrap_or("");
        let value = amount(&row.units);
        match pytext::lower(word).as_str() {
            "opening" => (opening, seen_opening) = (value, true),
            "closing" => (closing_units, seen_closing) = (value, true),
            _ => {}
        }
    }
    let _ = (seen_opening, seen_closing);
    let closing_row = rows.iter().find(|r| CLOSING.is_match(&r.description));
    if let (Some(row), Some(units)) = (closing_row, closing_units)
        && let Some(day) = parse_date(&row.date)
    {
        result.closing_units.push(ClosingUnits {
            name: scheme.to_owned(),
            day,
            units,
        });
    }
    let (Some(opening), Some(closing)) = (opening, closing_units) else {
        return;
    };
    let moved = totals.moved(scheme, result);
    if (opening + moved - closing).abs() > 0.001 {
        result.warnings.push(format!(
            "{scheme}: the rows do not add up to the closing units, so some may be missing."
        ));
    }
}

/// `%d-%b-%Y`, `%d-%b-%y`, `%Y-%m-%d` or `%d/%m/%Y`.
pub(crate) fn parse_date(s: &str) -> Option<Date> {
    let s = pytext::strip(s);
    ["%d-%b-%Y", "%d-%b-%y", "%Y-%m-%d", "%d/%m/%Y"]
        .iter()
        .find_map(|f| strptime(s, f).ok())
        .and_then(|t| civil(t.year, t.month, t.day))
}

/// A figure; in brackets it is negative.
pub(crate) fn amount(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let s = pytext::strip(s).replace(',', "");
    let (negative, body) = match s.strip_prefix('(').and_then(|b| b.strip_suffix(')')) {
        Some(inner) if s.len() >= 2 => (true, inner.to_owned()),
        _ => (false, s.clone()),
    };
    py_float(&body).map(|v| if negative { -v } else { v })
}

const MONTH_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn abbr(day: Date) -> &'static str {
    MONTH_ABBR[usize::try_from(day.month() - 1).unwrap_or(0)]
}

fn notes(tier: &str, txn_type: TxnType, desc: &str, day: Date) -> String {
    static QUARTER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)(Q\d\s+\d{4}-\d{4})"));
    static FOR_MONTH: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?i)for ([A-Za-z]+)(\d{4})"));
    let tier = format!("Tier {tier}");
    let lower = pytext::lower(desc);
    match txn_type {
        TxnType::Billing => match QUARTER.captures(desc) {
            Some(m) => format!("{tier} | {}", &m[1]),
            None => format!("{tier} | Billing"),
        },
        TxnType::SwitchIn | TxnType::SwitchOut => {
            if lower.contains("scheme preference change") {
                format!("{tier} | Scheme Preference Change")
            } else {
                format!("{tier} | Rebalancing")
            }
        }
        TxnType::Withdrawal => format!("{tier} | Withdrawal"),
        TxnType::Contribution => {
            if lower.contains("voluntary") {
                return format!(
                    "{tier} | {} {} | Voluntary Contribution",
                    abbr(day),
                    day.year()
                );
            }
            if lower.contains("arrear") {
                return format!("{tier} | {} {} | Arrear", abbr(day), day.year());
            }
            if let Some(m) = FOR_MONTH.captures(desc)
                && let Ok(t) = strptime(&m[1], "%B")
            {
                return format!(
                    "{tier} | {} {}",
                    MONTH_ABBR[usize::from(t.month - 1)],
                    &m[2]
                );
            }
            format!("{tier} | {} {}", abbr(day), day.year())
        }
        _ => tier,
    }
}

/// The type a description names, and the amount with the sign the tracker stores.
fn kind(desc: &str, amount: f64) -> Option<(TxnType, f64)> {
    let lower = pytext::lower(desc);
    let starts = |w: &str| pytext::lower(pytext::strip(desc)).starts_with(w);
    let preference = lower.contains("scheme preference change");
    Some(if lower.contains("billing") {
        // A charge: the statement's sign stays.
        (TxnType::Billing, amount)
    } else if lower.contains("by switch in")
        || lower.starts_with("credit of units in")
        || (preference && starts("by"))
    {
        (
            TxnType::SwitchIn,
            if amount > 0.0 { -amount } else { amount },
        )
    } else if lower.contains("to switch out")
        || lower.starts_with("scheme change as per")
        || (preference && starts("to"))
    {
        (
            TxnType::SwitchOut,
            if amount < 0.0 { -amount } else { amount },
        )
    } else if lower.contains("withdrawal") {
        (
            TxnType::Withdrawal,
            if amount < 0.0 { -amount } else { amount },
        )
    } else if lower.contains("contribution") || lower.contains("tier-2") {
        (
            TxnType::Contribution,
            if amount > 0.0 { -amount } else { amount },
        )
    } else {
        return None;
    })
}

pub(crate) fn transaction(row: &Row, scheme: &str, tier: &str) -> Option<ParsedTransaction> {
    let lower = pytext::lower(&row.description);
    if lower.contains("opening balance") || lower.contains("closing balance") {
        return None;
    }
    let day = parse_date(&row.date)?;
    let raw = amount(&row.amount);
    let units = amount(&row.units);
    let nav = amount(&row.nav);
    let (txn_type, amount) = kind(&row.description, raw?)?;
    let key = format!(
        "{scheme}|{day}|{}|{}",
        row.description,
        py_float_str(amount)
    );
    let mut t = ParsedTransaction::new(Source::Nps, AssetType::Nps, scheme, scheme, txn_type, day);
    t.units = units.map(f64::abs);
    t.price_per_unit = nav;
    t.amount_inr = amount;
    t.txn_id = format!("nps_{}", sha256_hex(&key));
    t.notes = Some(notes(tier, txn_type, &row.description, day));
    Some(t)
}
