//! The draft of a return: the portfolio's gains and the year's input document put together
//! into every figure the forms need, with the warnings and the blockers. Pure: the service
//! reads the portfolio and the tax summary, and keeps the result.
//!
//! Figures are compared exactly where Python tests a number's truth.
#![allow(clippy::float_cmp)]

use std::collections::{HashMap, HashSet};

use dhan_domain::{py_max, py_min, py_round, py_sum};
use dhan_engine::{Bucket, PerBucket, SetOff, apply_setoff, whole_rupees};
use dhan_pytext as pytext;
use dhan_rules::{FxRates, IncomeTax, Regime, TaxRules};
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::al::{self, Found};
use crate::comparison::{ComparisonRow, OwnLosses, compare, uses_theirs};
use crate::deductions;
use crate::error::ItrError;
use crate::foreign::{
    ForeignAccountRow, ForeignAssetRow, ForeignHolding, ForeignIncomeRow, calendar_year_window,
};
use crate::form_selector::{FormSelectionInput, select_form};
use crate::identity;
use crate::input::{Dict, LossType, ResidentialStatus, ReturnInput};
use crate::labels::fy_to_ay;
use crate::periods::{dividend_period, split_dividends, split_gains};
use crate::prefill::usable_losses;
use crate::rounding::AMOUNT_LIMIT;
use crate::s112a::{Schedule112A, Schedule112ALot, build_schedule_112a};
use crate::salary::{new_regime_exemption, salary_parts};
use crate::tax_compute::{
    IncomeBuckets, ItrTaxComputation, PerRegime, RegimeComparison, TaxOptions, compare_regimes,
    compute_return_tax,
};
use crate::taxes_paid;
use crate::text::{py_g, py_str, quoted, thousands};

/// Asset types whose sales the forms count as foreign.
pub const FOREIGN_ASSET_TYPES: [&str; 2] = ["STOCK_US", "RSU"];

// ── what the draft is made from ──────────────────────────────────────────────

/// One asset's gain of one term in the tax summary.
#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct SummaryAsset {
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub asset_type: Option<String>,
    #[serde(default)]
    pub gain: f64,
    #[serde(default)]
    pub sale_value: SaleValue,
    #[serde(default)]
    pub dated: Vec<(Date, f64)>,
    #[serde(default)]
    pub is_slab: bool,
    #[serde(default)]
    pub ltcg_exempt_eligible: bool,
    #[serde(default)]
    pub ltcg_lots: Vec<SummaryLot>,
    #[serde(default)]
    pub isin: Option<String>,
}

/// A sale value: absent, present without a figure, or given. Python tells the first two
/// apart: only a value that is present but unknown is warned about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SaleValue {
    #[default]
    Absent,
    Unknown,
    Given(f64),
}

impl<'de> Deserialize<'de> for SaleValue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<SaleValue, D::Error> {
        Ok(Option::<f64>::deserialize(d)?.map_or(SaleValue::Unknown, SaleValue::Given))
    }
}

impl Serialize for SaleValue {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            SaleValue::Given(v) => v.serialize(s),
            _ => s.serialize_none(),
        }
    }
}

/// One FIFO-matched sale of a listed share or fund unit held long.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct SummaryLot {
    pub buy_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub sell_price_per_unit: f64,
    #[serde(default)]
    pub jan31_2018_price: Option<f64>,
}

/// Interest the portfolio earned, by asset.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct InterestAsset {
    #[serde(default)]
    pub asset_type: Option<String>,
    #[serde(default)]
    pub interest: f64,
}

/// A loss carried forward from an earlier year, as the tracker knows it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct CarriedLoss {
    pub fy_label: String,
    #[serde(default)]
    pub amount_inr: Option<f64>,
    pub remaining_inr: f64,
    #[serde(default)]
    pub date_of_filing: Option<String>,
}

/// Losses carried forward by kind.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct CarriedLosses {
    #[serde(default)]
    pub stcl: Vec<CarriedLoss>,
    #[serde(default)]
    pub ltcl: Vec<CarriedLoss>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Assets<T> {
    #[serde(default)]
    pub assets: Vec<T>,
}

/// The tax service's summary of the year's gains, interest and losses.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct TaxSummary {
    #[serde(default)]
    pub stcg: Assets<SummaryAsset>,
    #[serde(default)]
    pub ltcg: Assets<SummaryAsset>,
    #[serde(default)]
    pub interest: Assets<InterestAsset>,
    /// Losses as they stood before this year's set-off.
    #[serde(default)]
    pub carryforward_opening: Option<CarriedLosses>,
    #[serde(default)]
    pub carryforward_balances: Option<CarriedLosses>,
}

/// What the portfolio knows besides the gains.
#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct PortfolioFacts {
    /// Dividends received, by the form's periods.
    #[serde(default)]
    pub dividends: Dict<f64>,
    /// Shares vested in the year, in rupees.
    #[serde(default)]
    pub vests: f64,
    #[serde(default)]
    pub assets: Option<Found>,
    #[serde(default)]
    pub asset_notes: Vec<String>,
}

// ── the draft ────────────────────────────────────────────────────────────────

/// What is left of each class of gains, by the form's periods.
pub type GainPeriods = IndexMap<&'static str, Option<IndexMap<&'static str, i64>>>;

/// Gains before set-off, as Schedule CG shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gross {
    pub gains: PerBucket,
    pub stcg_loss: f64,
    pub ltcg_loss: f64,
    /// Gain less loss, per bucket.
    pub net: PerBucket,
    /// The sale value of each bucket, and the part of it from foreign shares.
    pub sales: [(f64, f64); 4],
}

/// A loss brought forward into this return.
#[derive(Clone, Debug, PartialEq)]
pub struct BroughtForward {
    pub loss_type: LossType,
    pub ay_label: String,
    pub amount: f64,
    pub remaining: f64,
    pub filing_date: String,
    /// Taken from the department's pre-filled file: its keys come in another order.
    pub from_file: bool,
}

/// Brought forward and created this year.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CarryForward {
    pub brought_forward: Vec<BroughtForward>,
    pub created_stcl: f64,
    pub created_ltcl: f64,
}

