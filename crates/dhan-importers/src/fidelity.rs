//! Fidelity `NetBenefits` "View lots" CSVs (`app/importers/fidelity_lots_importer.py`): the
//! open lots (a snapshot of what is still held) and the closed lots (what was sold).
//!
//! A lot's ID comes from the file alone: a version 5 UUID of the share, the acquisition
//! date and the cost a share in cents, so the open remainder, the sold parts and their
//! sales share one lot across both files and every import. Transaction IDs hash each row's
//! natural key, so importing a file again gives only duplicates. An open row's ID includes
//! its quantity: a remainder that shrinks is a new row, and the stale one is pruned when the
//! import is committed.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use dhan_domain::{AssetType, TxnType, py_round, sha256_hex};
use dhan_pytext::{
    self as pytext, float_or_error, py_regex, py_repr, py_str, round_to_int, strptime,
};
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;
use serde_json::Value;
use uuid::Uuid;

use crate::fx::{month_of, rate_number, required_months, times, truthy, validate_exchange_rates};
use crate::importer::{ImportOptions, Importer};
use crate::pycsv::DictReader;
use crate::result::{Format, ImportResult, MonthHints, ParsedTransaction, Source, Validation};
use crate::zerodha::civil;

/// The namespace of the lots' UUIDs, as in the Python app.
const LOT_NAMESPACE: Uuid = Uuid::from_u128(0x1234_5678_1234_5678_1234_5678_1234_5678);

/// Prefixes of the transaction IDs; the commit prunes stale open rows by theirs.
pub const OPEN_TXN_PREFIX: &str = "fidelity_open_";
pub const CLOSED_TXN_PREFIX: &str = "fidelity_closed_";
pub const SOLD_TXN_PREFIX: &str = "fidelity_sold_";

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

static TAG: LazyLock<Regex> = LazyLock::new(|| py_regex("<[^>]+>"));

/// A header as a key: lower case letters and digits only (`Date sold or transferred` is
/// `datesoldortransferred`).
fn norm_header(name: &str) -> String {
    pytext::lower(&TAG.replace_all(name, ""))
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .collect()
}

/// A row by its normalised headers.
/// One lot, by normalised header: Python's `{norm: raw_row[orig] or ""}`. Only the values
/// the line had are kept; every other header column reads as `""`, so a row costs the
/// length of its line, not the width of the header.
#[derive(Clone, Debug)]
struct Row {
    values: HashMap<String, String>,
    header: Arc<HashSet<String>>,
}

impl Row {
    /// `row.get(key)`: text for a header column, `None` for any other key.
    fn get(&self, key: &str) -> Option<&str> {
        self.values
            .get(key)
            .map(String::as_str)
            .or_else(|| self.header.contains(key).then_some(""))
    }

    /// `row.get(key, "")`.
    fn field(&self, key: &str) -> &str {
        self.get(key).unwrap_or("")
    }
}

/// The rows with an acquisition date, keyed by normalised header. The closed-lots header
/// holds a `<span style="...">` whose commas would split its columns, so tags go first.
///
/// # Errors
/// Python's message for a file that is not UTF-8 text or not CSV; Python stopped there.
fn read_rows(file: &[u8]) -> Result<Vec<Row>, String> {
    let text = pytext::decode_utf8_sig(file)?;
    let text = TAG.replace_all(&text, "");
    let lines: Vec<&str> = pytext::splitlines(&text)
        .filter(|l| {
            let s = pytext::strip(l);
            !s.is_empty() && !s.starts_with("The values") && s != ","
        })
        .collect();
    let joined = lines.join("\n");
    let mut reader = DictReader::new(&joined);
    let names: Vec<String> = reader
        .fieldnames()?
        .map_or_else(Vec::new, <[String]>::to_vec);
    // Where a normalised name appears twice, the later column wins, as in the dict
    // comprehension: each original header name feeds the normalised names it wins.
    let mut winner: HashMap<String, &str> = HashMap::new();
    for orig in &names {
        winner.insert(norm_header(orig), orig);
    }
    let mut feeds: HashMap<&str, Vec<String>> = HashMap::new();
    for (key, orig) in &winner {
        feeds.entry(orig).or_default().push(key.clone());
    }
    let header: Arc<HashSet<String>> = Arc::new(winner.keys().cloned().collect());
    let mut rows = Vec::new();
    for raw in reader {
        let raw = raw?;
        let mut row = Row {
            values: HashMap::new(),
            header: Arc::clone(&header),
        };
        for (orig, value) in &raw.values {
            if let (Some(value), Some(keys)) = (value, feeds.get(orig.as_str())) {
                for key in keys {
                    row.values.insert(key.clone(), value.clone());
                }
            }
        }
        if !pytext::strip(row.field("dateacquired")).is_empty() {
            rows.push(row);
        }
    }
    Ok(rows)
}

