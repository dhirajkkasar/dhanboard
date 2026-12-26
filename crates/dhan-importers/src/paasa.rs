//! Paasa, a US investing account whose trades Interactive Brokers carries out
//! (`app/importers/paasa_importer.py`). Paasa sends no statement of transactions: each trade
//! comes as an "order executed" email, which the inbox turns into a `.txt` file. The weekly
//! snapshot PDF lists holdings only, to compare with the trades stored; it adds nothing.
//!
//! The trade date is New York's: Paasa prints the fill time in IST, so a fill at 00:23 on
//! 11 June is a 10 June trade. Rupees are at SBI's rate for the month, as for IBKR, and the
//! estimated brokerage is part of the cost or comes off the proceeds.

use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType, py_max, sha256_hex};
use dhan_pdf::Pdf;
use dhan_pytext::{self as pytext, float_or_error, py_g, py_regex, strptime};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use regex::{Captures, Regex};

use crate::fx::{month_of, rate_for, rate_number, times, truthy};
use crate::ibkr::IbkrImporter;
use crate::importer::{ImportOptions, Importer};
use crate::result::{DematHolding, Format, ImportResult, ParsedTransaction, Source, Validation};
use crate::text::clip;
use crate::zerodha::civil;

/// The start of every Paasa trade's ID.
pub const PAASA_ID_PREFIX: &str = "paasa_";

const MONEY: &str = r"\$\s*([\d,]+(?:\.\d+)?)";

/// Why an order email could not be read: Python's `ValueError`, shown to the user, or
/// another exception, where Python stopped.
enum Unread {
    Said(String),
    Stopped(String),
}

fn number(text: &str) -> Result<f64, Unread> {
    float_or_error(&text.replace(',', "")).map_err(Unread::Said)
}

fn field<'t>(pattern: &Regex, text: &'t str, what: &str) -> Result<Captures<'t>, Unread> {
    pattern
        .captures(text)
        .ok_or_else(|| Unread::Said(format!("the order email has no {what}")))
}

/// `'11 Jun 2026 12:23 am'` in IST, as the day in New York.
///
/// # Errors
/// Python's `ValueError` message where the text is not in that form; `Stopped` where the
/// day falls outside the years a date can hold.
fn trade_day(filled: &str) -> Result<Date, Unread> {
    // A fill time is some twenty characters; a long one cannot be read, so it is not split.
    if filled
        .chars()
        .filter(|c| !c.is_whitespace())
        .nth(64)
        .is_some()
    {
        return Err(Unread::Said(
            "the text is too long to be a fill time".into(),
        ));
    }
    let words: Vec<&str> = pytext::split(filled).collect();
    let text = pytext::upper(&words.join(" "));
    let t = strptime(&text, "%d %b %Y %I:%M %p").map_err(Unread::Said)?;
    let day =
        civil(t.year, t.month, t.day).ok_or_else(|| Unread::Said("day out of range".into()))?;
    let at = DateTime::from_parts(
        day,
        jiff::civil::time(
            i8::try_from(t.hour).unwrap_or(0),
            i8::try_from(t.minute).unwrap_or(0),
            0,
            0,
        ),
    );
    let stopped = || Unread::Stopped("date value out of range".into());
    let ist = TimeZone::get("Asia/Kolkata").map_err(|_| stopped())?;
    let new_york = TimeZone::get("America/New_York").map_err(|_| stopped())?;
    let there = at
        .to_zoned_datetime(ist)
        .map_err(|_| stopped())?
        .with_time_zone(new_york)
        .date();
    if there.year() < 1 {
        return Err(stopped());
    }
    Ok(there)
}

/// Reads one "order executed" email. Exchange rates come as for IBKR: `{"2026-05": 85.0}`.
#[derive(Clone, Debug, Default)]
pub struct PaasaOrderImporter {
    ibkr: IbkrImporter,
}

impl PaasaOrderImporter {
    pub fn make(options: &ImportOptions) -> Box<dyn Importer> {
        Box::new(PaasaOrderImporter {
            ibkr: IbkrImporter::new(options),
        })
    }