/// Everything the forms need for one return.
#[derive(Clone, PartialEq)]
pub struct ReturnDraft {
    pub member_id: i64,
    pub fy_label: String,
    pub ay_label: String,
    pub form: &'static str,
    pub form_reasons: Vec<String>,
    pub salary_taxable: f64,
    /// Net of set-off: what the tax is worked out on.
    pub buckets: IncomeBuckets,
    pub gross: Gross,
    pub tax: ItrTaxComputation,
    pub schedule_112a: Schedule112A,
    pub setoff: SetOff,
    pub carryforward: CarryForward,
    pub foreign_assets: Vec<ForeignAssetRow>,
    pub foreign_accounts: Vec<ForeignAccountRow>,
    pub foreign_income: Vec<ForeignIncomeRow>,
    pub regime_comparison: RegimeComparison,
    pub foreign_holdings: Vec<ForeignHolding>,
    pub dividend_periods: IndexMap<&'static str, i64>,
    pub gain_periods: GainPeriods,
    pub provident_fund_interest: f64,
    pub bond_interest: f64,
    pub portfolio_assets: Found,
    pub needs_assets_liabilities: bool,
    pub warnings: Vec<String>,
    pub comparison: Vec<ComparisonRow>,
    pub blockers: Vec<String>,
}

fn buckets_json(p: &PerBucket) -> Map<String, Value> {
    Bucket::ALL
        .iter()
        .map(|b| (b.as_str().to_owned(), p[*b].into()))
        .collect()
}

impl Serialize for Gross {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = buckets_json(&self.gains);
        out.insert("stcg_loss".into(), self.stcg_loss.into());
        out.insert("ltcg_loss".into(), self.ltcg_loss.into());
        out.insert("net".into(), buckets_json(&self.net).into());
        let sales: Map<String, Value> = Bucket::ALL
            .iter()
            .zip(self.sales)
            .map(|(b, (sale, foreign))| {
                (
                    b.as_str().to_owned(),
                    serde_json::json!({"sale": sale, "foreign": foreign}),
                )
            })
            .collect();
        out.insert("sales".into(), sales.into());
        out.serialize(s)
    }
}

impl Serialize for BroughtForward {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(5))?;
        map.serialize_entry("loss_type", &self.loss_type)?;
        map.serialize_entry("ay_label", &self.ay_label)?;
        map.serialize_entry("amount", &self.amount)?;
        if self.from_file {
            map.serialize_entry("filing_date", &self.filing_date)?;
            map.serialize_entry("remaining", &self.remaining)?;
        } else {
            map.serialize_entry("remaining", &self.remaining)?;
            map.serialize_entry("filing_date", &self.filing_date)?;
        }
        map.end()
    }
}

/// The set-off as Python's dict: what was used, the class-net income and the cross set-off.
fn setoff_json(applied: &dhan_engine::SetOffApplied) -> Value {
    let cross = |c: &dhan_engine::CrossSetOff| serde_json::json!({"loss": c.loss, "stcg": c.stcg, "ltcg": c.ltcg, "left": c.left});
    serde_json::json!({
        "stcl_on_stcg": applied.stcl_on_stcg,
        "stcl_on_ltcg": applied.stcl_on_ltcg,
        "ltcl_on_ltcg": applied.ltcl_on_ltcg,
        "cf_stcl_used": applied.cf_stcl_used,
        "cf_stcl_left": applied.cf_stcl_left,
        "cf_ltcl_used": applied.cf_ltcl_used,
        "cf_ltcl_left": applied.cf_ltcl_left,
        "class_income": {
            "stcg_111a": applied.class_stcg_111a,
            "stcg_slab": applied.class_stcg_slab,
            "ltcg": applied.class_ltcg,
        },
        "cross": {
            "stcg_111a": cross(&applied.cross_from_111a),
            "stcg_slab": cross(&applied.cross_from_slab),
        },
    })
}

impl Serialize for ReturnDraft {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeMap};
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("member_id", &self.member_id)?;
        map.serialize_entry("fy_label", &self.fy_label)?;
        map.serialize_entry("ay_label", &self.ay_label)?;
        map.serialize_entry("form", self.form)?;
        map.serialize_entry("form_reasons", &self.form_reasons)?;
        map.serialize_entry("salary_taxable", &self.salary_taxable)?;
        map.serialize_entry("buckets", &self.buckets)?;
        map.serialize_entry("gross", &self.gross)?;
        map.serialize_entry("tax", &self.tax)?;
        map.serialize_entry("schedule_112a", &self.schedule_112a)?;
        map.serialize_entry("setoff", &setoff_json(&self.setoff.applied))?;
        map.serialize_entry(
            "carryforward",
            &serde_json::json!({
                "brought_forward": serde_json::to_value(&self.carryforward.brought_forward).map_err(S::Error::custom)?,
                "created_this_year": {"stcl": self.carryforward.created_stcl, "ltcl": self.carryforward.created_ltcl},
            }),
        )?;
        map.serialize_entry("cyl", &buckets_json(&self.setoff.current_year))?;
        map.serialize_entry("foreign_assets", &self.foreign_assets)?;
        if !self.foreign_accounts.is_empty() {
            map.serialize_entry("foreign_accounts", &self.foreign_accounts)?;
        }
        map.serialize_entry("foreign_income", &self.foreign_income)?;
        map.serialize_entry("regime_comparison", &self.regime_comparison)?;
        map.serialize_entry("foreign_holdings", &self.foreign_holdings)?;
        map.serialize_entry("dividend_periods", &self.dividend_periods)?;
        map.serialize_entry("gain_periods", &self.gain_periods)?;
        map.serialize_entry("provident_fund_interest", &self.provident_fund_interest)?;
        map.serialize_entry("bond_interest", &self.bond_interest)?;
        map.serialize_entry("portfolio_assets", &self.portfolio_assets)?;
        map.serialize_entry("needs_assets_liabilities", &self.needs_assets_liabilities)?;
        map.serialize_entry("warnings", &self.warnings)?;
        map.serialize_entry("comparison", &self.comparison)?;
        map.serialize_entry("blockers", &self.blockers)?;
        map.end()
    }
}

// ── income ───────────────────────────────────────────────────────────────────

pub(crate) fn rules_for(fy_label: &str) -> Result<&'static IncomeTax, ItrError> {
    let fy = fy_label
        .parse()
        .map_err(|_| ItrError::Refused(format!("Invalid year label {}", quoted(fy_label))))?;
    Ok(TaxRules::bundled().year(fy)?.income_tax()?)
}

/// Salary across the Form 16s, as the chosen regime taxes it.
pub fn taxable_salary(inp: &ReturnInput, rules: &IncomeTax) -> f64 {
    #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
    let net = salary_parts(inp, inp.regime, rules).net as f64;
    net
}