/// `Sep-15-2026` or `SEP/15/2026`, either separator, any case.
fn fidelity_date(raw: &str) -> Result<Date, String> {
    let s = pytext::strip(raw);
    let parts: Vec<&str> = s.split(['-', '/']).collect();
    let head: String = parts[0].chars().take(3).collect();
    if parts.len() != 3 || !MONTHS.contains(&pytext::lower(&head).as_str()) {
        return Err(format!("Unparseable Fidelity date: {}", py_repr(raw)));
    }
    let canon = format!(
        "{}-{}-{}",
        pytext::title(&head),
        pytext::py_zfill(parts[1], 2),
        parts[2]
    );
    let t = strptime(&canon, "%b-%d-%Y")?;
    civil(t.year, t.month, t.day).ok_or_else(|| "day is out of range for month".to_owned())
}

/// A dollar figure; empty is zero.
fn usd(raw: &str) -> Result<f64, String> {
    let cleaned = raw.replace(['$', ','], "");
    let cleaned = pytext::strip(&cleaned);
    if cleaned.is_empty() {
        Ok(0.0)
    } else {
        float_or_error(cleaned)
    }
}

/// `repr(row.get(key))`.
fn shown(row: &Row, key: &str) -> String {
    row.get(key).map_or_else(|| "None".to_owned(), py_repr)
}

fn lot_id(ticker: &str, acquired: &str, cents: &str, sale: &str) -> String {
    let mut key = format!("fidelity-lot|{ticker}|{acquired}|{cents}");
    if !sale.is_empty() {
        key.push('|');
        key.push_str(sale);
    }
    Uuid::new_v5(&LOT_NAMESPACE, key.as_bytes()).to_string()
}

fn txn_id(prefix: &str, parts: &[&str]) -> String {
    format!("{prefix}{}", &sha256_hex(&parts.join("|"))[..16])
}

/// RS (restricted stock) is a vesting; ESPP purchases, option exercises and the rest are buys.
fn acquisition(source: &str) -> TxnType {
    if pytext::upper(source) == "RS" {
        TxnType::Vest
    } else {
        TxnType::Buy
    }
}

/// What the user typed: `{"ticker": "AMZN", "exchange_rates": {"YYYY-MM": rate},
/// "sources": {"YYYY-MM-DD": "RS"}}`.
#[derive(Clone, Debug, Default)]
struct Inputs {
    ticker: String,
    /// `None` when not given or not an object.
    rates: Option<Value>,
    sources: IndexMap<String, String>,
    /// The field longer than [`MAX_TYPED`] characters: it is left out, and the check fails.
    too_long: Option<&'static str>,
}

/// The longest ticker or share source taken: each lot copies them, so a long one would
/// make a small file take a great deal of memory. Python sets no limit.
const MAX_TYPED: usize = 32;

impl Inputs {
    fn parse(user_inputs: Option<&str>) -> Inputs {
        let Some(parsed) = user_inputs
            .filter(|s| !s.is_empty())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
        else {
            return Inputs::default();
        };
        let Some(map) = parsed.as_object() else {
            return Inputs::default();
        };
        let ticker = map
            .get("ticker")
            .filter(|v| truthy(v))
            .map_or_else(String::new, |v| {
                pytext::strip(&pytext::upper(&py_str(v))).to_owned()
            });
        let rates = map.get("exchange_rates").filter(|v| v.is_object()).cloned();
        let sources =
            map.get("sources")
                .and_then(Value::as_object)
                .map_or_else(IndexMap::new, |s| {
                    s.iter()
                        .map(|(k, v)| (k.clone(), pytext::upper(&py_str(v))))
                        .collect()
                });
        let long = |t: &str| t.chars().count() > MAX_TYPED;
        let too_long = if long(&ticker) {
            Some("ticker")
        } else if sources.values().any(|v| long(v)) {
            Some("sources")
        } else {
            None
        };
        if too_long.is_some() {
            return Inputs {
                rates,
                too_long,
                ..Inputs::default()
            };
        }
        Inputs {
            ticker,
            rates,
            sources,
            too_long,
        }
    }

