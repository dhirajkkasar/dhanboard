//! Foreign assets and income: Schedule FA (foreign holdings, for the calendar year that ends
//! in the financial year), Schedules FSI and TR1 (foreign income and the credit for tax paid
//! on it), finding the holdings FA must list, and their peak and closing values. Countries
//! are named and coded as the bundled ITR-2 schema lists them (the United States is 2,
//! because 1 is Canada). Ported from `itr/schedule_fa.py`, `itr/schedule_fsi.py`,
//! `itr/foreign_holdings.py` and `itr/foreign_valuation.py`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use dhan_domain::{Ay, Txn, py_max, py_min, py_sum};
use dhan_engine::{LotError, build_lots_sells, match_lots};
use dhan_pytext as pytext;
use dhan_rules::itr_schema;
use indexmap::IndexMap;
use jiff::ToSpan;
use jiff::civil::Date;
use regex::Regex;
use serde_json::{Value, json};

use crate::error::ItrError;
use crate::rounding::rupees;
use crate::text::quoted;

const ALIASES: [(&str, &str); 8] = [
    ("CZECH REPUBLIC", "CZECHIA"),
    ("RUSSIA", "RUSSIAN FEDERATION"),
    ("SOUTH KOREA", "KOREA (REPUBLIC OF)"),
    (
        "UNITED KINGDOM",
        "UNITED KINGDOM OF GREAT BRITAIN AND NORTHERN IRELAND",
    ),
    ("UNITED STATES", "UNITED STATES OF AMERICA"),
    ("US", "UNITED STATES OF AMERICA"),
    ("USA", "UNITED STATES OF AMERICA"),
    ("VIETNAM", "VIET NAM"),
];

pub const DEFAULT_NATURE: &str = "LISTED FOREIGN COMPANY";
pub const DEFAULT_ADDRESS: &str = "NA";
pub const DEFAULT_ZIP: &str = "NA";

static ZIP: LazyLock<Regex> = LazyLock::new(|| {
    let d = pytext::digit_class();
    Regex::new(&format!(r"\A({d}{{5}})-?{d}{{4}}\z")).expect("fixed pattern")
});

/// The form takes 8 characters, so a US ZIP+4 (98109-5210) is filed as its first five digits.
fn zip(code: &str) -> String {
    let code = pytext::strip(code);
    let out = ZIP.replace(code, "$1");
    if out.is_empty() {
        DEFAULT_ZIP.into()
    } else {
        out.into_owned()
    }
}

/// Schedule FA's window: the calendar year in which the financial year starts.
pub fn calendar_year_window(fy_label: &str) -> Option<(Date, Date)> {
    let year = i16::try_from(crate::cfl::ay_year(fy_label)?).ok()?;
    Some((Date::new(year, 1, 1).ok()?, Date::new(year, 12, 31).ok()?))
}

/// Official country name to its code.
type Codes = HashMap<String, String>;

/// Official name to code, from the bundled schema's own description, per assessment year.
/// The cache is keyed by the parsed year, so it holds one map per bundled schema however the
/// label is written.
fn country_codes(ay_label: &str) -> Result<Arc<Codes>, ItrError> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<Codes>>>> = LazyLock::new(Mutex::default);
    let ay: Ay = ay_label
        .parse()
        .map_err(|_| ItrError::Refused(format!("No ITR schema for AY {}", quoted(ay_label))))?;
    let key = ay.to_string();
    if let Some(found) = CACHE.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Ok(found);
    }
    let schema = itr_schema(ay, "ITR-2")?;
    let node = &schema.json()["definitions"]["CountryCodeExcludingIndia"];
    let allowed: Vec<&str> = node["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut codes = HashMap::new();
    for entry in node["description"].as_str().unwrap_or("").split(';') {
        let (code, name) = entry.split_once(':').unwrap_or((entry, ""));
        let code = pytext::strip(code);
        if allowed.contains(&code) {
            codes.insert(
                pytext::upper(&pytext::split(name).collect::<Vec<_>>().join(" ")),
                code.to_owned(),
            );
        }
    }
    let codes = Arc::new(codes);
    if let Ok(mut cache) = CACHE.lock() {
        cache.insert(key, Arc::clone(&codes));
    }
    Ok(codes)
}