fn salary_warnings(inp: &ReturnInput, vests: f64) -> Vec<String> {
    let mut out = Vec::new();
    if inp.salary.is_empty() {
        out.push("No Form 16 attached — salary is taken as zero".into());
    }
    for f in &inp.salary {
        let who = if f.employer_name.is_empty() {
            "An employer"
        } else {
            &f.employer_name
        };
        let dropped = f.exemptions_10 - new_regime_exemption(f);
        if inp.regime == Regime::New && dropped > 0.0 {
            out.push(format!(
                "{who}: Rs {} of the Form 16's exemptions is not allowed under the new regime. \
                 If part of it is gratuity, leave encashment or similar, enter that part",
                thousands(dropped)
            ));
        } else if inp.regime == Regime::Old
            && f.gross_salary != 0.0
            && !f.opted_out_115bac
            && f.exemptions_10 == 0.0
        {
            out.push(format!(
                "{who}: the Form 16 shows no exemptions; add HRA or LTA if you can claim them"
            ));
        }
    }
    out.extend(employer_warnings(inp, vests));
    out
}

/// Interest the return declares, and where its parts came from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InterestDetail {
    pub fd_interest: f64,
    pub term_deposit_used: f64,
    pub epf_interest: f64,
    pub bond_interest: f64,
}

/// Declared savings and other interest, deposit interest and the taxable provident fund and
/// gold bond interest from the portfolio.
pub fn other_interest_total(inp: &ReturnInput, summary: &TaxSummary) -> (f64, InterestDetail) {
    let oi = &inp.other_income;
    let (mut fd, mut epf, mut bond) = (0.0, 0.0, 0.0);
    for a in &summary.interest.assets {
        match a.asset_type.as_deref() {
            Some("EPF") => epf += a.interest,
            Some("SGB") => bond += a.interest,
            _ => fd += a.interest,
        }
    }
    let (epf, bond) = (whole_rupees(epf), whole_rupees(bond));
    let term_deposit = oi.term_deposit_interest_override.unwrap_or(fd);
    let total = oi.savings_interest
        + oi.other_interest
        + oi.interest_on_it_refund
        + term_deposit
        + epf
        + bond;
    (
        total,
        InterestDetail {
            fd_interest: fd,
            term_deposit_used: term_deposit,
            epf_interest: epf,
            bond_interest: bond,
        },
    )
}

/// The rate bucket of one asset's gain of a term.
fn bucket(long: bool, a: &SummaryAsset) -> Bucket {
    if a.is_slab {
        // Long-term gains taxed at slab rates too: deemed short-term (s.50AA).
        Bucket::StcgSlab
    } else if !long {
        Bucket::Stcg111a
    } else if a.ltcg_exempt_eligible {
        Bucket::Ltcg112a
    } else {
        Bucket::LtcgOther
    }
}

fn terms(summary: &TaxSummary) -> impl Iterator<Item = (bool, &SummaryAsset)> {
    let short = summary.stcg.assets.iter().map(|a| (false, a));
    short.chain(summary.ltcg.assets.iter().map(|a| (true, a)))
}