    /// The rate for a month; `None` when there is none or no rates were given.
    fn rate(&self, month: &str) -> Option<&Value> {
        self.rates
            .as_ref()
            .filter(|r| truthy(r))
            .and_then(|r| r.get(month))
            .filter(|v| !v.is_null())
    }

    /// The month's rate; an error when rates were given but not this month's.
    fn rate_for(&self, day: Date) -> Result<Option<&Value>, String> {
        let month = month_of(day);
        match self.rate(&month) {
            None if self.rates.as_ref().is_some_and(truthy) => {
                Err(format!("No exchange rate provided for {month}"))
            }
            found => Ok(found),
        }
    }

    fn ticker(&self) -> &str {
        if self.ticker.is_empty() {
            "UNKNOWN"
        } else {
            &self.ticker
        }
    }

    /// The ticker and rates checks both files share; `None` when they pass.
    fn check(&self, result: &ImportResult) -> Option<Validation> {
        if !result.errors.is_empty() {
            return Some(Validation {
                is_valid: false,
                errors: result.errors.clone(),
                required_inputs: None,
            });
        }
        if let Some(field) = self.too_long {
            return Some(Validation::failed(
                format!(r#"user_inputs "{field}" is too long: at most {MAX_TYPED} characters"#),
                None,
            ));
        }
        if result.transactions.is_empty() {
            return Some(Validation::ok());
        }
        if self.ticker.is_empty() {
            return Some(Validation::failed(
                r#"user_inputs must include "ticker", e.g. {"ticker": "AMZN", "exchange_rates": {...}}"#,
                None,
            ));
        }
        if self.rates.is_none() {
            return Some(Validation::failed(
                r#"user_inputs must include "exchange_rates", e.g. {"ticker": "AMZN", "exchange_rates": {"2025-03": 86.5}}"#,
                Some(MonthHints {
                    required_months: required_months(result),
                    provided_months: Vec::new(),
                }),
            ));
        }
        None
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        self.check(result)
            .unwrap_or_else(|| validate_exchange_rates(result, self.rates.as_ref()))
    }
}

/// `-(cost * rate) if rate else 0.0`.
fn rupees(usd: f64, rate: Option<&Value>, sign: f64) -> Result<f64, String> {
    match rate.filter(|r| truthy(r)) {
        Some(r) => Ok(sign * times(usd, r)?),
        None => Ok(0.0),
    }
}

fn parse_rows<F>(file: &[u8], source: Source, mut row_fn: F) -> ImportResult
where
    F: FnMut(&Row, &mut ImportResult) -> Result<(), String>,
{
    let mut result = ImportResult::new(source);
    match read_rows(file) {
        Ok(rows) => {
            for (i, row) in rows.iter().enumerate() {
                if let Err(e) = row_fn(row, &mut result) {
                    result.errors.push(format!("Row {}: {e}", i + 2));
                }
            }
        }
        // Python stopped with this exception.
        Err(e) => result.errors.push(e),
    }
    result
}

/// The open lots: one VEST (RS) or BUY each for the units still held.
#[derive(Clone, Debug, Default)]
pub struct FidelityOpenImporter {
    inputs: Inputs,
}

impl FidelityOpenImporter {
    pub fn make(options: &ImportOptions) -> Box<dyn Importer> {
        Box::new(FidelityOpenImporter {
            inputs: Inputs::parse(options.user_inputs.as_deref()),
        })
    }