/// The official spelling for `CountryName`.
pub fn canonical_country_name(name: &str, ay_label: &str) -> Result<String, ItrError> {
    let key = pytext::upper(&pytext::split(name).collect::<Vec<_>>().join(" "));
    let key = ALIASES
        .iter()
        .find(|(alias, _)| *alias == key)
        .map_or(key, |(_, official)| (*official).to_owned());
    if country_codes(ay_label)?.contains_key(&key) {
        Ok(key)
    } else {
        Err(ItrError::Refused(format!(
            "Unsupported foreign country {} — use the name from the ITR country list",
            quoted(name)
        )))
    }
}

/// The department's code for a country: mostly dialling codes, but not always.
pub fn country_code(name: &str, ay_label: &str) -> Result<String, ItrError> {
    let key = canonical_country_name(name, ay_label)?;
    Ok(country_codes(ay_label)?
        .get(&key)
        .cloned()
        .unwrap_or_default())
}

/// One foreign equity or debt holding, in rupees.
#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ForeignAssetRow {
    pub country: String,
    pub entity: String,
    pub address: String,
    pub zip_code: String,
    pub nature: String,
    /// `YYYY-MM-DD`; the window's start when empty.
    pub acquire_date: String,
    pub initial: f64,
    pub peak: f64,
    pub closing: f64,
    pub gross_paid: f64,
    pub gross_proceeds: f64,
}

impl ForeignAssetRow {
    /// A row with Python's defaults.
    pub fn new(country: &str, entity: &str) -> ForeignAssetRow {
        ForeignAssetRow {
            country: country.into(),
            entity: entity.into(),
            address: DEFAULT_ADDRESS.into(),
            zip_code: DEFAULT_ZIP.into(),
            nature: DEFAULT_NATURE.into(),
            acquire_date: String::new(),
            initial: 0.0,
            peak: 0.0,
            closing: 0.0,
            gross_paid: 0.0,
            gross_proceeds: 0.0,
        }
    }
}

fn or<'a>(s: &'a str, default: &'a str) -> &'a str {
    if s.is_empty() { default } else { s }
}

/// The `ScheduleFA` node, or `None` with nothing to report.
pub fn build_schedule_fa(
    rows: &[ForeignAssetRow],
    calendar_year: i32,
    ay_label: &str,
) -> Result<Option<Value>, ItrError> {
    if rows.is_empty() {
        return Ok(None);
    }
    let mut details = Vec::new();
    for row in rows {
        let acquired = if row.acquire_date.is_empty() {
            format!("{calendar_year}-01-01")
        } else {
            row.acquire_date.clone()
        };
        details.push(json!({
            "CountryName": canonical_country_name(&row.country, ay_label)?,
            "CountryCodeExcludingIndia": country_code(&row.country, ay_label)?,
            "NameOfEntity": or(&row.entity, "NA"),
            "AddressOfEntity": or(&row.address, DEFAULT_ADDRESS),
            "ZipCode": zip(&row.zip_code),
            "NatureOfEntity": or(&row.nature, DEFAULT_NATURE),
            "InterestAcquiringDate": acquired,
            "InitialValOfInvstmnt": rupees(row.initial),
            "PeakBalanceDuringPeriod": rupees(row.peak),
            "ClosingBalance": rupees(row.closing),
            "TotGrossAmtPaidCredited": rupees(row.gross_paid),
            "TotGrossProceeds": rupees(row.gross_proceeds),
        }));
    }
    Ok(Some(json!({"DtlsForeignEquityDebtInterest": details})))
}

