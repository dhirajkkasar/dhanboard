//! What Fidelity and IBKR files leave out: the exchange rates, and for Fidelity the ticker
//! and how the shares were acquired; and whether a Fidelity open lots file fits the sales on
//! record. Ported from `app/services/imports/us_trades.py` and `app/services/sbi_rates.py`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dhan_domain::{Asset, AssetType, Paise, Txn, TxnType, py_sum};
use dhan_importers::{
    FidelityClosedImporter, FidelityOpenImporter, IbkrImporter, ImportResult, OPEN_TXN_PREFIX,
    PaasaOrderImporter, Source,
};
use dhan_ports::{Portfolio, Stored, UsdRates};
use dhan_pytext::{py_g, py_json_dumps, py_regex};
use indexmap::IndexMap;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use regex::Regex;
use serde_json::{Map, Value};

use crate::error::{ServiceError, ServiceResult};

/// Sources whose files need the month-end USD rate.
pub fn is_us_source(source: Source) -> bool {
    matches!(
        source,
        Source::FidelityOpen | Source::FidelityClosed | Source::Ibkr | Source::PaasaOrder
    )
}

// ── SBI's month-end rate ─────────────────────────────────────────────────────

/// An older one means the archive missed the end of the month.
const MAX_GAP_DAYS: i64 = 7;
const KEEP: Duration = Duration::from_secs(3600);

/// The USD rate for a month's foreign trades: SBI's TT buying rate at the end of the month
/// before. SBI does not publish every day, so it is the last one published, if that is close
/// to the month's end. The published rates are kept an hour.
pub struct MonthlyRates {
    source: Arc<dyn UsdRates>,
    cached: Mutex<Option<Fetched>>,
}

/// When the published rates were read, and what they were.
type Fetched = (Instant, Arc<BTreeMap<Date, f64>>);

impl std::fmt::Debug for MonthlyRates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MonthlyRates").finish_non_exhaustive()
    }
}

fn month_names(ends: &[Date]) -> String {
    ends.iter()
        .map(|d| d.strftime("%B %Y").to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl MonthlyRates {
    pub fn new(source: Arc<dyn UsdRates>) -> MonthlyRates {
        MonthlyRates {
            source,
            cached: Mutex::new(None),
        }
    }

    fn published(&self) -> Result<Arc<BTreeMap<Date, f64>>, String> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, rates)) = cached.as_ref()
            && at.elapsed() <= KEEP
        {
            return Ok(Arc::clone(rates));
        }
        let rates = Arc::new(self.source.usd_rates()?);
        *cached = Some((Instant::now(), Arc::clone(&rates)));
        Ok(rates)
    }

    /// `{"2026-05": (day published, rate)}`.
    ///
    /// # Errors
    /// `Invalid` naming every month whose rate is missing, or why none could be read.
    pub fn for_months<'a>(
        &self,
        months: impl IntoIterator<Item = &'a str>,
    ) -> ServiceResult<BTreeMap<String, (Date, f64)>> {
        let months: BTreeSet<&str> = months.into_iter().collect();
        let mut ends = Vec::new();
        for m in &months {
            let first: Date = format!("{m}-01")
                .parse()
                .map_err(|_| ServiceError::Invalid(format!("{m} is not a month.")))?;
            ends.push(
                first
                    .yesterday()
                    .map_err(|_| ServiceError::Invalid(format!("{m} is not a month.")))?,
            );
        }
        let published = if months.is_empty() {
            Arc::default()
        } else {
            self.published().map_err(|e| {
                ServiceError::Invalid(format!("{e}. Needed: {}.", month_names(&ends)))
            })?
        };
        let newest = published.keys().next_back().copied();
        let mut found = BTreeMap::new();
        let mut missing = Vec::new();
        for (month, end) in months.iter().zip(&ends) {
            let from = end
                .checked_sub(jiff::Span::new().days(MAX_GAP_DAYS))
                .unwrap_or(Date::MIN);
            let day = published.range(from..=*end).next_back().map(|(d, _)| *d);
            match day {
                // Later days of that month may still come.
                Some(d) if !(newest.is_some_and(|n| n <= *end) && d != *end) => {
                    found.insert((*month).to_owned(), (d, published[&d]));
                }
                _ => missing.push(*end),
            }
        }
        if !missing.is_empty() {
            return Err(ServiceError::Invalid(format!(
                "There is no SBI exchange rate for the end of {}.",
                month_names(&missing)
            )));
        }
        Ok(found)
    }
}

// ── What the files leave out ─────────────────────────────────────────────────

/// What was filled in: the inputs to read the file with, the ticker, and what to show.
/// Debug output leaves them out.
#[derive(Clone, Default, PartialEq)]
pub struct UsInputs {
    pub user_inputs: Option<String>,
    pub ticker: String,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

impl std::fmt::Debug for UsInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsInputs").finish_non_exhaustive()
    }
}