    /// The months of the file's acquisitions, for the rates to ask for.
    ///
    /// # Errors
    /// Python's message for a file that is not UTF-8 text or not CSV.
    pub fn required_months(file: &[u8]) -> Result<Vec<String>, String> {
        let months: BTreeSet<String> = read_rows(file)?
            .iter()
            .filter_map(|r| fidelity_date(r.field("dateacquired")).ok())
            .map(month_of)
            .collect();
        Ok(months.into_iter().collect())
    }

    fn row(&self, row: &Row) -> Result<ParsedTransaction, String> {
        let ticker = self.inputs.ticker();
        let acquired = fidelity_date(row.field("dateacquired"))?;
        let field = |k: &str| row.field(k);
        let qty = usd(field("quantity"))?;
        let cost_total = usd(field("costbasis"))?;
        let mut cost_share = usd(field("costbasisshare"))?;
        if qty <= 0.0 {
            return Err(format!("Non-positive quantity: {}", shown(row, "quantity")));
        }
        if cost_share <= 0.0 && qty != 0.0 {
            cost_share = cost_total / qty;
        }
        let source = row
            .get("sharesource")
            .filter(|s| !s.is_empty())
            .unwrap_or("RS");
        let source = pytext::upper(pytext::strip(source));
        let source = if source.is_empty() {
            "RS".to_owned()
        } else {
            source
        };
        let fx = self.inputs.rate_for(acquired)?;
        let amount = rupees(cost_total, fx, -1.0)?;
        let cents = round_to_int(cost_share * 100.0)?;
        let qty_int = round_to_int(qty * 10000.0)?;
        let iso = acquired.to_string();
        let mut t = ParsedTransaction::new(
            Source::FidelityOpen,
            AssetType::StockUs,
            ticker,
            ticker,
            acquisition(&source),
            acquired,
        );
        t.units = Some(qty);
        t.price_per_unit = Some(py_round(cost_share, 4));
        t.forex_rate = fx.and_then(rate_number);
        t.amount_inr = amount;
        t.txn_id = txn_id(
            OPEN_TXN_PREFIX,
            &["fidelity_open", ticker, &iso, &cents, &qty_int],
        );
        t.lot_id = Some(lot_id(ticker, &iso, &cents, ""));
        t.notes = Some(format!("Fidelity open lot — {source} vested {iso}"));
        Ok(t)
    }
}

impl Importer for FidelityOpenImporter {
    fn source(&self) -> Source {
        Source::FidelityOpen
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockUs
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        parse_rows(file, Source::FidelityOpen, |row, result| {
            result.transactions.push(self.row(row)?);
            Ok(())
        })
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        self.inputs.validate(result)
    }
}

/// The closed lots: per row, the acquisition (VEST or BUY) and the SELL, sharing a lot.
/// Closed rows say nothing of the source, so it comes from `sources`, RS by default.
#[derive(Clone, Debug, Default)]
pub struct FidelityClosedImporter {
    inputs: Inputs,
}

const DEFAULTED: &str = " [source defaulted to RS]";

impl FidelityClosedImporter {
    pub fn make(options: &ImportOptions) -> Box<dyn Importer> {
        Box::new(FidelityClosedImporter {
            inputs: Inputs::parse(options.user_inputs.as_deref()),
        })
    }

    /// The acquisition dates in the file, for the sources to ask for.
    ///
    /// # Errors
    /// Python's message for a file that is not UTF-8 text or not CSV.
    pub fn acquisition_dates(file: &[u8]) -> Result<BTreeSet<String>, String> {
        Ok(read_rows(file)?
            .iter()
            .filter_map(|r| fidelity_date(r.field("dateacquired")).ok())
            .map(|d| d.to_string())
            .collect())
    }

    /// The months of the file's acquisitions and sales, for the rates to ask for.
    ///
    /// # Errors
    /// Python's message for a file that is not UTF-8 text or not CSV.
    pub fn required_months(file: &[u8]) -> Result<Vec<String>, String> {
        let mut months = BTreeSet::new();
        for row in read_rows(file)? {
            for key in ["dateacquired", "datesoldortransferred"] {
                if let Some(day) = row.get(key).and_then(|d| fidelity_date(d).ok()) {
                    months.insert(month_of(day));
                }
            }
        }
        Ok(months.into_iter().collect())
    }