/// One foreign brokerage or custodial account (Table A2), in rupees.
#[derive(Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ForeignAccountRow {
    pub country: String,
    pub institution: String,
    pub address: String,
    pub zip_code: String,
    pub account_number: String,
    /// `OWNER`, `BENEFICIAL_OWNER` or `BENIFICIARY`, as the schema spells them.
    pub status: String,
    /// `YYYY-MM-DD`.
    pub opened: String,
    pub peak: f64,
    pub closing: f64,
    pub gross_paid: f64,
    /// I interest, D dividend, S sale proceeds, O other, N nothing paid.
    pub nature: String,
}

/// Table A2's rows.
pub fn build_foreign_accounts(
    rows: &[ForeignAccountRow],
    ay_label: &str,
) -> Result<Vec<Value>, ItrError> {
    rows.iter()
        .map(|row| {
            Ok(json!({
                "CountryName": canonical_country_name(&row.country, ay_label)?,
                "CountryCodeExcludingIndia": country_code(&row.country, ay_label)?,
                "FinancialInstName": or(&row.institution, "NA"),
                "FinancialInstAddress": or(&row.address, DEFAULT_ADDRESS),
                "ZipCode": zip(&row.zip_code),
                "AccountNumber": row.account_number,
                "Status": or(&row.status, "OWNER"),
                "AccOpenDate": row.opened,
                "PeakBalanceDuringPeriod": rupees(row.peak),
                "ClosingBalance": rupees(row.closing),
                "GrossAmtPaidCredited": rupees(row.gross_paid),
                "NatureOfAmount": or(&row.nature, "N"),
            }))
        })
        .collect()
}

// ── Schedules FSI and TR1 ─────────────────────────────────────────────────────

const RELIEF_SECTIONS: [&str; 3] = ["90", "90A", "91"];

/// One country's foreign income and the tax paid on it, in rupees.
#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ForeignIncomeRow {
    pub country: String,
    /// The foreign tax identification number; `NA` when empty.
    pub tin: String,
    pub dividends: f64,
    pub tax_paid_abroad: f64,
    /// The Indian tax on this income.
    pub tax_payable_inr: f64,
    /// 90 (a tax treaty), 90A or 91 (no treaty).
    pub relief_section: String,
    /// The credit actually allowed, when the cap on the whole liability bites; otherwise the
    /// lower of the two taxes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief_inr: Option<f64>,
}

/// The credit under s.90, 90A or 91: the lower of the foreign tax and the Indian tax.
pub fn relief_for(row: &ForeignIncomeRow) -> f64 {
    match row.relief_inr {
        Some(r) => py_max(0.0, r),
        None => py_min(
            py_max(0.0, row.tax_paid_abroad),
            py_max(0.0, row.tax_payable_inr),
        ),
    }
}

/// The `ScheduleFSI` node, or `None` with nothing to report.
pub fn build_schedule_fsi(
    rows: &[ForeignIncomeRow],
    ay_label: &str,
) -> Result<Option<Value>, ItrError> {
    if rows.is_empty() {
        return Ok(None);
    }
    let zero = json!({"IncFrmOutsideInd": 0, "TaxPaidOutsideInd": 0, "TaxPayableinInd": 0, "TaxReliefinInd": 0});
    let mut details = Vec::new();
    for row in rows {
        let other = json!({
            "IncFrmOutsideInd": rupees(row.dividends),
            "TaxPaidOutsideInd": rupees(row.tax_paid_abroad),
            "TaxPayableinInd": rupees(row.tax_payable_inr),
            "TaxReliefinInd": rupees(relief_for(row)),
        });
        details.push(json!({
            "CountryName": canonical_country_name(&row.country, ay_label)?,
            "CountryCodeExcludingIndia": country_code(&row.country, ay_label)?,
            "TaxIdentificationNo": or(&row.tin, "NA"),
            "IncFromSal": zero, "IncFromHP": zero, "IncCapGain": zero,
            "IncOthSrc": other, "TotalCountryWise": other,
        }));
    }
    Ok(Some(json!({"ScheduleFSIDtls": details})))
}

