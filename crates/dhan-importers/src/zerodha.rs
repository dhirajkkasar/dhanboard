//! Zerodha tradebook CSVs (`app/importers/zerodha_importer.py`).

use dhan_domain::{AssetType, TxnType, py_datetime_fromisoformat, py_float_str, sha256_hex};
use dhan_pytext::{self as pytext, py_float, strptime};
use jiff::civil::Date;

use crate::importer::{ImportOptions, Importer};
use crate::pycsv::{DictReader, DictRow};
use crate::result::{Format, ImportResult, ParsedTransaction, Source};
use crate::trades::{asset_type_of, trade_ids};

/// Reads a Zerodha tradebook.
#[derive(Clone, Copy, Debug, Default)]
pub struct ZerodhaImporter;

impl ZerodhaImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(ZerodhaImporter)
    }
}

impl Importer for ZerodhaImporter {
    fn source(&self) -> Source {
        Source::Zerodha
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockIn
    }

    fn format(&self) -> Format {
        Format::Csv
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut result = ImportResult::new(Source::Zerodha);
        let text = pytext::decode_utf8_sig_lossy(file);
        if let Err(e) = read(&text, &mut result) {
            result.errors.push(format!("Failed to read CSV: {e}"));
            return result;
        }
        // In date order; Python sorts only when the whole file was read.
        result
            .transactions
            .sort_by(|a, b| (a.date, &a.txn_id).cmp(&(b.date, &b.txn_id)));
        result
    }
}

/// Every row into `result`; the CSV error that stopped the reading, if one did.
fn read(text: &str, result: &mut ImportResult) -> Result<(), String> {
    let mut reader = DictReader::new(text);
    // Headers in any case and spacing: "Symbol", " SYMBOL " and "symbol" are one.
    if let Some(names) = reader.fieldnames()?.filter(|n| !n.is_empty()) {
        let normal = names
            .iter()
            .map(|n| pytext::lower(pytext::strip(n)))
            .collect();
        reader.set_fieldnames(normal);
    }
    for (i, row) in reader.enumerate() {
        match parse_row(&row?) {
            Ok(txn) => result.transactions.push(txn),
            Err(e) => result.errors.push(format!("Row {}: {e}", i + 2)),
        }
    }
    Ok(())
}

/// Python's f-string of `row.get(key)`: the text, or `None`.
fn shown(row: &DictRow, key: &str) -> String {
    row.get(key).unwrap_or("None").to_owned()
}

fn parse_row(row: &DictRow) -> Result<ParsedTransaction, String> {
    let symbol = pytext::strip(row.text("symbol"));
    let isin = pytext::strip(row.text("isin"));
    if symbol.is_empty() {
        return Err("missing symbol".into());
    }
    if isin.is_empty() {
        return Err("missing isin".into());
    }
    let day = trade_date(pytext::strip(row.text("trade_date")))?;
    let kind = pytext::upper(pytext::strip(row.text("trade_type")));
    let quantity = number(row.get("quantity").unwrap_or(""), "quantity")?;
    let price = number(row.get("price").unwrap_or(""), "price")?;
    let trade_id = pytext::strip(row.text("trade_id"));
    let exchange = pytext::strip(row.text("exchange"));

    let amount = quantity * price;
    let (txn_type, amount_inr) = match kind.as_str() {
        "BUY" => (TxnType::Buy, -amount),
        "SELL" | "SALE" | "REDEMPTION" => (TxnType::Sell, amount),
        _ => {
            return Err(format!(
                "unknown trade_type '{}' (expected BUY/SELL)",
                shown(row, "trade_type")
            ));
        }
    };
    let (txn_id, former) = if trade_id.is_empty() {
        let extras = format!(
            "{symbol}|{isin}|{day}|{}|{}|{txn_type}|{exchange}",
            py_float_str(quantity),
            py_float_str(price)
        );
        (format!("zerodha_{}", &sha256_hex(&extras)[..12]), None)
    } else {
        let (id, former) = trade_ids("zerodha", trade_id, day, txn_type.as_str());
        (id, Some(former))
    };
    let mut t = ParsedTransaction::new(
        Source::Zerodha,
        asset_type_of(symbol),
        symbol,
        isin,
        txn_type,
        day,
    );
    t.isin = Some(isin.to_owned());
    t.units = Some(quantity);
    t.price_per_unit = Some(price);
    t.amount_inr = amount_inr;
    t.txn_id = txn_id;
    t.former_txn_id = former;
    t.exchange = Some(exchange.to_owned());
    Ok(t)
}

/// `%Y-%m-%d`, with a time after `T` or a space, or any ISO date and time.
fn trade_date(s: &str) -> Result<Date, String> {
    for format in ["%Y-%m-%d", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(t) = strptime(s, format)
            && let Some(day) = civil(t.year, t.month, t.day)
        {
            return Ok(day);
        }
    }
    py_datetime_fromisoformat(s).ok_or_else(|| format!("unparseable trade_date '{s}'"))
}

/// A date `strptime` already checked.
pub(crate) fn civil(year: i32, month: u8, day: u8) -> Option<Date> {
    Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()
}

/// A figure with commas, `$` and `₹` dropped.
fn number(raw: &str, field: &str) -> Result<f64, String> {
    let cleaned = pytext::strip(raw).replace([',', '$', '₹'], "");
    let cleaned = pytext::strip(&cleaned);
    if cleaned.is_empty() {
        return Err(format!("missing {field}"));
    }
    py_float(cleaned).ok_or_else(|| format!("invalid {field} '{raw}'"))
}
