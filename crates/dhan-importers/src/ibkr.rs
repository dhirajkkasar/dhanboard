//! Interactive Brokers Activity Flex Query trades as CSV (`app/importers/ibkr_csv_importer.py`).
//!
//! Shares and ETFs are US stock, named by ticker. The Buy/Sell column gives the direction,
//! else the sign of the quantity. A buy costs the proceeds, commission and taxes; a sale
//! brings the proceeds less them; both at the month's USD rate. Rows in another currency
//! are refused, and rows that are not exchange trades of shares are skipped with a warning.

use std::collections::{BTreeSet, HashSet};

use dhan_domain::{AssetType, TxnType, py_max, sha256_hex};
use dhan_pytext::{self as pytext, py_float, round_to_int, strptime};
use jiff::civil::Date;
use serde_json::Value;

use crate::fx::{
    month_of, parse_exchange_rates_json, rate_for, rate_number, required_months, times, truthy,
    validate_exchange_rates,
};
use crate::importer::{ImportOptions, Importer};
use crate::pycsv::{DictReader, DictRow};
use crate::result::{Format, ImportResult, MonthHints, ParsedTransaction, Source, Validation};
use crate::zerodha::civil;

/// Columns a Flex Trades query must have.
const NEEDED: [&str; 7] = [
    "TransactionType",
    "AssetClass",
    "CurrencyPrimary",
    "Symbol",
    "DateTime",
    "Quantity",
    "TradePrice",
];

/// Columns whose absence makes the import less reliable, and how.
const WANTED: [(&str, &str); 4] = [
    ("TradeID", "trades are told apart less reliably"),
    (
        "Buy/Sell",
        "the direction comes from the sign of the quantity",
    ),
    ("IBCommission", "commissions are left out of the cost"),
    ("ISIN", "the holding is matched by symbol only"),
];

/// Reads a Flex trades CSV. Exchange rates come as JSON, `{"2026-05": 86.0}`.
#[derive(Clone, Debug, Default)]
pub struct IbkrImporter {
    /// Whether the user typed anything for the rates.
    given: bool,
    rates: Option<Value>,
}

impl IbkrImporter {
    pub fn make(options: &ImportOptions) -> Box<dyn Importer> {
        Box::new(IbkrImporter::new(options))
    }

    pub(crate) fn new(options: &ImportOptions) -> IbkrImporter {
        let typed = options.user_inputs.as_deref();
        IbkrImporter {
            given: typed.is_some(),
            rates: typed.and_then(parse_exchange_rates_json),
        }
    }

    /// The months of the file's trades, for the rates to ask for.
    ///
    /// # Errors
    /// Python's message for a file that is not UTF-8 text or not CSV.
    pub fn required_months(file: &[u8]) -> Result<Vec<String>, String> {
        let text = pytext::decode_utf8_sig(file)?;
        let mut months = BTreeSet::new();
        for row in DictReader::new(&text) {
            if let Ok(day) = ibkr_date(pytext::strip(row?.text("DateTime"))) {
                months.insert(month_of(day));
            }
        }
        Ok(months.into_iter().collect())
    }

    /// The rates the user typed, as read from JSON.
    pub(crate) fn rates(&self) -> Option<&Value> {
        self.rates.as_ref()
    }

    /// The check after parsing, shared with Paasa.
    pub(crate) fn check(&self, result: &ImportResult) -> Validation {
        if !result.errors.is_empty() {
            return Validation {
                is_valid: false,
                errors: result.errors.clone(),
                required_inputs: None,
            };
        }
        if result.transactions.is_empty() {
            return Validation::ok();
        }
        if self.rates.is_none() {
            if self.given {
                return Validation::failed(
                    r#"exchange_rates must be valid JSON, e.g. {"2026-05": 86.0}"#,
                    None,
                );
            }
            let months = required_months(result);
            let hint = if months.is_empty() {
                "none".to_owned()
            } else {
                months.join(", ")
            };
            return Validation::failed(
                format!(
                    r#"exchange_rates is required for months: {hint}. Provide a JSON string like {{"2026-05": 86.0}}"#
                ),
                Some(MonthHints {
                    required_months: months,
                    provided_months: Vec::new(),
                }),
            );
        }
        validate_exchange_rates(result, self.rates.as_ref())
    }

    /// The month's rate: `None` when no rates were given; an error when rates were given but
    /// not this month's, or are not an object.
    pub(crate) fn rate(&self, day: Date) -> Result<Option<&Value>, String> {
        let month = month_of(day);
        let rate = rate_for(self.rates.as_ref(), &month)?;
        if rate.is_none() && self.rates.as_ref().is_some_and(truthy) {
            return Err(format!("No exchange rate provided for {month}"));
        }
        Ok(rate)
    }