/// The `ScheduleTR1` node, or `None` when no credit is claimed: a country with no relief is
/// left out (its tax still shows in Schedule FSI).
pub fn build_schedule_tr1(
    rows: &[ForeignIncomeRow],
    ay_label: &str,
) -> Result<Option<Value>, ItrError> {
    let mut details = Vec::new();
    let (mut total_paid, mut total_relief, mut dtaa, mut non_dtaa) = (0_i64, 0_i64, 0_i64, 0_i64);
    for row in rows {
        let relief = rupees(relief_for(row));
        if relief <= 0 {
            continue;
        }
        let section = row.relief_section.as_str();
        if !RELIEF_SECTIONS.contains(&section) {
            return Err(ItrError::Refused(format!(
                "Unsupported relief section {} — expected one of ('90', '90A', '91')",
                quoted(section)
            )));
        }
        details.push(json!({
            "CountryName": canonical_country_name(&row.country, ay_label)?,
            "CountryCodeExcludingIndia": country_code(&row.country, ay_label)?,
            "TaxIdentificationNo": or(&row.tin, "NA"),
            "TaxPaidOutsideIndia": rupees(row.tax_paid_abroad),
            "TaxReliefOutsideIndia": relief,
            "ReliefClaimedUsSection": section,
        }));
        total_paid = total_paid.saturating_add(rupees(row.tax_paid_abroad));
        total_relief = total_relief.saturating_add(relief);
        if section == "91" {
            non_dtaa = non_dtaa.saturating_add(relief);
        } else {
            dtaa = dtaa.saturating_add(relief);
        }
    }
    if details.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!({
        "ScheduleTR": details,
        "TotalTaxPaidOutsideIndia": total_paid,
        "TotalTaxReliefOutsideIndia": total_relief,
        "TaxReliefOutsideIndiaDTAA": dtaa,
        "TaxReliefOutsideIndiaNotDTAA": non_dtaa,
        "TaxPaidOutsideIndFlg": "YES",
    })))
}

// ── which holdings Schedule FA must list ──────────────────────────────────────

const EPS: f64 = 1e-6;

/// What the portfolio knows of one holding held at any time in the window. Peak and closing
/// values need market prices and exchange rates; see [`value_holding`].
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ForeignHolding {
    pub asset_id: i64,
    pub name: String,
    pub identifier: String,
    pub units_opening: f64,
    pub units_closing: f64,
    pub first_acquired: Date,
    pub initial_inr: f64,
    pub gross_proceeds_inr: f64,
}

/// The holding as Schedule FA sees it, or `None` when it was not held in the window.
pub fn detect_foreign_holding<'a>(
    asset_id: i64,
    name: &str,
    identifier: Option<&str>,
    txns: impl IntoIterator<Item = &'a Txn>,
    fy_label: &str,
) -> Result<Option<ForeignHolding>, LotError> {
    let Some((start, end)) = calendar_year_window(fy_label) else {
        return Ok(None);
    };
    let (lots, sells) = build_lots_sells(txns.into_iter().filter(|t| t.date <= end))?;
    let earlier: Vec<_> = sells.iter().filter(|s| s.date < start).cloned().collect();
    let mut before: IndexMap<String, f64> = IndexMap::new();
    for m in match_lots(&lots, &earlier, 365) {
        *before.entry(m.lot_id).or_insert(0.0) += m.units_sold;
    }
    let held: Vec<_> = lots
        .iter()
        .map(|lot| {
            (
                lot,
                lot.units - before.get(&lot.lot_id).copied().unwrap_or(0.0),
            )
        })
        .filter(|(_, units)| *units > EPS)
        .collect();
    let window_sells: Vec<_> = sells.iter().filter(|s| s.date >= start).collect();
    if held.is_empty() && window_sells.is_empty() {
        return Ok(None);
    }
    let total = py_sum(held.iter().map(|(_, u)| *u));
    Ok(Some(ForeignHolding {
        asset_id,
        name: name.into(),
        identifier: identifier.unwrap_or("").into(),
        units_opening: py_sum(
            held.iter()
                .filter(|(lot, _)| lot.buy_date < start)
                .map(|(_, u)| *u),
        ),
        units_closing: py_max(0.0, total - py_sum(window_sells.iter().map(|s| s.units))),
        first_acquired: held
            .iter()
            .map(|(lot, _)| lot.buy_date)
            .min()
            .unwrap_or(start),
        initial_inr: py_sum(held.iter().map(|(lot, u)| u * lot.buy_price_per_unit)),
        gross_proceeds_inr: py_sum(window_sells.iter().map(|s| s.amount)),
    }))
}