    /// The month of the trade, for the rate to ask for; none when the fill time is not
    /// readable.
    ///
    /// # Errors
    /// Where Python stopped: a fill time whose day falls outside the years a date can hold.
    pub fn required_months(file: &[u8]) -> Result<Vec<String>, String> {
        let text = String::from_utf8_lossy(file);
        match field(&FILLED, &text, "fill time").and_then(|m| trade_day(&m[1])) {
            Ok(day) => Ok(vec![month_of(day)]),
            Err(Unread::Said(_)) => Ok(Vec::new()),
            Err(Unread::Stopped(why)) => Err(why),
        }
    }

    fn order(&self, text: &str) -> Result<ParsedTransaction, Unread> {
        static HEAD: LazyLock<Regex> =
            LazyLock::new(|| py_regex(r"(?mi)^(BUY|SELL) ([A-Z][A-Z.]{0,9})\s*$"));
        static NAME: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?mi)order for (.+?):\s*$"));
        static SHARES: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?mi)^Shares\s+([\d,.]+)"));
        static PRICE: LazyLock<Regex> =
            LazyLock::new(|| py_regex(&format!(r"(?mi)^Average price\s+{MONEY}")));
        static GROSS: LazyLock<Regex> =
            LazyLock::new(|| py_regex(&format!(r"(?mi)^(?:Buy|Sell) amount\s+{MONEY}")));
        static FEE: LazyLock<Regex> =
            LazyLock::new(|| py_regex(&format!(r"(?mi)^Est\. brokerage fee\s+{MONEY}")));
        let head = field(&HEAD, text, "BUY or SELL line")?;
        let (side, ticker) = (&head[1], &head[2]);
        // Copied into the notes; Python kept it whole.
        let name = clip(pytext::strip(&field(&NAME, text, "security name")?[1])).to_owned();
        let shares = number(&field(&SHARES, text, "number of shares")?[1])?;
        let price = number(&field(&PRICE, text, "average price")?[1])?;
        let gross = number(&field(&GROSS, text, "amount")?[1])?;
        let fee = match FEE.captures(text) {
            Some(m) => number(&m[1])?,
            None => 0.0,
        };
        let filled = field(&FILLED, text, "fill time")?[1].to_owned();
        let day = trade_day(&filled).map_err(|e| match e {
            Unread::Said(_) => Unread::Said(format!(
                "the fill time '{filled}' is not in the expected form"
            )),
            stopped @ Unread::Stopped(_) => stopped,
        })?;
        if shares <= 0.0 {
            return Err(Unread::Said("the order has no shares".into()));
        }
        let month = month_of(day);
        let rate = rate_for(self.ibkr.rates(), &month).map_err(Unread::Stopped)?;
        if rate.is_none() && self.ibkr.rates().is_some_and(truthy) {
            return Err(Unread::Said(format!("no exchange rate for {month}")));
        }
        let amount = match rate.filter(|r| truthy(r)) {
            Some(r) if side == "BUY" => times(-(gross + fee), r),
            Some(r) => times(py_max(gross - fee, 0.0), r),
            None => Ok(0.0),
        }
        .map_err(Unread::Stopped)?;
        // Python checks the rate first, then names the trade by the side as written: a
        // lower-case side is no trade kind.
        let kind = match side {
            "BUY" => TxnType::Buy,
            "SELL" => TxnType::Sell,
            other => return Err(Unread::Stopped(format!("'{other}' is not a trade"))),
        };
        let spaced: Vec<&str> = pytext::split(&filled).collect();
        let key = format!(
            "paasa|{ticker}|{}|{shares:.6}|{price:.4}|{side}",
            pytext::upper(&spaced.join(" "))
        );
        let mut t = ParsedTransaction::new(
            Source::PaasaOrder,
            AssetType::StockUs,
            ticker,
            ticker,
            kind,
            day,
        );
        t.units = Some(shares);
        t.price_per_unit = Some(price);
        t.forex_rate = rate.and_then(rate_number);
        t.amount_inr = amount;
        t.txn_id = format!("{PAASA_ID_PREFIX}{}", &sha256_hex(&key)[..16]);
        t.notes = Some(format!(
            "Paasa {} of {name}, est. brokerage ${}",
            pytext::lower(side),
            py_g(fee)
        ));
        Ok(t)
    }
}

static FILLED: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(?mi)^Filled at\s+(.+?)\s*$"));

impl Importer for PaasaOrderImporter {
    fn source(&self) -> Source {
        Source::PaasaOrder
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockUs
    }