    fn row(&self, row: &DictRow) -> Result<Option<ParsedTransaction>, String> {
        let kind = pytext::strip(row.text("TransactionType"));
        let class = pytext::upper(pytext::strip(row.text("AssetClass")));
        if kind != "ExchTrade" || class != "STK" {
            return Ok(None);
        }
        let currency = pytext::upper(pytext::strip(row.text("CurrencyPrimary")));
        if currency != "USD" {
            return Err(format!(
                "unsupported currency '{}' (v1 supports USD only)",
                row.get("CurrencyPrimary").unwrap_or("None")
            ));
        }
        let symbol = pytext::upper(pytext::strip(row.text("Symbol")));
        if symbol.is_empty() {
            return Err("missing Symbol".into());
        }
        let isin = pytext::strip(row.text("ISIN"));
        let trade_id = pytext::strip(row.text("TradeID"));
        let day = ibkr_date(pytext::strip(row.text("DateTime")))?;
        let quantity = number(row.get("Quantity"), "Quantity")?;
        let price = number(row.get("TradePrice"), "TradePrice")?;
        let optional = |key: &str| {
            let v = row.get(key).filter(|v| !v.is_empty()).unwrap_or("0");
            number(Some(v), key)
        };
        let proceeds = optional("Proceeds")?;
        let taxes = optional("Taxes")?;
        let commission = optional("IBCommission")?;
        let txn_type = match pytext::upper(pytext::strip(row.text("Buy/Sell"))).as_str() {
            "BUY" => TxnType::Buy,
            "SELL" => TxnType::Sell,
            _ if quantity > 0.0 => TxnType::Buy,
            _ if quantity < 0.0 => TxnType::Sell,
            _ => return Err("zero Quantity with no Buy/Sell marker".into()),
        };
        let units = quantity.abs();
        let gross = proceeds.abs();
        let fees = commission.abs() + taxes.abs();
        let rate = self.rate(day)?;
        let amount = match rate.filter(|r| truthy(r)) {
            Some(r) if txn_type == TxnType::Buy => -times(gross + fees, r)?,
            Some(r) => times(py_max(gross - fees, 0.0), r)?,
            None => 0.0,
        };
        let txn_id = if trade_id.is_empty() {
            let raw = format!(
                "ibkr|{symbol}|{day}|{}|{}|{txn_type}",
                round_to_int(units * 10000.0)?,
                round_to_int(price * 100.0)?
            );
            format!("ibkr_{}", &sha256_hex(&raw)[..16])
        } else {
            format!("ibkr_{trade_id}")
        };
        let mut t = ParsedTransaction::new(
            Source::Ibkr,
            AssetType::StockUs,
            &symbol,
            &symbol,
            txn_type,
            day,
        );
        t.units = Some(units);
        t.price_per_unit = Some(price.abs());
        t.forex_rate = rate.and_then(rate_number);
        t.amount_inr = amount;
        t.txn_id = txn_id;
        t.isin = (!isin.is_empty()).then(|| isin.to_owned());
        t.notes = Some(pytext::strip(&format!("IBKR {kind} {isin}")).to_owned());
        Ok(Some(t))
    }
}

/// `20260522;115526` (the date before the `;`) or `2026-05-22`.
fn ibkr_date(s: &str) -> Result<Date, String> {
    let head = pytext::strip(s.split(';').next().unwrap_or(""));
    ["%Y%m%d", "%Y-%m-%d"]
        .iter()
        .find_map(|f| strptime(head, f).ok())
        .and_then(|t| civil(t.year, t.month, t.day))
        .ok_or_else(|| format!("unparseable DateTime '{s}'"))
}

/// A figure with commas and `$` dropped. Proceeds, taxes and commission may be blank.
fn number(raw: Option<&str>, field: &str) -> Result<f64, String> {
    let text = raw.unwrap_or("");
    let cleaned = pytext::strip(text).replace([',', '$'], "");
    if cleaned.is_empty() {
        return if matches!(field, "Proceeds" | "Taxes" | "IBCommission") {
            Ok(0.0)
        } else {
            Err(format!("missing {field}"))
        };
    }
    py_float(&cleaned).ok_or_else(|| format!("invalid {field} '{text}'"))
}

impl Importer for IbkrImporter {
    fn source(&self) -> Source {
        Source::Ibkr
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockUs
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut result = ImportResult::new(Source::Ibkr);
        // Python stopped with an exception on a file that is not UTF-8 text or not CSV.
        if let Err(e) = self.read(file, &mut result) {
            result.errors.push(e);
            return result;
        }
        result
            .transactions
            .sort_by(|a, b| (a.date, &a.txn_id).cmp(&(b.date, &b.txn_id)));
        result
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        self.check(result)
    }
}

impl IbkrImporter {
    fn read(&self, file: &[u8], result: &mut ImportResult) -> Result<(), String> {
        let text = pytext::decode_utf8_sig(file)?;
        let mut reader = DictReader::new(&text);
        let columns: HashSet<String> = reader
            .fieldnames()?
            .map_or_else(HashSet::new, |n| n.iter().cloned().collect());
        let missing: Vec<&str> = NEEDED
            .iter()
            .copied()
            .filter(|c| !columns.contains(*c))
            .collect();
        if !missing.is_empty() {
            result.errors.push(format!(
                "The Flex query has no {} column{}. Add it to the Trades section of the query.",
                missing.join(", "),
                if missing.len() > 1 { "s" } else { "" }
            ));
            return Ok(());
        }
        for (column, effect) in WANTED {
            if !columns.contains(column) {
                result.warnings.push(format!(
                    "The Flex query has no {column} column, so {effect}. Add it to the Trades section of the query."
                ));
            }
        }
        for (i, row) in reader.enumerate() {
            let row = row?;
            match self.row(&row) {
                Ok(Some(txn)) => result.transactions.push(txn),
                Ok(None) => result.warnings.push(format!(
                    "Row {}: skipped non-trade {}",
                    i + 2,
                    row.get("TransactionType").unwrap_or("None")
                )),
                Err(e) => result.errors.push(format!("Row {}: {e}", i + 2)),
            }
        }
        Ok(())
    }
}