// ── peak and closing values ───────────────────────────────────────────────────

/// Daily closes in US dollars for one share, as traded (split-adjusted to today).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarketHistory {
    pub closes: Vec<(Date, f64)>,
    /// Ex-date to dollars per share.
    pub dividends: Vec<(Date, f64)>,
    pub splits: Vec<Date>,
    pub name: String,
    pub address: String,
    pub zip_code: String,
    pub is_fund: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldingValue {
    pub peak_inr: f64,
    pub peak_on: Option<Date>,
    pub closing_inr: f64,
    pub dividends_inr: f64,
}

/// The latest value on or before a day, no more than ten days old.
struct Series {
    values: Vec<(Date, f64)>,
    what: &'static str,
}

impl Series {
    fn new(values: &[(Date, f64)], what: &'static str) -> Series {
        // A Python dict keeps the last value written for a day.
        let mut by_day: IndexMap<Date, f64> = IndexMap::new();
        for (d, v) in values {
            by_day.insert(*d, *v);
        }
        let mut values: Vec<(Date, f64)> = by_day.into_iter().collect();
        values.sort_by_key(|v| v.0);
        Series { values, what }
    }

    fn on(&self, day: Date) -> Result<f64, ItrError> {
        let i = self.values.partition_point(|v| v.0 <= day);
        match i.checked_sub(1).map(|i| self.values[i]) {
            Some((d, v)) if day.since(d).is_ok_and(|gap| gap.get_days() <= 10) => Ok(v),
            _ => Err(ItrError::Refused(format!(
                "No {} is available for {day}",
                self.what
            ))),
        }
    }
}

fn refuse_split(market: &MarketHistory, start: Date) -> Result<(), ItrError> {
    if market.splits.iter().any(|d| *d >= start) {
        return Err(ItrError::Refused(
            "The share has split since the year began, so past prices no longer match the units held".into(),
        ));
    }
    Ok(())
}

/// One lot held at any time in the window: a vesting or a purchase, with its own values.
#[derive(Clone, Debug, PartialEq)]
pub struct LotValue {
    pub lot_id: String,
    pub acquired: Date,
    /// Held when the window began, or acquired in it.
    pub units: f64,
    pub initial_inr: f64,
    pub peak_inr: f64,
    pub closing_inr: f64,
    pub dividends_inr: f64,
    pub proceeds_inr: f64,
}

/// A holding's lots, and what was left of them was worth at the end of each day of the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValuedLots {
    pub lots: Vec<LotValue>,
    pub days: Vec<(Date, f64)>,
}

/// What each lot cost in dollars, where every transaction of it says so.
fn dollar_costs(txns: &[&Txn]) -> HashMap<String, Option<f64>> {
    let mut costs: HashMap<String, Option<f64>> = HashMap::new();
    for t in txns.iter().filter(|t| t.kind.adds_units()) {
        let id = t
            .lot_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t.id.to_string());
        let cost = match (t.units, t.price_per_unit, t.forex_rate) {
            // A rate beside the price: the price is in dollars.
            (Some(u), Some(p), Some(_)) if u * p > 0.0 => Some(u * p),
            _ => None,
        };
        costs
            .entry(id)
            .and_modify(|c| *c = c.zip(cost).map(|(a, b)| a + b))
            .or_insert(cost);
    }
    costs
}