fn not_a_ticker(word: &str) -> bool {
    matches!(
        word,
        "FW" | "FWD"
            | "RE"
            | "CSV"
            | "PDF"
            | "RSU"
            | "ESPP"
            | "US"
            | "USA"
            | "USD"
            | "INR"
            | "NRI"
            | "FY"
            | "ID"
            | "MY"
            | "THE"
            | "FOR"
            | "LOT"
            | "LOTS"
            | "OPEN"
            | "SOLD"
            | "AND"
            | "NEW"
            | "FID"
            | "JAN"
            | "FEB"
            | "MAR"
            | "APR"
            | "MAY"
            | "JUN"
            | "JUL"
            | "AUG"
            | "SEP"
            | "SEPT"
            | "OCT"
            | "NOV"
            | "DEC"
    )
}

fn us_assets(p: &Portfolio, member_id: Option<i64>) -> Vec<&Stored<Asset>> {
    let ids = member_id.map(|m| vec![m]);
    p.holdings(None, ids.as_deref())
        .into_iter()
        .filter(|a| a.asset_type == AssetType::StockUs)
        .collect()
}

/// Rows a Fidelity file brought, by the share's ticker (a later holding with the same
/// ticker takes its place, as in Python's dict).
fn fidelity_rows(
    p: &Portfolio,
    member_id: Option<i64>,
) -> IndexMap<Option<String>, Vec<&Stored<Txn>>> {
    static FIDELITY_ID: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"^fidelity_(open|closed|sold)_"));
    let mut found = IndexMap::new();
    for asset in us_assets(p, member_id) {
        let rows: Vec<_> = p
            .txns_of(asset.id)
            .iter()
            .filter(|t| FIDELITY_ID.is_match(&t.txn_id))
            .collect();
        if !rows.is_empty() {
            found.insert(asset.identifier.clone(), rows);
        }
    }
    found
}

/// The share a file is about, from the email's subject.
fn ticker_of(
    subject: &str,
    fidelity: &IndexMap<Option<String>, Vec<&Stored<Txn>>>,
    held: &HashSet<String>,
    warnings: &mut Vec<String>,
) -> ServiceResult<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\b[A-Z]{2,5}\b"));
    let view = dhan_pytext::py_word_view(subject);
    let named: BTreeSet<String> = WORD
        .find_iter(&view)
        .map(|m| subject[m.range()].to_owned())
        .filter(|w| !not_a_ticker(w) || held.contains(w))
        .collect();
    let known: Vec<&String> = named.iter().filter(|w| held.contains(*w)).collect();
    if let [one] = known.as_slice() {
        return Ok((*one).clone());
    }
    if named.len() == 1 {
        let ticker = named.into_iter().next().unwrap_or_default();
        warnings.push(format!(
            "{ticker} is not held yet, so this would add it as a new holding."
        ));
        return Ok(ticker);
    }
    if named.is_empty() && fidelity.len() == 1 {
        return Ok(fidelity
            .keys()
            .next()
            .cloned()
            .flatten()
            .unwrap_or_default());
    }
    Err(ServiceError::Invalid(
        "The file does not say which share it is about. Send it again with the ticker in the subject.".into(),
    ))
}

/// Closed lots do not say how the shares were acquired. The tracker often knows.
fn sources(content: &[u8], stored: &[&Stored<Txn>]) -> ServiceResult<Map<String, Value>> {
    let mut by_day: HashMap<String, &str> = HashMap::new();
    for t in stored {
        by_day.insert(
            t.date.to_string(),
            if t.kind == TxnType::Vest { "RS" } else { "SP" },
        );
    }
    let days = FidelityClosedImporter::acquisition_dates(content).map_err(ServiceError::Invalid)?;
    let only_vests = !stored.is_empty() && by_day.values().all(|v| *v == "RS");
    Ok(days
        .into_iter()
        .filter_map(|d| {
            let v = if only_vests {
                Some("RS")
            } else {
                by_day.get(&d).copied()
            };
            v.map(|v| (d, Value::from(v)))
        })
        .collect())
}

fn required_months(source: Source, content: &[u8]) -> ServiceResult<Vec<String>> {
    match source {
        Source::FidelityOpen => FidelityOpenImporter::required_months(content),
        Source::FidelityClosed => FidelityClosedImporter::required_months(content),
        Source::Ibkr => IbkrImporter::required_months(content),
        _ => PaasaOrderImporter::required_months(content),
    }
    .map_err(ServiceError::Invalid)
}