    fn row(&self, row: &Row) -> Result<[ParsedTransaction; 2], String> {
        let ticker = self.inputs.ticker();
        let acquired = fidelity_date(row.field("dateacquired"))?;
        let sold_raw = row
            .get("datesoldortransferred")
            .ok_or_else(|| "'datesoldortransferred'".to_owned())?;
        let sold = fidelity_date(sold_raw)?;
        let field = |k: &str| row.field(k);
        let qty = usd(field("quantity"))?;
        let proceeds = usd(field("proceeds"))?;
        let cost_total = usd(field("costbasis"))?;
        if qty <= 0.0 {
            return Err(format!("Non-positive quantity: {}", shown(row, "quantity")));
        }
        let cost_share = cost_total / qty;
        let (acq_iso, sold_iso) = (acquired.to_string(), sold.to_string());
        let defaulted = !self.inputs.sources.contains_key(&acq_iso);
        let source = self
            .inputs
            .sources
            .get(&acq_iso)
            .map_or("RS", String::as_str);
        let acq_fx = self.inputs.rate_for(acquired)?;
        let sold_fx = self.inputs.rate_for(sold)?;
        let cents = round_to_int(cost_share * 100.0)?;
        let qty_int = round_to_int(qty * 10000.0)?;
        // Each sold part is a lot of its own, so its cost, and the rate it was converted
        // at, stay its own.
        let lot = lot_id(
            ticker,
            &acq_iso,
            &cents,
            &format!("sold {sold_iso} {qty_int}"),
        );
        let mut vest = ParsedTransaction::new(
            Source::FidelityClosed,
            AssetType::StockUs,
            ticker,
            ticker,
            acquisition(source),
            acquired,
        );
        vest.units = Some(qty);
        vest.price_per_unit = Some(py_round(cost_share, 4));
        vest.forex_rate = acq_fx.and_then(rate_number);
        vest.amount_inr = rupees(cost_total, acq_fx, -1.0)?;
        vest.txn_id = txn_id(
            CLOSED_TXN_PREFIX,
            &[
                "fidelity_closed",
                ticker,
                &acq_iso,
                &cents,
                &qty_int,
                &sold_iso,
            ],
        );
        vest.lot_id = Some(lot.clone());
        vest.notes = Some(format!(
            "Fidelity closed lot — {source} vested {acq_iso}, sold {sold_iso}{}",
            if defaulted { DEFAULTED } else { "" }
        ));
        let mut sell = ParsedTransaction::new(
            Source::FidelityClosed,
            AssetType::StockUs,
            ticker,
            ticker,
            TxnType::Sell,
            sold,
        );
        sell.units = Some(qty);
        sell.price_per_unit = Some(if qty == 0.0 {
            0.0
        } else {
            py_round(proceeds / qty, 4)
        });
        sell.forex_rate = sold_fx.and_then(rate_number);
        sell.amount_inr = rupees(proceeds, sold_fx, 1.0)?;
        sell.txn_id = txn_id(
            SOLD_TXN_PREFIX,
            &["fidelity_sold", ticker, &acq_iso, &sold_iso, &qty_int],
        );
        sell.lot_id = Some(lot);
        sell.notes = Some(format!(
            "Fidelity closed lot — sold {sold_iso}, acquired {acq_iso}"
        ));
        Ok([vest, sell])
    }
}

impl Importer for FidelityClosedImporter {
    fn source(&self) -> Source {
        Source::FidelityClosed
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockUs
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut defaulted = BTreeSet::new();
        let mut result = parse_rows(file, Source::FidelityClosed, |row, result| {
            let [vest, sell] = self.row(row)?;
            if vest
                .notes
                .as_deref()
                .is_some_and(|n| n.ends_with(DEFAULTED))
            {
                defaulted.insert(vest.date.to_string());
            }
            result.transactions.extend([vest, sell]);
            Ok(())
        });
        for day in defaulted {
            result.warnings.push(format!(
                "Lot acquired {day}: no source in user_inputs — defaulted to RS (VEST). Pass \"sources\" to override."
            ));
        }
        result
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        self.inputs.validate(result)
    }
}