/// What turns a day's recorded sales into dollars at SBI's rate of that day, where every sale
/// of the day has its price in dollars and the rate is known; 1 for the other days.
fn sale_rates(txns: &[&Txn], rate: &Series) -> HashMap<Date, f64> {
    let mut days: HashMap<Date, Option<(f64, f64)>> = HashMap::new();
    for t in txns.iter().filter(|t| t.kind.sells_units()) {
        let recorded = t.amount.to_rupees_f64().abs();
        let sale = match (t.units, t.price_per_unit, t.forex_rate) {
            (Some(u), Some(p), Some(_)) if u.abs() * p > 0.0 && recorded > 0.0 => {
                Some((u.abs() * p, recorded))
            }
            _ => None,
        };
        days.entry(t.date)
            .and_modify(|d| *d = d.zip(sale).map(|(a, b)| (a.0 + b.0, a.1 + b.1)))
            .or_insert(sale);
    }
    days.into_iter()
        .filter_map(|(day, d)| {
            let (dollars, recorded) = d?;
            Some((day, dollars * rate.on(day).ok()? / recorded))
        })
        .collect()
}

/// Table A3's figures for each lot held in the window. The initial value is the lot's price
/// in dollars at SBI's TT buying rate of the day it was acquired, or its recorded cost in
/// rupees where either is not known; the proceeds of a sale likewise. Peak and closing are as in [`value_holding`]; a lot
/// acquired in the window was worth at least its cost on that day. Sales are matched to lots
/// as the gains are: the lot a sale names, else the earliest first.
pub fn value_lots<'a>(
    txns: impl IntoIterator<Item = &'a Txn>,
    fy_label: &str,
    market: &MarketHistory,
    usd_rates: &[(Date, f64)],
) -> Result<ValuedLots, ItrError> {
    let (start, end) = calendar_year_window(fy_label)
        .ok_or_else(|| ItrError::Refused(format!("Invalid year label {}", quoted(fy_label))))?;
    refuse_split(market, start)?;
    let txns: Vec<&Txn> = txns.into_iter().filter(|t| t.date <= end).collect();
    let costs = dollar_costs(&txns);
    let (lots, sells) =
        build_lots_sells(txns.iter().copied()).map_err(|e| ItrError::Refused(e.to_string()))?;
    let matches = match_lots(&lots, &sells, 365);
    let dividends_on: IndexMap<Date, f64> = market.dividends.iter().copied().collect();
    let price = Series::new(&market.closes, "share price");
    let rate = Series::new(usd_rates, "SBI exchange rate");
    let sale_rate = sale_rates(&txns, &rate);
    let mut days: Vec<(Date, f64)> = Vec::new();
    let mut day = start;
    while day <= end {
        days.push((day, 0.0));
        day = day
            .checked_add(1.day())
            .map_err(|_| ItrError::Refused("date out of range".into()))?;
    }
    let mut out = Vec::new();
    for lot in &lots {
        let sold = |on: &dyn Fn(Date) -> bool| -> f64 {
            py_sum(
                matches
                    .iter()
                    .filter(|m| m.lot_id == lot.lot_id && on(m.sell_date))
                    .map(|m| m.units_sold),
            )
        };
        let units = lot.units - sold(&|d| d < start);
        if units <= EPS {
            continue;
        }
        let in_dollars = costs
            .get(&lot.lot_id)
            .copied()
            .flatten()
            .and_then(|c| Some(c / lot.units * units * rate.on(lot.buy_date).ok()?));
        let initial = in_dollars.unwrap_or(lot.buy_price_per_unit * units);
        let (mut held, mut peak, mut dividends) = (units, 0.0, 0.0);
        for (day, together) in days.iter_mut().filter(|(d, _)| *d >= lot.buy_date) {
            if held <= EPS {
                break;
            }
            // Shares bought on the ex-date do not earn that dividend.
            if let Some(per_share) = dividends_on.get(day)
                && *day > lot.buy_date
            {
                dividends += held * per_share * rate.on(*day)?;
            }
            // Before the day's sales.
            let mut value = held * price.on(*day)? * rate.on(*day)?;
            // Worth its cost on the day it came, here and in the account's total.
            if *day == lot.buy_date && initial > value {
                value = initial;
            }
            if value > peak {
                peak = value;
            }
            let today = *day;
            let left = held - sold(&|d| d == today);
            // An account's balance is what the day ended with: shares sold the day they came,
            // as for tax, were never in it.
            if left > EPS {
                *together += value / held * left;
            }
            held = left;
        }
        let closing = if held > EPS {
            held * price.on(end)? * rate.on(end)?
        } else {
            0.0
        };
        let proceeds = py_sum(
            matches
                .iter()
                .filter(|m| m.lot_id == lot.lot_id && m.sell_date >= start)
                .map(|m| {
                    m.units_sold
                        * m.sell_price_per_unit
                        * sale_rate.get(&m.sell_date).unwrap_or(&1.0)
                }),
        );
        if ![initial, peak, closing, dividends, proceeds]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(ItrError::Refused(
                "The prices or exchange rates give no usable value for this holding".into(),
            ));
        }
        out.push(LotValue {
            lot_id: lot.lot_id.clone(),
            acquired: lot.buy_date,
            units,
            initial_inr: initial,
            peak_inr: peak,
            closing_inr: closing,
            dividends_inr: dividends,
            proceeds_inr: proceeds,
        });
    }
    Ok(ValuedLots { lots: out, days })
}