/// Python's truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Adds to the given inputs how each lot of a closed lots file was acquired, as far as the
/// tracker knows; what was typed wins.
fn add_sources(
    given: &mut Value,
    content: &[u8],
    held: &IndexMap<Option<String>, Vec<&Stored<Txn>>>,
    ticker: &str,
) -> ServiceResult<()> {
    let stored: Vec<&Stored<Txn>> =
        held.get(&Some(ticker.to_owned()))
            .map_or_else(Vec::new, |rows| {
                rows.iter()
                    .copied()
                    .filter(|t| matches!(t.kind, TxnType::Vest | TxnType::Buy))
                    .collect()
            });
    let mut merged = sources(content, &stored)?;
    match given.get("sources") {
        Some(Value::Object(typed_sources)) => {
            for (k, v) in typed_sources {
                merged.insert(k.clone(), v.clone());
            }
        }
        Some(v) if truthy(v) => {
            return Err(ServiceError::Invalid(
                "The sources given are not a list of days.".into(),
            ));
        }
        _ => {}
    }
    if let Value::Object(g) = given {
        g.insert("sources".into(), Value::Object(merged));
    }
    Ok(())
}

/// Fills in what was not given; whatever was given wins. `subject` is that of the email the
/// file came in, if it did.
///
/// # Errors
/// `Invalid` when the share cannot be told, a rate is missing, or the file cannot be read.
pub fn complete_inputs(
    source: Source,
    content: &[u8],
    user_inputs: Option<&str>,
    rates: &MonthlyRates,
    p: &Portfolio,
    member_id: Option<i64>,
    subject: Option<&str>,
) -> ServiceResult<UsInputs> {
    let unchanged = || {
        Ok(UsInputs {
            user_inputs: user_inputs.map(str::to_owned),
            ..UsInputs::default()
        })
    };
    let mut given: Value = match user_inputs.filter(|u| !u.is_empty()) {
        // The importer says what is wrong with it.
        Some(text) => match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => return unchanged(),
        },
        None => Value::Object(Map::new()),
    };
    let fidelity = !matches!(source, Source::Ibkr | Source::PaasaOrder);
    let typed = if fidelity && given.is_object() {
        given
            .get("exchange_rates")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()))
    } else {
        given.clone()
    };
    let Value::Object(mut typed) = typed else {
        return unchanged();
    };
    let mut found = UsInputs::default();
    if fidelity {
        let ticker = given
            .get("ticker")
            .filter(|v| truthy(v))
            .map_or_else(String::new, dhan_pytext::py_str);
        dhan_pytext::strip(&dhan_pytext::upper(&ticker)).clone_into(&mut found.ticker);
        let held = fidelity_rows(p, member_id);
        if found.ticker.is_empty()
            && let Some(subject) = subject
        {
            let tickers: HashSet<String> = us_assets(p, member_id)
                .iter()
                .filter_map(|a| a.identifier.clone().filter(|i| !i.is_empty()))
                .collect();
            found.ticker = ticker_of(subject, &held, &tickers, &mut found.warnings)?;
        }
        if source == Source::FidelityClosed {
            add_sources(&mut given, content, &held, &found.ticker)?;
        }
    }
    let needed: Vec<String> = required_months(source, content)?
        .into_iter()
        .filter(|m| !typed.contains_key(m))
        .collect();
    let filled = rates.for_months(needed.iter().map(String::as_str))?;
    if !filled.is_empty() {
        let days: BTreeSet<(Date, u64)> = filled.values().map(|(d, r)| (*d, r.to_bits())).collect();
        let shown: Vec<String> = days
            .iter()
            .map(|(d, r)| format!("{}: {}", d.strftime("%d %b %Y"), py_g(f64::from_bits(*r))))
            .collect();
        found
            .notes
            .push(format!("SBI rate for USD: {}.", shown.join(", ")));
    }
    for (month, (_, rate)) in filled {
        typed.insert(month, Value::from(rate));
    }
    let out = if fidelity {
        let mut g = match given {
            Value::Object(g) => g,
            _ => Map::new(),
        };
        g.insert("ticker".into(), Value::from(found.ticker.clone()));
        g.insert("exchange_rates".into(), Value::Object(typed));
        Value::Object(g)
    } else {
        Value::Object(typed)
    };
    found.user_inputs = Some(py_json_dumps(&out));
    Ok(found)
}

// ── The Fidelity open lots file ──────────────────────────────────────────────

/// Lots of the last open lots file that the new one replaces or no longer has.
pub fn stale_open_lots<'a>(
    p: &'a Portfolio,
    result: &ImportResult,
    member_id: Option<i64>,
) -> Vec<&'a Stored<Txn>> {
    if result.source != Source::FidelityOpen || result.all_txn_ids.is_empty() {
        return Vec::new();
    }
    let keep: HashSet<&str> = result.all_txn_ids.iter().map(String::as_str).collect();
    fidelity_rows(p, member_id)
        .swap_remove(&Some(result.ticker.clone()))
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.txn_id.starts_with(OPEN_TXN_PREFIX) && !keep.contains(t.txn_id.as_str()))
        .collect()
}