fn name_or_unknown(name: Option<&String>) -> &str {
    name.map(String::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or("?")
}

/// Each class of gains the form splits by period, after every set-off.
fn gain_periods(
    summary: &TaxSummary,
    buckets: &IncomeBuckets,
    fy_start: i32,
    warnings: &mut Vec<String>,
) -> Result<GainPeriods, ItrError> {
    let mut dated: [(&'static str, Vec<(Date, f64)>); 3] = [
        ("stcg_111a", Vec::new()),
        ("stcg_slab", Vec::new()),
        ("ltcg", Vec::new()),
    ];
    let mut undated = Vec::new();
    for (long, a) in terms(summary) {
        let at = match bucket(long, a) {
            Bucket::Stcg111a => 0,
            Bucket::StcgSlab => 1,
            _ => 2,
        };
        dated[at].1.extend(a.dated.iter().copied());
        if a.gain - py_sum(a.dated.iter().map(|d| d.1)) > 1.0 {
            undated.push(name_or_unknown(a.asset_name.as_ref()).to_owned());
        }
    }
    let left = [
        buckets.stcg_111a,
        buckets.stcg_slab,
        buckets.ltcg_112a + buckets.ltcg_other_12_5,
    ];
    if !undated.is_empty() && left.iter().any(|v| *v != 0.0) {
        warnings.push(format!(
            "The sale date of {} is not known: its gain is shown in the first period of \
             Schedule CG, table F. Correct it in the utility if you owe interest for late advance tax",
            undated.join(", ")
        ));
    }
    dated
        .iter()
        .zip(left)
        .map(|((k, sales), left)| {
            #[allow(clippy::cast_possible_truncation)] // whole rupees within ±1e15
            let left = py_round(left, 0) as i64;
            match split_gains(sales, left, fy_start) {
                Some(split) => Ok((*k, Some(split))),
                // A sale after the year ends, as Python refuses it.
                None => Err(ItrError::Refused(
                    sales
                        .iter()
                        .find(|(d, _)| dividend_period(*d, fy_start).is_none())
                        .map_or_else(
                            || "A sale is outside the financial year".to_owned(),
                            |(d, _)| format!("{d} is outside the financial year"),
                        ),
                )),
            }
        })
        .collect()
}

/// Gains, losses (as positive numbers) and sales per rate bucket.
fn bucket_gains(
    summary: &TaxSummary,
    warnings: &mut Vec<String>,
) -> (PerBucket, PerBucket, [(f64, f64); 4]) {
    let (mut gains, mut losses) = (PerBucket::default(), PerBucket::default());
    let mut sales = [(0.0, 0.0); 4];
    for (long, a) in terms(summary) {
        let b = bucket(long, a);
        if a.gain >= 0.0 {
            gains[b] += a.gain.abs();
        } else {
            losses[b] += a.gain.abs();
        }
        let sale = match a.sale_value {
            SaleValue::Given(sale) => sale,
            given => {
                // Only the gain is known: it is reported without inventing a sale price.
                if a.gain != 0.0 && given == SaleValue::Unknown {
                    warnings.push(format!(
                        "Sale value and cost of {} are not known — Schedule CG shows only the gain; \
                         correct it before filing",
                        name_or_unknown(a.asset_name.as_ref())
                    ));
                }
                py_max(0.0, a.gain)
            }
        };
        sales[b as usize].0 += sale;
        if a.asset_type
            .as_deref()
            .is_some_and(|t| FOREIGN_ASSET_TYPES.contains(&t))
        {
            sales[b as usize].1 += sale;
        }
    }
    for b in Bucket::ALL {
        gains[*b] = whole_rupees(gains[*b]);
        losses[*b] = whole_rupees(losses[*b]);
    }
    (
        gains,
        losses,
        sales.map(|(s, f)| (whole_rupees(s), whole_rupees(f))),
    )
}

fn brought_forward_rows(cf: &CarriedLosses) -> Result<Vec<BroughtForward>, ItrError> {
    let mut rows = Vec::new();
    for (loss_type, list) in [(LossType::Stcl, &cf.stcl), (LossType::Ltcl, &cf.ltcl)] {
        for r in list {
            rows.push(BroughtForward {
                loss_type,
                ay_label: fy_to_ay(&r.fy_label)?,
                amount: r.amount_inr.unwrap_or(r.remaining_inr),
                remaining: r.remaining_inr,
                filing_date: r.date_of_filing.clone().unwrap_or_default(),
                from_file: false,
            });
        }
    }
    Ok(rows)
}

/// The credit for one country: the lower of the foreign and the Indian tax.
fn min_relief(row: &ForeignIncomeRow) -> f64 {
    py_min(
        py_max(0.0, row.tax_paid_abroad),
        py_max(0.0, row.tax_payable_inr),
    )
}

/// This year's Schedule FSI and TR1 row. The Indian tax on the foreign dividends is their
/// share of the slab tax on normal income, the same cap the tax computation applies.
fn foreign_income_rows(inp: &ReturnInput, tax0: &ItrTaxComputation) -> Vec<ForeignIncomeRow> {
    let f = &inp.foreign;
    if f.dividends <= 0.0 && f.tax_paid_abroad <= 0.0 {
        return Vec::new();
    }
    let share = if tax0.normal_income == 0.0 {
        0.0
    } else {
        f.dividends / tax0.normal_income
    };
    vec![ForeignIncomeRow {
        country: if f.country.is_empty() {
            "UNITED STATES OF AMERICA".into()
        } else {
            f.country.clone()
        },
        tin: if f.tin.is_empty() {
            "NA".into()
        } else {
            f.tin.clone()
        },
        dividends: f.dividends,
        tax_paid_abroad: f.tax_paid_abroad,
        tax_payable_inr: tax0.normal_tax_inr * share,
        relief_section: f.relief_section.as_str().to_owned(),
        relief_inr: None,
    }]
}

/// Python's `float()` of a JSON value from an override, with its messages.
fn float_of(v: Option<&Value>) -> Result<f64, ItrError> {
    match v {
        None => Ok(0.0),
        Some(v) if !al::truthy(v) => Ok(0.0),
        Some(Value::Bool(_)) => Ok(1.0),
        Some(Value::Number(n)) => Ok(n.as_f64().unwrap_or(0.0)),
        Some(Value::String(s)) => crate::text::py_float(s).ok_or_else(|| {
            ItrError::Refused(format!("could not convert string to float: {}", quoted(s)))
        }),
        Some(other) => Err(ItrError::Refused(format!(
            "float() argument must be a string or a real number, not '{}'",
            if other.is_array() { "list" } else { "dict" }
        ))),
    }
}

/// `str(ov.get(key) or "")`.
fn text_of(ov: &Map<String, Value>, key: &str) -> String {
    ov.get(key)
        .filter(|v| al::truthy(v))
        .map_or_else(String::new, py_str)
}

/// Python's `str(ov.get(a) or ov.get(b) or default)`.
fn first_text(ov: &Map<String, Value>, keys: &[&str], default: &str) -> String {
    keys.iter()
        .find_map(|k| ov.get(*k).filter(|v| al::truthy(v)).map(py_str))
        .unwrap_or_else(|| default.to_owned())
}

fn override_keys(ov: &Map<String, Value>) -> HashSet<String> {
    ["asset", "entity", "name"]
        .iter()
        .map(|k| pytext::lower(pytext::strip(&text_of(ov, k))))
        .filter(|k| !k.is_empty())
        .collect()
}

fn holding_keys(h: &ForeignHolding) -> HashSet<String> {
    [&h.name, &h.identifier]
        .iter()
        .map(|k| pytext::lower(pytext::strip(k)))
        .filter(|k| !k.is_empty())
        .collect()
}

/// The Schedule FA row an override gives, with what the portfolio knows of its holding.
fn override_row(
    ov: &Map<String, Value>,
    holding: Option<&ForeignHolding>,
    as_of: Date,
    fx: &FxRates,
) -> Result<ForeignAssetRow, ItrError> {
    let entity = pytext::strip(&first_text(ov, &["entity", "name", "asset"], "")).to_owned();
    let currency = pytext::upper(&first_text(ov, &["currency"], "INR"));
    let usable = |field: &str, value: f64| -> Result<f64, ItrError> {
        // Python files such a figure and fails later, or files nonsense; it is refused here.
        if value.is_finite() && value.abs() <= AMOUNT_LIMIT {
            return Ok(value);
        }
        Err(ItrError::Refused(format!(
            "Schedule FA: the {field} of {} is not a usable figure",
            if entity.is_empty() {
                "a foreign company".to_owned()
            } else {
                quoted(&entity)
            }
        )))
    };
    let amount = |field: &str| -> Result<f64, ItrError> {
        let value = usable(field, float_of(ov.get(field))?)?;
        if value == 0.0 || currency == "INR" {
            return Ok(value);
        }
        let rate = match ov.get("fx_rate") {
            None | Some(Value::Null) => None,
            given => Some(float_of(given)?),
        };
        Ok(fx.convert_inr(value, &currency, as_of, false, rate)?)
    };
    Ok(ForeignAssetRow {
        country: pytext::strip(&first_text(ov, &["country"], "UNITED STATES OF AMERICA"))
            .to_owned(),
        entity: if entity.is_empty() {
            "NA".into()
        } else {
            entity.clone()
        },
        address: first_text(ov, &["address"], "NA"),
        zip_code: first_text(ov, &["zip_code", "zip"], "NA"),
        nature: first_text(ov, &["nature"], "LISTED FOREIGN COMPANY"),
        acquire_date: ov
            .get("acquire_date")
            .filter(|v| al::truthy(v))
            .map(py_str)
            .or_else(|| holding.map(|h| h.first_acquired.to_string()))
            .unwrap_or_default(),
        initial: if ov.contains_key("initial") {
            amount("initial")?
        } else {
            whole_rupees(holding.map_or(0.0, |h| h.initial_inr))
        },
        peak: amount("peak")?,
        closing: amount("closing")?,
        gross_paid: amount("gross_paid")?,
        gross_proceeds: if ov.contains_key("gross_proceeds") {
            amount("gross_proceeds")?
        } else {
            whole_rupees(holding.map_or(0.0, |h| h.gross_proceeds_inr))
        },
    })
}

/// Whether the overrides matched to a holding give its peak and, if any units are left, its
/// closing value.
fn held_in_full(
    overrides: &[Map<String, Value>],
    matched: &[usize],
    h: &ForeignHolding,
) -> Result<bool, ItrError> {
    if matched.is_empty() {
        return Ok(false);
    }
    for i in matched {
        // As Python's `> 0`: a figure that is not a number is no peak.
        if float_of(overrides[*i].get("peak"))?.partial_cmp(&0.0)
            != Some(std::cmp::Ordering::Greater)
        {
            return Ok(false);
        }
    }
    if h.units_closing <= 1e-6 {
        return Ok(true);
    }
    for i in matched {
        if float_of(overrides[*i].get("closing"))? > 0.0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Schedule FA rows from the overrides typed for foreign holdings. A holding the portfolio
/// shows in the window without complete details is a blocker: an undisclosed foreign asset
/// is penalised even when no tax is due.
fn foreign_asset_rows(
    inp: &ReturnInput,
    summary: &TaxSummary,
    holdings: &[ForeignHolding],
    fx: &FxRates,
    warnings: &mut Vec<String>,
    blockers: &mut Vec<String>,
) -> Result<Vec<ForeignAssetRow>, ItrError> {
    let overrides = &inp.foreign.fa_asset_overrides;
    let as_of = calendar_year_window(&inp.fy_label)
        .ok_or_else(|| ItrError::Refused(format!("Invalid year label {}", quoted(&inp.fy_label))))?
        .1;
    let keys: Vec<HashSet<String>> = overrides.iter().map(override_keys).collect();
    let matches = |h: &ForeignHolding| -> Vec<usize> {
        let ids = holding_keys(h);
        (0..overrides.len())
            .filter(|i| !ids.is_disjoint(&keys[*i]))
            .collect()
    };
    // One row for a holding: what the portfolio knows need not be typed again. (Several
    // rows are lots, so figures for the whole holding would count twice.)
    let mut known: HashMap<usize, &ForeignHolding> = HashMap::new();
    for h in holdings {
        if let [only] = matches(h)[..] {
            known.insert(only, h);
        }
    }
    let mut rows = Vec::new();
    let mut covered: HashSet<String> = HashSet::new();
    for (i, ov) in overrides.iter().enumerate() {
        let entity = pytext::strip(&first_text(ov, &["entity", "name", "asset"], "")).to_owned();
        let row = override_row(ov, known.get(&i).copied(), as_of, fx)?;
        if row.address == "NA" || row.zip_code == "NA" {
            warnings.push(format!(
                "Schedule FA: the address and ZIP code of {} are missing — they would be filed as 'NA'",
                if entity.is_empty() { "a foreign company".to_owned() } else { dhan_domain::echo(&entity) }
            ));
        }
        rows.push(row);
        covered.extend(keys[i].iter().cloned());
    }
    for h in holdings {
        covered.insert(pytext::lower(pytext::strip(&h.name)));
        if !held_in_full(overrides, &matches(h), h)? {
            blockers.push(format!(
                "Schedule FA: {} was held in calendar year {} ({} units on {as_of}) — enter its peak \
                 and closing value for that year",
                h.name,
                as_of.year(),
                py_g(h.units_closing)
            ));
        }
    }
    if inp.foreign.dividends != 0.0 && rows.is_empty() && holdings.is_empty() {
        blockers.push(
            "Schedule FA: a foreign dividend is reported but no foreign asset is — add the shares that paid it"
                .into(),
        );
    }
    for (_, a) in terms(summary) {
        if a.asset_type.as_deref() != Some("STOCK_US") {
            continue;
        }
        let name = pytext::strip(a.asset_name.as_deref().unwrap_or("")).to_owned();
        if covered.contains(&pytext::lower(&name)) {
            continue;
        }
        warnings.push(format!(
            "Foreign asset {} has no Schedule FA details — add a fa_asset_overrides entry with its \
             country and calendar-year balances",
            if name.is_empty() { "?" } else { &name }
        ));
    }
    Ok(rows)
}

/// Table A2's rows from the accounts entered. One that is not complete is a blocker: the
/// form has no blank cell for it.
fn foreign_account_rows(
    inp: &ReturnInput,
    blockers: &mut Vec<String>,
) -> Result<Vec<ForeignAccountRow>, ItrError> {
    // Only an ordinary resident owes Schedule FA.
    if inp.residential_status != ResidentialStatus::Res {
        return Ok(Vec::new());
    }
    let (start, end) = calendar_year_window(&inp.fy_label).ok_or_else(|| {
        ItrError::Refused(format!("Invalid year label {}", quoted(&inp.fy_label)))
    })?;
    let mut rows = Vec::new();
    for a in &inp.foreign_accounts {
        let text = |s: &str| pytext::strip(s).to_owned();
        let name = text(&a.institution);
        let shown = if name.is_empty() {
            "a foreign account".to_owned()
        } else {
            dhan_domain::echo(&name)
        };
        let opened = crate::input::parse_day(&text(&a.opened));
        for (missing, what) in [
            (name.is_empty(), "the institution's name"),
            (text(&a.address).is_empty(), "its address"),
            (text(&a.zip_code).is_empty(), "its ZIP code"),
            (text(&a.account_number).is_empty(), "the account number"),
            (opened.is_none(), "the date it was opened"),
            (a.peak <= 0.0, "its highest value in the year"),
        ] {
            if missing {
                blockers.push(format!("Schedule FA: enter {what} for {shown}"));
            }
        }
        if opened.is_some_and(|d| d > end) {
            blockers.push(format!(
                "Schedule FA: {shown} was opened after calendar year {}, so it belongs in a later return",
                start.year()
            ));
        }
        if [a.peak, a.closing, a.gross_paid]
            .iter()
            .any(|v| !(v.is_finite() && *v >= 0.0 && *v <= AMOUNT_LIMIT))
        {
            return Err(ItrError::Refused(format!(
                "Schedule FA: a figure of {shown} is not usable"
            )));
        }
        let nature = if ["I", "D", "S", "O"].contains(&a.nature.as_str()) && a.gross_paid > 0.0 {
            a.nature.clone()
        } else if a.gross_paid > 0.0 {
            "O".to_owned()
        } else {
            "N".to_owned()
        };
        rows.push(ForeignAccountRow {
            country: text(&a.country),
            institution: name,
            address: text(&a.address),
            zip_code: text(&a.zip_code),
            account_number: text(&a.account_number),
            status: a.status.as_str().to_owned(),
            opened: opened.map_or_else(String::new, |d| d.to_string()),
            peak: a.peak,
            closing: a.closing,
            gross_paid: a.gross_paid,
            nature,
        });
    }
    Ok(rows)
}

fn lots_112a(summary: &TaxSummary, warnings: &mut Vec<String>) -> Vec<Schedule112ALot> {
    let mut lots = Vec::new();
    let before = jiff::civil::date(2018, 1, 31);
    for a in summary
        .ltcg
        .assets
        .iter()
        .filter(|a| a.ltcg_exempt_eligible)
    {
        for l in &a.ltcg_lots {
            let fmv = l.jan31_2018_price.unwrap_or(0.0);
            if l.buy_date <= before && fmv == 0.0 {
                warnings.push(format!(
                    "No 31-Jan-2018 FMV for {} lot bought {}; grandfathering falls back to actual cost",
                    a.asset_name.as_deref().unwrap_or("None"),
                    l.buy_date
                ));
            }
            lots.push(Schedule112ALot {
                isin: a.isin.clone().unwrap_or_default(),
                name: a.asset_name.clone().unwrap_or_default(),
                units: l.units,
                buy_date: l.buy_date,
                cost_per_unit: l.buy_price_per_unit,
                sale_price_per_unit: l.sell_price_per_unit,
                fmv_31jan2018_per_unit: fmv,
                transfer_expenses: 0.0,
            });
        }
    }
    lots
}

fn employer_warnings(inp: &ReturnInput, vests: f64) -> Vec<String> {
    let mut out: Vec<String> = inp
        .salary
        .iter()
        .filter(|f| {
            f.gross_salary != 0.0
                && (f.employer_address.is_empty()
                    || f.employer_city.is_empty()
                    || f.employer_state_code.is_empty()
                    || f.employer_pin.is_none_or(|p| p == 0))
        })
        .map(|f| {
            let who = if f.employer_name.is_empty() {
                "An employer"
            } else {
                &f.employer_name
            };
            format!("{who}: enter the employer's address, city, state and PIN")
        })
        .collect();
    let stated = py_sum(inp.salary.iter().map(|f| f.perquisites));
    // Monthly exchange rates differ a little from the employer's vest-date rate.
    if vests != 0.0
        && !inp.salary.is_empty()
        && (vests - stated).abs() > 0.02 * py_max(vests, stated)
    {
        out.push(format!(
            "Shares that vested come to Rs {} in your portfolio but the Form 16 has Rs {} of perquisites. \
             Other perquisites, or shares held back for tax, can explain it; the Form 16 figure is used",
            thousands(vests),
            thousands(stated)
        ));
    }
    out
}

/// Losses brought forward, the department's where its file states them, and the comparison
/// of figures.
fn losses_brought_forward(
    inp: &ReturnInput,
    summary: &TaxSummary,
    detail: InterestDetail,
    warnings: &mut Vec<String>,
) -> Result<(Vec<BroughtForward>, f64, f64, Vec<ComparisonRow>), ItrError> {
    // Opening balances: the summary's closing ones have already been set off.
    let cf = summary
        .carryforward_opening
        .clone()
        .or_else(|| summary.carryforward_balances.clone())
        .unwrap_or_default();
    let cf_stcl = py_sum(cf.stcl.iter().map(|b| b.remaining_inr));
    let cf_ltcl = py_sum(cf.ltcl.iter().map(|b| b.remaining_inr));
    let mut brought_forward = brought_forward_rows(&cf)?;
    let comparison = compare(
        inp,
        whole_rupees(detail.term_deposit_used),
        detail.bond_interest,
        OwnLosses {
            stcl: cf_stcl,
            ltcl: cf_ltcl,
        },
    )?;
    for (key, kind) in [("stcl", LossType::Stcl), ("ltcl", LossType::Ltcl)] {
        if let (true, Some(p)) = (uses_theirs(inp, key), &inp.prefill) {
            let theirs = usable_losses(p, &inp.ay_label)?;
            brought_forward.retain(|r| r.loss_type != kind);
            brought_forward.extend(theirs.into_iter().filter(|x| x.loss_type == kind).map(|x| {
                BroughtForward {
                    loss_type: x.loss_type,
                    ay_label: x.ay_label,
                    amount: x.amount,
                    remaining: x.amount,
                    filing_date: x.filing_date,
                    from_file: true,
                }
            }));
        }
    }
    let remaining = |kind: LossType| {
        py_sum(
            brought_forward
                .iter()
                .filter(|r| r.loss_type == kind)
                .map(|r| r.remaining),
        )
    };
    let (cf_stcl, cf_ltcl) = (remaining(LossType::Stcl), remaining(LossType::Ltcl));
    for row in &comparison {
        if matches!(row.key.as_str(), "stcl" | "ltcl")
            && row.used == row.theirs
            && (row.ours - row.theirs).abs() > 1.0
        {
            warnings.push(format!(
                "{}: the department has Rs {} of losses but your own records have Rs {}. The return \
                 uses the department's figure; you can choose yours in Review",
                row.label,
                thousands(row.theirs),
                thousands(row.ours)
            ));
        }
    }
    Ok((brought_forward, cf_stcl, cf_ltcl, comparison))
}

/// Schedule 112A rounds every lot, so its total can differ from the summed gain by a few
/// rupees; the schedule's figure is the one filed (rule 134).
fn reconcile_112a(
    summary: &TaxSummary,
    gains: &mut PerBucket,
    losses: &mut PerBucket,
    warnings: &mut Vec<String>,
) -> Schedule112A {
    let lots = lots_112a(summary, warnings);
    let schedule = build_schedule_112a(&lots);
    if !lots.is_empty() {
        #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
        let drift = schedule.balance as f64 - (gains[Bucket::Ltcg112a] - losses[Bucket::Ltcg112a]);
        #[allow(clippy::cast_precision_loss)]
        let tolerance = py_max(2.0, lots.len() as f64);
        if drift.abs() > tolerance {
            warnings.push(
                "Schedule 112A total does not tie to the portfolio's 112A LTCG — review the lots"
                    .into(),
            );
        } else if drift > 0.0 {
            gains[Bucket::Ltcg112a] += drift.abs();
        } else if drift < 0.0 {
            losses[Bucket::Ltcg112a] += drift.abs();
        }
    }
    schedule
}

/// The tax, the foreign tax credit on each row, and what the other regime would charge.
fn tax_and_credit(
    inp: &ReturnInput,
    rules: &IncomeTax,
    buckets: &IncomeBuckets,
    warnings: &mut Vec<String>,
) -> (ItrTaxComputation, Vec<ForeignIncomeRow>, RegimeComparison) {
    // The foreign tax credit is capped by the share of the slab tax the foreign dividends
    // attract: the tax is worked out once without it, then with it. Where the cap on the
    // whole liability bites, the allowed figure goes on the row, so Schedules FSI and TR1
    // and Part B-TTI report the same credit.
    let allowed_of = |regime| -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let total = deductions::allowed_for(inp, regime, rules)
            .values()
            .sum::<i64>() as f64;
        total
    };
    let allowed = PerRegime {
        new: allowed_of(Regime::New),
        old: allowed_of(Regime::Old),
    };
    let chapter_via = if inp.regime == Regime::New {
        allowed.new
    } else {
        allowed.old
    };
    let resident = inp.residential_status != ResidentialStatus::Nri;
    let individual = !inp.is_huf();
    let options = TaxOptions {
        chapter_via_inr: chapter_via,
        resident,
        individual,
        ..TaxOptions::default()
    };
    let tax0 = compute_return_tax(
        buckets,
        inp.regime,
        rules.regime(inp.regime),
        &rules.itr_rates,
        options,
    );
    let mut foreign_income = foreign_income_rows(inp, &tax0);
    let requested = py_sum(foreign_income.iter().map(min_relief));
    let tax = if requested == 0.0 {
        tax0
    } else {
        let options = TaxOptions {
            ftc_inr: requested,
            ..options
        };
        compute_return_tax(
            buckets,
            inp.regime,
            rules.regime(inp.regime),
            &rules.itr_rates,
            options,
        )
    };
    if requested != 0.0 && tax.ftc_inr < requested {
        for r in &mut foreign_income {
            r.relief_inr = Some(min_relief(r) * tax.ftc_inr / requested);
        }
    }

    // What the other regime would charge, offered the credit actually allowed.
    #[allow(clippy::cast_precision_loss)]
    let salary_of = |regime| salary_parts(inp, regime, rules).net as f64;
    let regime_comparison = compare_regimes(
        buckets,
        rules,
        allowed,
        Some(PerRegime {
            new: salary_of(Regime::New),
            old: salary_of(Regime::Old),
        }),
        tax.ftc_inr,
        resident,
        individual,
    );
    let forgone = allowed.old - allowed.new;
    if forgone > 0.0 && inp.regime == Regime::New && regime_comparison.better == Regime::Old {
        warnings.push(format!(
            "The new regime forgoes Rs {} of Chapter VI-A deductions: the old regime would cost Rs {} less",
            thousands(forgone),
            thousands(regime_comparison.saving_inr)
        ));
    }
    if inp.regime == Regime::Old {
        warnings.extend(deductions::notes(inp));
    }
    if let Some(unused) = deductions::unused_reported(inp, rules) {
        warnings.push(unused);
    }
    (tax, foreign_income, regime_comparison)
}

/// Interest the portfolio shows that the return may leave out, or count twice.
fn interest_warnings(inp: &ReturnInput, detail: InterestDetail, warnings: &mut Vec<String>) {
    if (inp.ais.is_some() || inp.prefill.is_some())
        && detail.fd_interest - detail.term_deposit_used > 1.0
    {
        warnings.push(format!(
            "Your portfolio shows Rs {} of deposit interest but the return uses Rs {}: check whether a bank \
             left some out of its report to the department",
            thousands(detail.fd_interest),
            thousands(detail.term_deposit_used)
        ));
    }
    for (amount, what) in [
        (detail.epf_interest, "taxable provident fund interest"),
        (detail.bond_interest, "gold bond interest"),
    ] {
        if amount != 0.0 && inp.other_income.other_interest != 0.0 {
            warnings.push(format!(
                "The return includes Rs {} of {what} from your portfolio: take it out of \"other interest\" \
                 if you entered it there too",
                thousands(amount)
            ));
        }
    }
}

/// Which form the return needs.
fn form_for(
    inp: &ReturnInput,
    summary: &TaxSummary,
    total_income: f64,
    gains_losses: (&PerBucket, &PerBucket),
    foreign_assets: bool,
    losses_carried: [f64; 4],
) -> crate::form_selector::FormSelection {
    let ltcg_112a = py_sum(
        summary
            .ltcg
            .assets
            .iter()
            .filter(|a| a.ltcg_exempt_eligible && a.gain > 0.0)
            .map(|a| a.gain),
    );
    select_form(&FormSelectionInput {
        residential_status: inp.residential_status,
        total_income,
        ltcg_112a,
        stcg_111a: gains_losses.0[Bucket::Stcg111a],
        // ITR-1 has no cell for a capital loss, even one fully set off.
        other_capital_gains: gains_losses.0[Bucket::LtcgOther]
            + gains_losses.0[Bucket::StcgSlab]
            + py_sum(Bucket::ALL.iter().map(|b| gains_losses.1[*b])),
        house_property_count: 0,
        has_foreign_assets: foreign_assets,
        has_foreign_income: inp.foreign.dividends != 0.0,
        has_carry_forward_losses: losses_carried.iter().any(|x| *x != 0.0),
        has_unlisted_shares: inp.unlisted_shares,
        has_crypto: false,
        is_director: inp.company_director,
        is_huf: inp.is_huf(),
    })
}

/// Dividends by the form's periods, and what to check about them.
fn dividend_periods(
    inp: &ReturnInput,
    portfolio: &PortfolioFacts,
    dividends: f64,
    foreign_dividends: f64,
    warnings: &mut Vec<String>,
) -> IndexMap<&'static str, i64> {
    let received = &portfolio.dividends;
    let none = Dict::new();
    #[allow(clippy::cast_possible_truncation)] // whole rupees within ±1e15
    let dividend_total = (dividends + foreign_dividends) as i64;
    let dividend_periods = split_dividends(
        dividend_total,
        &inp.other_income.dividend_quarters,
        if foreign_dividends == 0.0 {
            received
        } else {
            &none
        },
    );
    if dividends + foreign_dividends != 0.0 && dividend_periods.is_empty() {
        warnings
            .push("Enter when the dividends were received: the form splits them by period".into());
    }
    let received_total = py_sum(received.values().copied());
    if received_total >= 1.0 && dividends == 0.0 {
        warnings.push(format!(
            "Your portfolio shows Rs {} of dividends but the return declares none",
            thousands(received_total)
        ));
    }
    dividend_periods
}

/// The year-end assets the tracker and the Family page know, and whether Schedule AL is owed.
fn assets_and_liabilities(
    inp: &ReturnInput,
    rules: &IncomeTax,
    portfolio: &PortfolioFacts,
    total_income: f64,
    warnings: &mut Vec<String>,
    blockers: &mut Vec<String>,
) -> (Found, bool) {
    let found_assets = al::with_state(&portfolio.assets.clone().unwrap_or_default(), &inp.address);
    let needs_al = al::required(rules, total_income);
    if needs_al {
        blockers.extend(al::problems(inp));
        warnings.extend(al::notes(inp, &found_assets, &portfolio.asset_notes));
    }
    (found_assets, needs_al)
}

/// Puts the return together: every figure the forms need, with what to check and what blocks
/// filing.
#[allow(clippy::too_many_lines)] // one step a line, then the draft's fields
pub fn assemble_draft(
    inp: &ReturnInput,
    summary: &TaxSummary,
    foreign_holdings: &[ForeignHolding],
    portfolio: &PortfolioFacts,
    fx: &FxRates,
) -> Result<ReturnDraft, ItrError> {
    let rules = rules_for(&inp.fy_label)?;
    let fy_start = inp.fy_start().ok_or_else(|| {
        ItrError::Refused(format!("Invalid year label {}", quoted(&inp.fy_label)))
    })?;
    let mut warnings: Vec<String> = Vec::new();
    let mut blockers: Vec<String> = Vec::new();
    // Only an ordinary resident owes Schedule FA.
    let holdings: Vec<ForeignHolding> = if inp.residential_status == ResidentialStatus::Res {
        foreign_holdings.to_vec()
    } else {
        Vec::new()
    };

    let (interest, detail) = other_interest_total(inp, summary);
    let salary = whole_rupees(taxable_salary(inp, rules));
    let interest = whole_rupees(interest);
    let dividends = whole_rupees(inp.other_income.dividends);
    let foreign_dividends = whole_rupees(inp.foreign.dividends);

    warnings.extend(salary_warnings(inp, portfolio.vests));

    let dividend_periods =
        dividend_periods(inp, portfolio, dividends, foreign_dividends, &mut warnings);

    let (mut gains, mut losses, sales) = bucket_gains(summary, &mut warnings);
    let (brought_forward, cf_stcl, cf_ltcl, comparison) =
        losses_brought_forward(inp, summary, detail, &mut warnings)?;
    let schedule = reconcile_112a(summary, &mut gains, &mut losses, &mut warnings);

    let setoff = apply_setoff(
        &gains,
        &losses,
        whole_rupees(cf_stcl),
        whole_rupees(cf_ltcl),
    );
    let after = setoff.after;
    let buckets = IncomeBuckets {
        salary,
        other_interest: interest,
        dividends,
        foreign_dividends,
        stcg_slab: after[Bucket::StcgSlab],
        stcg_111a: after[Bucket::Stcg111a],
        ltcg_112a: after[Bucket::Ltcg112a],
        ltcg_other_12_5: after[Bucket::LtcgOther],
    };

    let (tax, foreign_income, regime_comparison) =
        tax_and_credit(inp, rules, &buckets, &mut warnings);

    let normal_income = salary + interest + dividends + foreign_dividends;
    let total_income = normal_income
        + (after[Bucket::Stcg111a] + after[Bucket::StcgSlab])
        + (after[Bucket::Ltcg112a] + after[Bucket::LtcgOther]);
    let foreign_assets =
        foreign_asset_rows(inp, summary, &holdings, fx, &mut warnings, &mut blockers)?;
    let foreign_accounts = foreign_account_rows(inp, &mut blockers)?;
    blockers.extend(taxes_paid::problems(inp));
    warnings.extend(taxes_paid::undeclared_income(
        inp,
        interest,
        dividends + foreign_dividends,
    ));
    interest_warnings(inp, detail, &mut warnings);
    let (found_assets, needs_al) = assets_and_liabilities(
        inp,
        rules,
        portfolio,
        tax.total_income,
        &mut warnings,
        &mut blockers,
    );
    warnings.extend(identity::notes(inp));
    warnings.extend(blockers.iter().cloned());
    let sel = form_for(
        inp,
        summary,
        total_income,
        (&gains, &losses),
        !foreign_assets.is_empty() || !holdings.is_empty() || !foreign_accounts.is_empty(),
        [cf_stcl, cf_ltcl, setoff.unused_stcl, setoff.unused_ltcl],
    );
    let basic_pay = deductions::basic_pay_problems(inp);
    warnings.extend(basic_pay.iter().cloned());
    if sel.form == "ITR2" {
        // ITR-1 has no cell for it.
        blockers.extend(basic_pay);
    }
    let gain_periods = gain_periods(summary, &buckets, fy_start, &mut warnings)?;

    Ok(ReturnDraft {
        member_id: inp.member_id,
        fy_label: inp.fy_label.clone(),
        ay_label: inp.ay_label.clone(),
        form: sel.form,
        form_reasons: sel.reasons,
        salary_taxable: salary,
        buckets,
        gross: Gross {
            gains,
            stcg_loss: losses[Bucket::Stcg111a] + losses[Bucket::StcgSlab],
            ltcg_loss: losses[Bucket::Ltcg112a] + losses[Bucket::LtcgOther],
            net: setoff.net,
            sales,
        },
        tax,
        schedule_112a: schedule,
        setoff,
        carryforward: CarryForward {
            brought_forward,
            created_stcl: setoff.unused_stcl,
            created_ltcl: setoff.unused_ltcl,
        },
        foreign_assets,
        foreign_accounts,
        foreign_income,
        regime_comparison,
        foreign_holdings: holdings,
        dividend_periods,
        gain_periods,
        provident_fund_interest: detail.epf_interest,
        bond_interest: detail.bond_interest,
        portfolio_assets: found_assets,
        needs_assets_liabilities: needs_al,
        warnings,
        comparison,
        blockers,
    })
}

shown_in_debug! {
    ReturnDraft { fy_label, form, salary_taxable, tax }
    SummaryAsset { asset_type, gain }
    PortfolioFacts { vests }
}