/// Peak, closing and dividend values in rupees over the calendar year: each day's units ×
/// that day's close × that day's SBI TT buying rate. A hole in the prices or rates is an
/// error, never an estimate.
pub fn value_holding<'a>(
    txns: impl IntoIterator<Item = &'a Txn>,
    fy_label: &str,
    market: &MarketHistory,
    usd_rates: &[(Date, f64)],
) -> Result<HoldingValue, ItrError> {
    let (start, end) = calendar_year_window(fy_label)
        .ok_or_else(|| ItrError::Refused(format!("Invalid year label {}", quoted(fy_label))))?;
    refuse_split(market, start)?;
    let (lots, sells) = build_lots_sells(txns.into_iter().filter(|t| t.date <= end))
        .map_err(|e| ItrError::Refused(e.to_string()))?;
    let mut bought: IndexMap<Date, f64> = IndexMap::new();
    let mut sold: IndexMap<Date, f64> = IndexMap::new();
    for lot in &lots {
        *bought.entry(lot.buy_date).or_insert(0.0) += lot.units;
    }
    for s in &sells {
        *sold.entry(s.date).or_insert(0.0) += s.units;
    }
    let dividends_on: IndexMap<Date, f64> = market.dividends.iter().copied().collect();
    let price = Series::new(&market.closes, "share price");
    let rate = Series::new(usd_rates, "SBI exchange rate");
    let mut units = py_sum(bought.iter().filter(|(d, _)| **d < start).map(|(_, u)| *u))
        - py_sum(sold.iter().filter(|(d, _)| **d < start).map(|(_, u)| *u));
    let (mut peak, mut peak_on, mut dividends) = (0.0, None, 0.0);
    let mut day = start;
    while day <= end {
        if let Some(per_share) = dividends_on.get(&day)
            && units > EPS
        {
            // Shares bought on the ex-date do not earn that dividend.
            dividends += units * per_share * rate.on(day)?;
        }
        let held = units + bought.get(&day).copied().unwrap_or(0.0); // before the day's sales
        if held > EPS {
            let value = held * price.on(day)? * rate.on(day)?;
            if value > peak {
                (peak, peak_on) = (value, Some(day));
            }
        }
        units = held - sold.get(&day).copied().unwrap_or(0.0);
        day = day
            .checked_add(1.day())
            .map_err(|_| ItrError::Refused("date out of range".into()))?;
    }
    let closing = if units > EPS {
        units * price.on(end)? * rate.on(end)?
    } else {
        0.0
    };
    // A price or rate written as `nan` or `inf` gives no usable value; Python fails later.
    if ![peak, closing, dividends].iter().all(|v| v.is_finite()) {
        return Err(ItrError::Refused(
            "The prices or exchange rates give no usable value for this holding".into(),
        ));
    }
    Ok(HoldingValue {
        peak_inr: peak,
        peak_on,
        closing_inr: closing,
        dividends_inr: dividends,
    })
}