    fn format(&self) -> Format {
        Format::Txt
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let mut result = ImportResult::new(Source::PaasaOrder);
        match self.order(&String::from_utf8_lossy(file)) {
            Ok(t) => result.transactions.push(t),
            Err(Unread::Said(why)) => {
                let mut chars = why.chars();
                let first = chars
                    .next()
                    .map_or_else(String::new, |c| pytext::upper(&c.to_string()));
                result.errors.push(format!("{first}{}.", chars.as_str()));
            }
            Err(Unread::Stopped(why)) => result
                .errors
                .push(format!("Could not read this Paasa order email: {why}")),
        }
        result
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        self.ibkr.check(result)
    }
}

/// Reads the weekly snapshot: holdings to compare with the trades stored.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaasaSnapshotImporter;

impl PaasaSnapshotImporter {
    pub fn make(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(PaasaSnapshotImporter)
    }
}

impl Importer for PaasaSnapshotImporter {
    fn source(&self) -> Source {
        Source::Paasa
    }

    fn asset_type(&self) -> AssetType {
        AssetType::StockUs
    }

    fn format(&self) -> Format {
        Format::Pdf
    }

    fn parse(&self, file: &[u8]) -> ImportResult {
        let Ok(pdf) = Pdf::open(file, None) else {
            let mut result = ImportResult::new(Source::Paasa);
            result.errors.push(
                "Could not read this Paasa snapshot: the file is damaged or not a real PDF".into(),
            );
            return result;
        };
        parse_paasa_snapshot_text(&pdf.texts().join("\n"))
    }

    fn validate(&self, result: &ImportResult) -> Validation {
        Validation {
            is_valid: result.errors.is_empty(),
            errors: result.errors.clone(),
            required_inputs: None,
        }
    }
}

/// Reads a weekly snapshot's text, as pdfplumber extracts it.
pub fn parse_paasa_snapshot_text(text: &str) -> ImportResult {
    static PERIOD: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"(?m)^(\d{1,2} \w+ \d{4}) - (\d{1,2} \w+ \d{4})\s*$"));
    static TICKER: LazyLock<Regex> =
        LazyLock::new(|| py_regex(&format!(r"^([A-Z][A-Z.]{{0,9}}) {MONEY} avg\.")));
    static QUANTITY: LazyLock<Regex> =
        LazyLock::new(|| py_regex(&format!(r"^([\d,]+(?:\.\d+)?) {MONEY} {MONEY}\s*$")));
    static AFTER_NAME: LazyLock<Regex> = LazyLock::new(|| py_regex(&format!(r"\s+{MONEY}.*$")));
    static AVG: LazyLock<Regex> = LazyLock::new(|| py_regex(r"avg\."));
    let mut result = ImportResult::new(Source::Paasa);
    let Some(period) = PERIOD.captures(text) else {
        result
            .errors
            .push("The weekly snapshot has no period.".into());
        return result;
    };
    let end = match strptime(&period[2], "%d %B %Y") {
        Ok(t) => civil(t.year, t.month, t.day),
        Err(_) => None,
    };
    let Some(end) = end else {
        result
            .errors
            .push("Could not read this Paasa snapshot: its period is not a date".into());
        return result;
    };
    let lines: Vec<&str> = pytext::splitlines(text).collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(ticker) = TICKER.captures(line) else {
            continue;
        };
        let Some(quantity) = i.checked_sub(1).and_then(|p| QUANTITY.captures(lines[p])) else {
            continue;
        };
        let name = if i > 1 {
            clip(&AFTER_NAME.replace(lines[i - 2], "")).to_owned()
        } else {
            ticker[1].to_owned()
        };
        // Python stopped at a quantity of commas alone.
        let Ok(units) = float_or_error(&quantity[1].replace(',', "")) else {
            let mut stopped = ImportResult::new(Source::Paasa);
            stopped.errors.push(format!(
                "Could not read this Paasa snapshot: the quantity of {} is not a number",
                &ticker[1]
            ));
            return stopped;
        };
        result.account.push(DematHolding {
            isin: ticker[1].to_owned(),
            name,
            day: end,
            units,
        });
    }
    if result.account.is_empty()
        && pytext::lower(text).contains("direct investing")
        && AVG.is_match(text)
    {
        result
            .warnings
            .push("The holdings in the weekly snapshot could not be read.".into());
    }
    result.period_end = Some(end);
    result
}