/// Which vest a lot is part of: acquisition date and cost per share in cents.
type Vest = (Date, i64);

fn cents(price: Option<f64>) -> i64 {
    Paise::from_rupees_f64(price.unwrap_or(0.0)).map_or(0, |p| p.0)
}

fn utc_day(at: jiff::Timestamp) -> Date {
    at.to_zoned_datetime(TimeZone::UTC).date()
}

fn units(rows: impl Iterator<Item = Option<f64>>) -> f64 {
    py_sum(rows.map(|u| u.unwrap_or(0.0)).collect::<Vec<_>>())
}

/// A closed lots file: the shares sold since the last open lots file, which that file will
/// show as gone.
fn closed_sales_since(
    result: &mut ImportResult,
    rows: &[&Stored<Txn>],
    vest: &HashMap<&str, Vest>,
) {
    let mut new: HashMap<Option<&str>, Vest> = HashMap::new();
    for t in &result.transactions {
        if t.txn_type != TxnType::Sell {
            new.insert(t.lot_id.as_deref(), (t.date, cents(t.price_per_unit)));
        }
    }
    let mut last: HashMap<Vest, &Stored<Txn>> = HashMap::new();
    for t in rows {
        if t.txn_id.starts_with(OPEN_TXN_PREFIX)
            && let Some(v) = t.lot_id.as_deref().and_then(|l| vest.get(l))
        {
            last.insert(*v, t);
        }
    }
    let sold = units(
        result
            .transactions
            .iter()
            .filter(|t| {
                t.txn_type == TxnType::Sell
                    && new
                        .get(&t.lot_id.as_deref())
                        .and_then(|v| last.get(v))
                        .is_some_and(|open| t.date >= utc_day(open.created_at))
            })
            .map(|t| t.units),
    );
    if sold != 0.0 {
        result.notes.push(format!(
            "{} {} shares were sold since the last open lots file. The holding is right once the new open lots \
             file is imported too.",
            py_g(sold),
            result.ticker
        ));
    }
}

/// A lot may only shrink by what was sold from it since the last open lots file.
pub fn compare_lots(p: &Portfolio, result: &mut ImportResult, member_id: Option<i64>) {
    let all = fidelity_rows(p, member_id);
    let rows: &[&Stored<Txn>] = all
        .get(&Some(result.ticker.clone()))
        .map_or(&[], Vec::as_slice);
    // A sold portion is a lot of its own.
    let mut vest: HashMap<&str, Vest> = HashMap::new();
    for t in rows {
        if t.kind != TxnType::Sell
            && let Some(lot) = t.lot_id.as_deref().filter(|l| !l.is_empty())
        {
            vest.insert(lot, (t.date, cents(t.price_per_unit)));
        }
    }
    if result.source == Source::FidelityClosed {
        closed_sales_since(result, rows, &vest);
        return;
    }
    let mut lots: IndexMap<Option<&str>, Vec<&Stored<Txn>>> = IndexMap::new();
    for t in stale_open_lots(p, result, member_id) {
        lots.entry(t.lot_id.as_deref()).or_default().push(t);
    }
    let mut notes = Vec::new();
    let mut warnings = Vec::new();
    for (lot_id, old) in &lots {
        // Python fails on a lot without an ID; there is nothing to compare it with.
        let Some(this) = lot_id.and_then(|l| vest.get(l)) else {
            continue;
        };
        let before = units(old.iter().map(|t| t.units));
        let after = units(
            result
                .transactions
                .iter()
                .filter(|t| t.lot_id.as_deref() == *lot_id)
                .map(|t| t.units),
        );
        let since = old
            .iter()
            .map(|t| t.created_at)
            .min()
            .map_or(Date::MIN, utc_day);
        let sold = units(
            rows.iter()
                .filter(|t| {
                    t.kind == TxnType::Sell
                        && t.lot_id.as_deref().and_then(|l| vest.get(l)) == Some(this)
                        && t.date >= since
                })
                .map(|t| t.units),
        );
        let lot = format!(
            "The {} lot of {} goes from {} to {} shares",
            result.ticker,
            old[0].date.strftime("%d %b %Y"),
            py_g(before),
            py_g(after)
        );
        if (before - after - sold).abs() <= 0.0001 {
            notes.push(format!("{lot}, as {} were sold.", py_g(sold)));
        } else {
            result.needs_another_file = true;
            warnings.push(format!(
                "{lot}, but the tracker has {} sold since the last file. Send the closed lots file too.",
                py_g(sold)
            ));
        }
    }
    result.notes.extend(notes);
    result.warnings.extend(warnings);
}