/// The largest rates file read: SBI's whole history is well under a megabyte.
pub const MAX_SBI_BYTES: usize = 4 << 20;

/// `(day, TT buying rate)` from a CSV with `DATE` and `TT BUY` columns, misread rates left
/// out: one more than 15% from the median of the rates around it.
pub fn parse_sbi_rates(text: &str) -> Result<Vec<(Date, f64)>, ItrError> {
    if text.len() > MAX_SBI_BYTES {
        return Err(ItrError::Refused(
            "The SBI exchange rates file is too large".into(),
        ));
    }
    // Python's csv reader takes a blank first line as a header with no columns; the csv
    // crate would skip it and read the next line as the header.
    if text.starts_with(['\n', '\r']) {
        return Err(ItrError::Refused(
            "Could not read the SBI exchange rates".into(),
        ));
    }
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .has_headers(false)
        .from_reader(text.as_bytes());
    let mut records = reader.records();
    let header: Vec<String> = match records.next() {
        Some(Ok(h)) => h.iter().map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    // Python's csv module keeps a byte-order mark as part of the first column's name.
    let header: Vec<String> = header
        .into_iter()
        .enumerate()
        .map(|(i, h)| {
            if i == 0 && text.starts_with('\u{feff}') && !h.starts_with('\u{feff}') {
                format!("\u{feff}{h}")
            } else {
                h
            }
        })
        .collect();
    // With a repeated column name, Python's DictReader keeps the last.
    let column = |name: &str| header.iter().rposition(|h| h == name);
    let (date_at, rate_at) = (column("DATE"), column("TT BUY"));
    let mut rows: Vec<(Date, f64)> = Vec::new();
    for record in records.flatten() {
        let field = |at: Option<usize>| at.and_then(|i| record.get(i)).unwrap_or("");
        let day: String = field(date_at).chars().take(10).collect();
        let rate_text = field(rate_at);
        let Some(day) = crate::input::parse_day(&day) else {
            continue;
        };
        let rate = if rate_text.is_empty() {
            Some(0.0)
        } else {
            crate::text::py_float(rate_text)
        };
        let Some(rate) = rate else { continue };
        rows.push((day, rate));
    }
    rows.retain(|r| r.1 > 0.0);
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out: IndexMap<Date, f64> = IndexMap::new();
    for (i, (day, value)) in rows.iter().enumerate() {
        let window: Vec<f64> = rows[i.saturating_sub(10)..(i + 11).min(rows.len())]
            .iter()
            .map(|r| r.1)
            .collect();
        let typical = median(window);
        if (value - typical).abs() <= 0.15 * typical {
            out.insert(*day, *value);
        }
    }
    // A rate written as `inf` would make every later figure infinite; Python fails on it later.
    out.retain(|_, v| v.is_finite());
    if out.is_empty() {
        return Err(ItrError::Refused(
            "Could not read the SBI exchange rates".into(),
        ));
    }
    Ok(out.into_iter().collect())
}

/// Python's `statistics.median`: a plain sum and halving, overflow to infinity included.
#[allow(clippy::manual_midpoint)]
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

shown_in_debug! {
    ForeignHolding { asset_id, units_opening, units_closing }
    ForeignAssetRow { country, entity, nature, initial, peak, closing }
    ForeignAccountRow { country, institution, status, nature, peak, closing }
}

shown_in_debug! {
    ForeignIncomeRow { country, dividends, tax_paid_abroad, tax_payable_inr, relief_section }
}
