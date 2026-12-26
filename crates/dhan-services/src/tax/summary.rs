//! The tax page: a year's gains and income, the losses set off and carried, the estimate,
//! the gains not yet booked and what could be sold to save tax. Ported from
//! `app/services/tax_service.py`.

use std::collections::HashMap;

use dhan_domain::{AssetClass, AssetType, Fy, py_round, py_sum};
use dhan_engine::{
    Bucket, HarvestLot, LossSale, PerBucket, ProfitSale, apply_setoff, bucket_for,
    build_lots_sells, loss_opportunities, lot_unrealised, match_lots, next_advance_tax_date,
    profit_opportunities,
};
use dhan_itr::{TaxEstimate, YearIncome, estimate_tax};
use dhan_ports::{LossCarryforward, LossType, Portfolio, Stored, TaxPayment};
use dhan_rules::{ItrRates, Regime};
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::Serialize;

use super::gains::{TaxGains, gains_of};
use super::other_income::{IncomeLine, UNSPLIT};
use crate::returns::{Context, Holding, rupees};

/// Kinds whose figures are interest, never capital gains.
fn is_interest_type(t: AssetType) -> bool {
    matches!(t, AssetType::Fd | AssetType::Rd | AssetType::Epf)
}

/// Kinds bought in lots.
pub fn is_lot_type(t: AssetType) -> bool {
    matches!(
        t,
        AssetType::StockIn
            | AssetType::StockUs
            | AssetType::Mf
            | AssetType::Gold
            | AssetType::Sgb
            | AssetType::Rsu
            | AssetType::Nps
    )
}

const STCG_111A_PCT: f64 = 20.0;
const LTCG_PCT: f64 = 12.5;
pub const LTCG_112A_EXEMPTION_INR: f64 = 125_000.0;
const LTCG_NEAR_THRESHOLD: f64 = 125_000.0;
const LTCG_NEAR_PCT: f64 = 0.10;

/// A loss brought forward from an earlier year.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CarriedLoss {
    pub fy_label: String,
    pub amount_inr: f64,
    pub remaining_inr: f64,
    pub expires_fy_label: String,
    pub date_of_filing: Option<String>,
}

/// Dividends of one holding in the year.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dividend {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub amount_inr: f64,
}

/// What a member's holdings (everyone's, with `None`) brought in one year.
#[derive(Clone, Debug)]
pub struct YearFacts {
    pub results: Vec<TaxGains>,
    pub identifiers: HashMap<i64, Option<String>>,
    pub dividends: Vec<Dividend>,
    /// Losses of earlier years, oldest first; the ITR applies them itself.
    pub stcl: Vec<CarriedLoss>,
    pub ltcl: Vec<CarriedLoss>,
}

/// Python's sum of an empty generator is 0; of anything else, the float sum.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    py_sum(values)
}

fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn max0(x: f64) -> f64 {
    if x > 0.0 { x } else { 0.0 }
}

impl YearFacts {
    /// Holdings with interest, and how much. An SGB can have gains as well.
    pub fn interest_paid(&self) -> Vec<(&TaxGains, f64)> {
        self.results
            .iter()
            .map(|r| {
                (
                    r,
                    if is_interest_type(r.asset_type) {
                        r.st_gain
                    } else {
                        r.interest
                    },
                )
            })
            .filter(|(_, amount)| *amount > 0.0)
            .collect()
    }

    pub fn interest(&self) -> f64 {
        sum(self.interest_paid().into_iter().map(|(_, a)| a))
    }

    /// All of the year's income; a typed total's remainder counts as salary.
    pub fn income(&self, lines: &[IncomeLine]) -> YearIncome {
        let given = |kind: &str| {
            lines
                .iter()
                .rev() // Python's dict keeps the last line of a kind
                .find(|l| l.kind == kind)
                .map_or(0.0, |l| l.taxable_inr)
        };
        let (gains, losses) = buckets(&capital_gains_only(&self.results));
        let mut slab = IndexMap::new();
        slab.insert("rent".to_owned(), given("RENT"));
        slab.insert("other".to_owned(), given("OTHER"));
        slab.insert("interest".to_owned(), max0(self.interest()));
        slab.insert(
            "dividends".to_owned(),
            sum(self.dividends.iter().map(|d| d.amount_inr)),
        );
        YearIncome {
            salary: given("SALARY") + given(UNSPLIT),
            slab,
            gains,
            losses,
            cf_stcl: sum(self.stcl.iter().map(|c| c.remaining_inr)),
            cf_ltcl: sum(self.ltcl.iter().map(|c| c.remaining_inr)),
        }
    }

    /// Interest, dividends and gains after losses.
    pub fn tracked(&self) -> f64 {
        let y = self.income(&[]);
        let set_off = apply_setoff(&y.gains, &y.losses, y.cf_stcl, y.cf_ltcl);
        sum(y
            .slab
            .values()
            .copied()
            .chain(Bucket::ALL.iter().map(|b| set_off.after[*b])))
    }
}

/// Gains of holdings that are capital gains and booked something.
fn capital_gains_only(results: &[TaxGains]) -> Vec<&TaxGains> {
    results
        .iter()
        .filter(|r| {
            !is_interest_type(r.asset_type)
                && (r.st_gain != 0.0
                    || r.lt_gain != 0.0
                    || r.st_sale_value.is_some_and(|v| v != 0.0)
                    || r.lt_sale_value.is_some_and(|v| v != 0.0))
        })
        .collect()
}

fn halves(r: &TaxGains) -> [(f64, bool, bool); 2] {
    [
        (r.st_gain, true, r.has_slab),
        (r.lt_gain, false, r.ltcg_slab),
    ]
}

/// (Gains, losses) per rate bucket.
fn buckets(results: &[&TaxGains]) -> (PerBucket, PerBucket) {
    let (mut gains, mut losses) = (PerBucket::default(), PerBucket::default());
    for r in results {
        for (gain, short, slab) in halves(r) {
            let b = bucket_for(short, slab, r.ltcg_exempt_eligible);
            if gain >= 0.0 {
                gains[b] += gain.abs();
            } else {
                losses[b] += gain.abs();
            }
        }
    }
    (gains, losses)
}

/// Everything a year's figures are worked out from, read once.
#[derive(Clone, Debug)]
pub struct Records {
    pub portfolio: Portfolio,
    pub losses: Vec<Stored<LossCarryforward>>,
}

/// The year's gains per holding of these members (all with `None`), and their dividends and
/// carried losses.
pub fn year_facts(r: &Records, cx: &Context<'_>, member_id: Option<i64>, fy: Fy) -> YearFacts {
    let ids = member_id.filter(|m| *m != 0).map(|m| vec![m]);
    let p = &r.portfolio;
    let mut results = Vec::new();
    let mut identifiers = HashMap::new();
    let mut dividends = Vec::new();
    for asset in p.holdings(None, ids.as_deref()) {
        if asset.asset_type != AssetType::Ppf {
            identifiers.insert(asset.id, asset.identifier.clone());
            // A holding whose gains cannot be worked out is left out, as Python leaves it.
            if let Ok(Some(g)) = gains_of(&Holding::of(p, asset), p, cx, fy) {
                results.push(g);
            }
        }
        if is_lot_type(asset.asset_type) {
            let paise: i64 = p
                .txns_of(asset.id)
                .iter()
                .filter(|t| t.kind == dhan_domain::TxnType::Dividend && fy.contains(t.date))
                .map(|t| t.amount.0)
                .fold(0_i64, i64::saturating_add);
            #[allow(clippy::cast_precision_loss)] // paise far below 2^53
            let amount = paise as f64 / 100.0;
            if amount > 0.0 {
                dividends.push(Dividend {
                    asset_id: asset.id,
                    asset_name: asset.name.clone(),
                    asset_type: asset.asset_type,
                    amount_inr: amount,
                });
            }
        }
    }
    dividends.sort_by(|a, b| {
        b.amount_inr
            .partial_cmp(&a.amount_inr)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let (stcl, ltcl) = carried(r, member_id, fy);
    YearFacts {
        results,
        identifiers,
        dividends,
        stcl,
        ltcl,
    }
}

/// Losses brought forward into `fy`: of earlier years, not yet expired; oldest first.
fn carried(r: &Records, member_id: Option<i64>, fy: Fy) -> (Vec<CarriedLoss>, Vec<CarriedLoss>) {
    let (mut stcl, mut ltcl) = (Vec::new(), Vec::new());
    let Some(member_id) = member_id else {
        return (stcl, ltcl);
    };
    let label = fy.label();
    for l in r.losses.iter().filter(|l| l.member_id == member_id) {
        if l.fy_label >= label || l.expires_fy_label < label {
            continue;
        }
        let row = CarriedLoss {
            fy_label: l.fy_label.clone(),
            amount_inr: l.amount_inr,
            remaining_inr: l.remaining_inr,
            expires_fy_label: l.expires_fy_label.clone(),
            date_of_filing: l.date_of_filing.clone(),
        };
        match l.loss_type {
            LossType::Stcl => stcl.push(row),
            LossType::Ltcl => ltcl.push(row),
        }
    }
    stcl.sort_by(|a, b| a.fy_label.cmp(&b.fy_label));
    ltcl.sort_by(|a, b| a.fy_label.cmp(&b.fy_label));
    (stcl, ltcl)
}

/// The estimate under the year's new-regime rules.
///
/// # Errors
/// When the year has no rules.
pub fn estimate(
    cx: &Context<'_>,
    income: &YearIncome,
    fy: Fy,
    individual: bool,
) -> Result<TaxEstimate, String> {
    let rules = cx
        .rules
        .year(fy)
        .and_then(|y| y.income_tax())
        .map_err(|_| format!("No tax rate config for FY {}", fy.label()))?;
    let rates: ItrRates = rules.itr_rates;
    Ok(estimate_tax(
        income,
        rules.regime(Regime::New),
        &rates,
        individual,
    ))
}

/// Takes carried losses of one kind against gains, oldest first. (Absorbed, gains left.)
fn absorb(carried: &mut [CarriedLoss], gains: f64) -> (f64, f64) {
    if gains <= 0.0 {
        return (0.0, gains);
    }
    let (mut absorbed, mut remaining) = (0.0, gains);
    for cf in carried {
        if remaining <= 0.0 {
            break;
        }
        let take = py_min(cf.remaining_inr, remaining);
        cf.remaining_inr -= take;
        absorbed += take;
        remaining -= take;
    }
    (absorbed, remaining)
}

/// A holding's short- or long-term gain in the year.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GainRow {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub gain: f64,
    pub sale_value: Option<f64>,
    pub dated: Vec<(Date, f64)>,
    pub is_slab: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ltcg_exempt_eligible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ltcg_lots: Option<Vec<LtcgLotRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isin: Option<Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LtcgLotRow {
    pub buy_date: Date,
    pub sell_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub sell_price_per_unit: f64,
    pub jan31_2018_price: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GainTotals {
    pub total_gain: f64,
    pub net_gain_after_setoff: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ltcg_exemption_used: Option<f64>,
    pub assets: Vec<GainRow>,
}

/// Interest of a holding: in the interest section, and behind the estimate's row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InterestRow {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub interest: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InterestTotals {
    pub total_interest: f64,
    pub assets: Vec<InterestRow>,
}

/// A holding behind a row of the estimate.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Behind {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub amount_inr: f64,
}

/// One kind of income in the estimate: its amount, what is taxable and the tax on it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EstimateRow {
    pub key: String,
    pub rate_pct: f64,
    pub is_slab: bool,
    pub amount_inr: f64,
    pub taxable_inr: f64,
    pub tax_inr: f64,
    pub holdings: Vec<Behind>,
}

/// A payment as the page shows it, in rupees.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaymentRow {
    pub id: i64,
    pub kind: String,
    pub description: Option<String>,
    pub paid_on: Option<Date>,
    pub reference: Option<String>,
    pub amount_inr: f64,
}

impl From<&Stored<TaxPayment>> for PaymentRow {
    fn from(p: &Stored<TaxPayment>) -> PaymentRow {
        PaymentRow {
            id: p.id,
            kind: p.kind.clone(),
            description: p.description.clone(),
            paid_on: p.paid_on,
            reference: p.reference.clone(),
            amount_inr: rupees(p.amount),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Estimate {
    pub rows: Vec<EstimateRow>,
    pub rebate_inr: f64,
    pub exemption_used_inr: f64,
    pub total_tax_inr: f64,
    pub payments: Vec<PaymentRow>,
    pub paid_inr: f64,
    /// Negative when more was paid than is due.
    pub still_to_pay_inr: f64,
    pub advance_tax_applies: bool,
    pub next_advance_tax_date: Option<Date>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SetOffSummary {
    pub stcl_applied: f64,
    pub ltcl_applied: f64,
    pub stcl_carryforward_remaining: f64,
    pub ltcl_carryforward_remaining: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Balances<T> {
    pub stcl: Vec<T>,
    pub ltcl: Vec<T>,
}

/// What is left of a carried loss after this year's set-off.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Balance {
    pub fy_label: String,
    pub remaining_inr: f64,
    pub expires_fy_label: String,
    pub date_of_filing: Option<String>,
}

fn left_over(rows: Vec<CarriedLoss>) -> Vec<Balance> {
    rows.into_iter()
        .filter(|c| c.remaining_inr > 0.0)
        .map(|c| Balance {
            fy_label: c.fy_label,
            remaining_inr: c.remaining_inr,
            expires_fy_label: c.expires_fy_label,
            date_of_filing: c.date_of_filing,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OtherIncome {
    pub lines: Vec<IncomeLine>,
    /// Typed for this very year, before any deduction.
    pub entered: Option<IndexMap<String, f64>>,
}

/// The tax page of a year.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaxSummary {
    pub fy: String,
    pub member_id: Option<i64>,
    pub total_income_inr: f64,
    pub tracked_income_inr: f64,
    pub other_income: OtherIncome,
    pub stcg: GainTotals,
    pub ltcg: GainTotals,
    pub interest: InterestTotals,
    pub estimate: Estimate,
    pub total_tax: f64,
    pub setoff_summary: SetOffSummary,
    pub carryforward_balances: Balances<Balance>,
    pub carryforward_opening: Balances<CarriedLoss>,
    /// This year's losses not set off, to record as carried forward (short, long term).
    #[serde(skip)]
    pub new_losses: (f64, f64),
}

/// What only the member's own records give: other income, payments, the typed figures.
#[derive(Clone, Debug, Default)]
pub struct MemberYear {
    pub lines: Vec<IncomeLine>,
    pub entered: Option<IndexMap<String, f64>>,
    pub payments: Vec<PaymentRow>,
    pub individual: bool,
}

fn gain_rows(results: &[&TaxGains], income: &YearIncome, est: &TaxEstimate) -> Vec<EstimateRow> {
    let mut behind: Vec<(Bucket, Vec<Behind>)> =
        Bucket::ALL.iter().map(|b| (*b, Vec::new())).collect();
    for r in results {
        for (gain, short, slab) in halves(r) {
            if gain == 0.0 {
                continue;
            }
            let b = bucket_for(short, slab, r.ltcg_exempt_eligible);
            let rows = &mut behind
                .iter_mut()
                .find(|x| x.0 == b)
                .expect("every bucket")
                .1;
            match rows.iter_mut().find(|h| h.asset_id == r.asset_id) {
                Some(h) => h.amount_inr += gain,
                None => rows.push(Behind {
                    asset_id: r.asset_id,
                    asset_name: r.asset_name.clone(),
                    asset_type: r.asset_type,
                    amount_inr: 0.0 + gain,
                }),
            }
        }
    }
    behind
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(b, mut rows)| {
            rows.sort_by(|x, y| {
                y.amount_inr
                    .partial_cmp(&x.amount_inr)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let key = b.as_str();
            EstimateRow {
                key: key.into(),
                rate_pct: match b {
                    Bucket::Stcg111a => STCG_111A_PCT,
                    Bucket::StcgSlab => est.slab_pct,
                    Bucket::Ltcg112a | Bucket::LtcgOther => LTCG_PCT,
                },
                is_slab: b == Bucket::StcgSlab,
                amount_inr: income.gains[b] - income.losses[b],
                taxable_inr: est.taxable.get(key).copied().unwrap_or(0.0),
                tax_inr: est.tax.get(key).copied().unwrap_or(0.0),
                holdings: rows,
            }
        })
        .collect()
}

fn gain_row(r: &TaxGains, short: bool, facts: &YearFacts) -> GainRow {
    GainRow {
        asset_id: r.asset_id,
        asset_name: r.asset_name.clone(),
        asset_type: r.asset_type,
        gain: if short { r.st_gain } else { r.lt_gain },
        sale_value: if short {
            r.st_sale_value
        } else {
            r.lt_sale_value
        },
        dated: if short {
            r.st_dated.clone()
        } else {
            r.lt_dated.clone()
        },
        is_slab: if short { r.has_slab } else { r.ltcg_slab },
        ltcg_exempt_eligible: (!short).then_some(r.ltcg_exempt_eligible),
        ltcg_lots: (!short).then(|| {
            r.ltcg_lots
                .iter()
                .map(|l| LtcgLotRow {
                    buy_date: l.buy_date,
                    sell_date: l.sell_date,
                    units: l.units,
                    buy_price_per_unit: l.buy_price_per_unit,
                    sell_price_per_unit: l.sell_price_per_unit,
                    jan31_2018_price: None,
                })
                .collect()
        }),
        isin: (!short).then(|| {
            facts
                .identifiers
                .get(&r.asset_id)
                .cloned()
                .unwrap_or(Some(String::new()))
        }),
    }
}

/// The year's tax page. `today` decides whether the next advance-tax date is shown.
///
/// # Errors
/// When the year has no tax rules.
#[allow(clippy::too_many_lines)] // one page, as Python builds it
pub fn summary(
    facts: &YearFacts,
    member: MemberYear,
    cx: &Context<'_>,
    member_id: Option<i64>,
    fy: Fy,
) -> Result<TaxSummary, String> {
    let opening = Balances {
        stcl: facts
            .stcl
            .iter()
            .filter(|c| c.remaining_inr > 0.0)
            .cloned()
            .collect(),
        ltcl: facts
            .ltcl
            .iter()
            .filter(|c| c.remaining_inr > 0.0)
            .cloned()
            .collect(),
    };
    let income = facts.income(&member.lines);
    let tracked = facts.tracked();
    let est = estimate(cx, &income, fy, member.individual)?;
    let (mut stcl, mut ltcl) = (facts.stcl.clone(), facts.ltcl.clone());
    let cg = capital_gains_only(&facts.results);
    let total_st = sum(cg.iter().map(|r| r.st_gain));
    let total_lt = sum(cg.iter().map(|r| r.lt_gain));

    // This year's losses against this year's gains, then the losses brought forward.
    let st_loss = -py_min(0.0, total_st);
    let lt_loss = -py_min(0.0, total_lt);
    let stcg = max0(total_st);
    let ltcg = max0(total_lt);
    let stcl_on_stcg = py_min(st_loss, stcg);
    let stcg_after_stcl = stcg - stcl_on_stcg;
    let mut stcl_left = st_loss - stcl_on_stcg;
    let stcl_on_ltcg = py_min(stcl_left, ltcg);
    let ltcg_after_stcl = ltcg - stcl_on_ltcg;
    stcl_left -= stcl_on_ltcg;
    let ltcl_on_ltcg = py_min(lt_loss, ltcg_after_stcl);
    let ltcg_after_ltcl = ltcg_after_stcl - ltcl_on_ltcg;
    let ltcl_left = lt_loss - ltcl_on_ltcg;
    let (_, stcg_final) = absorb(&mut stcl, stcg_after_stcl);
    let (_, ltcg_final) = absorb(&mut ltcl, ltcg_after_ltcl);
    let (_, ltcg_final) = absorb(&mut stcl, ltcg_final);

    let stcg_assets: Vec<GainRow> = cg
        .iter()
        .filter(|r| r.st_gain != 0.0 || r.st_sale_value.is_some_and(|v| v != 0.0))
        .map(|r| gain_row(r, true, facts))
        .collect();
    let ltcg_assets: Vec<GainRow> = cg
        .iter()
        .filter(|r| r.lt_gain != 0.0 || r.lt_sale_value.is_some_and(|v| v != 0.0))
        .map(|r| gain_row(r, false, facts))
        .collect();
    let interest_assets: Vec<InterestRow> = facts
        .interest_paid()
        .into_iter()
        .map(|(r, amount)| InterestRow {
            asset_id: r.asset_id,
            asset_name: r.asset_name.clone(),
            asset_type: r.asset_type,
            interest: amount,
        })
        .collect();
    let mut rows = gain_rows(&cg, &income, &est);
    for (key, amount) in &income.slab {
        if *amount <= 0.0 {
            continue;
        }
        let holdings = match key.as_str() {
            "interest" => interest_assets
                .iter()
                .map(|a| Behind {
                    asset_id: a.asset_id,
                    asset_name: a.asset_name.clone(),
                    asset_type: a.asset_type,
                    amount_inr: a.interest,
                })
                .collect(),
            "dividends" => facts
                .dividends
                .iter()
                .map(|d| Behind {
                    asset_id: d.asset_id,
                    asset_name: d.asset_name.clone(),
                    asset_type: d.asset_type,
                    amount_inr: d.amount_inr,
                })
                .collect(),
            _ => Vec::new(),
        };
        rows.push(EstimateRow {
            key: key.clone(),
            rate_pct: est.slab_pct,
            is_slab: true,
            amount_inr: *amount,
            taxable_inr: est.taxable.get(key).copied().unwrap_or(0.0),
            tax_inr: est.tax.get(key).copied().unwrap_or(0.0),
            holdings,
        });
    }
    let paid = py_round(sum(member.payments.iter().map(|p| p.amount_inr)), 2);
    let deducted = sum(member
        .payments
        .iter()
        .filter(|p| p.kind == "TDS" || p.kind == "TCS")
        .map(|p| p.amount_inr));
    let next = (Fy::containing(cx.today).ok() == Some(fy))
        .then(|| next_advance_tax_date(cx.today))
        .flatten();
    let total_tax = est.total;
    Ok(TaxSummary {
        fy: fy.label(),
        member_id,
        total_income_inr: py_round(est.total_income, 2),
        tracked_income_inr: py_round(tracked, 2),
        other_income: OtherIncome {
            lines: member.lines,
            entered: member.entered,
        },
        stcg: GainTotals {
            total_gain: total_st,
            net_gain_after_setoff: stcg_final,
            ltcg_exemption_used: None,
            assets: stcg_assets,
        },
        ltcg: GainTotals {
            total_gain: total_lt,
            net_gain_after_setoff: ltcg_final,
            ltcg_exemption_used: Some(est.exemption_used),
            assets: ltcg_assets,
        },
        interest: InterestTotals {
            total_interest: facts.interest(),
            assets: interest_assets,
        },
        estimate: Estimate {
            rows,
            rebate_inr: py_round(est.rebate, 2),
            exemption_used_inr: est.exemption_used,
            total_tax_inr: py_round(total_tax, 2),
            payments: member.payments,
            paid_inr: paid,
            still_to_pay_inr: py_round(total_tax - paid, 2),
            advance_tax_applies: total_tax - deducted >= dhan_itr::ADVANCE_TAX_FROM_INR,
            next_advance_tax_date: next,
        },
        total_tax,
        setoff_summary: SetOffSummary {
            stcl_applied: stcl_on_stcg + stcl_on_ltcg,
            ltcl_applied: ltcl_on_ltcg,
            stcl_carryforward_remaining: stcl_left,
            ltcl_carryforward_remaining: ltcl_left,
        },
        carryforward_balances: Balances {
            stcl: left_over(stcl),
            ltcl: left_over(ltcl),
        },
        carryforward_opening: opening,
        new_losses: (stcl_left, ltcl_left),
    })
}

/// An open lot of a holding, with its tax treatment and its gain at today's price.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[allow(clippy::struct_excessive_bools)] // the tax questions, one flag each
pub struct UnrealisedLot {
    pub lot_id: String,
    pub buy_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub buy_amount_inr: f64,
    pub ltcg_exempt_eligible: bool,
    pub stcg_slab: bool,
    pub ltcg_slab: bool,
    pub current_value: Option<f64>,
    pub unrealised_gain: Option<f64>,
    pub holding_days: i64,
    pub is_short_term: bool,
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub near_ltcg_threshold: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnrealisedTotals {
    pub total_st_unrealised: f64,
    pub total_lt_unrealised: f64,
    pub total_unrealised: f64,
    pub near_threshold_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Unrealised {
    pub lots: Vec<UnrealisedLot>,
    pub totals: UnrealisedTotals,
}

/// The open lots of one holding, each term and treatment by this year's rules for its
/// purchase date.
fn holding_lots(h: &Holding<'_>, cx: &Context<'_>) -> Option<Vec<UnrealisedLot>> {
    let asset = &**h.asset;
    let fy = Fy::containing(cx.today).ok()?;
    let year = cx.rules.year(fy).ok()?;
    let rule_for = |bought: Option<Date>| {
        year.capital_gains(
            &dhan_rules::Holding {
                asset_type: asset.asset_type,
                class: Some(asset.asset_class.into()),
                isin: asset.identifier.as_deref(),
                bought,
            },
            cx.schemes,
        )
    };
    let stcg_days = rule_for(None).ok()?.stcg_days;
    let (lots, sells) = build_lots_sells(h.txns.iter().map(|t| &**t)).ok()?;
    let matched = match_lots(&lots, &sells, stcg_days);
    let mut sold: HashMap<&str, f64> = HashMap::new();
    for m in &matched {
        *sold.entry(m.lot_id.as_str()).or_insert(0.0) += m.units_sold;
    }
    let price = h.price.map(|p| rupees(p.price));
    let mut out = Vec::new();
    for lot in &lots {
        let remaining = lot.units - sold.get(lot.lot_id.as_str()).copied().unwrap_or(0.0);
        if remaining <= 1e-6 {
            continue;
        }
        let rule = rule_for(Some(lot.buy_date)).ok()?;
        let (current_value, gain, holding_days, short) = if let Some(p) = price {
            let u = lot_unrealised(lot, p, rule.stcg_days, cx.today);
            let scale = if lot.units == 0.0 {
                0.0
            } else {
                remaining / lot.units
            };
            (
                Some(p * remaining),
                Some(u.unrealised_gain * scale),
                u.holding_days,
                u.is_short_term,
            )
        } else {
            let held = i64::from((cx.today - lot.buy_date).get_days());
            (None, None, held, held < i64::from(rule.stcg_days))
        };
        out.push(UnrealisedLot {
            lot_id: lot.lot_id.clone(),
            buy_date: lot.buy_date,
            units: remaining,
            buy_price_per_unit: lot.buy_price_per_unit,
            buy_amount_inr: lot.buy_amount,
            ltcg_exempt_eligible: rule.ltcg_exempt_eligible,
            stcg_slab: rule.stcg_rate_pct.is_none(),
            ltcg_slab: rule.ltcg_rate_pct.is_none(),
            current_value,
            unrealised_gain: gain,
            holding_days,
            is_short_term: short,
            asset_id: asset.id,
            asset_name: asset.name.clone(),
            asset_type: asset.asset_type,
            asset_class: asset.asset_class,
            near_ltcg_threshold: false,
        });
    }
    Some(out)
}

/// The open lots of the open holdings bought in lots, and their unrealised gains.
pub fn unrealised(p: &Portfolio, cx: &Context<'_>, member_id: Option<i64>) -> Unrealised {
    let ids = member_id.filter(|m| *m != 0).map(|m| vec![m]);
    let mut lots = Vec::new();
    for asset in p.holdings(Some(true), ids.as_deref()) {
        if !is_lot_type(asset.asset_type) {
            continue;
        }
        // A holding whose lots cannot be built is left out, as Python leaves it.
        if let Some(rows) = holding_lots(&Holding::of(p, asset), cx) {
            lots.extend(rows);
        }
    }
    let (mut st, mut lt) = (0.0, 0.0);
    for lot in &mut lots {
        let gain = lot.unrealised_gain.unwrap_or(0.0);
        lot.near_ltcg_threshold = !lot.is_short_term
            && 0.0 < gain
            && gain <= LTCG_NEAR_THRESHOLD
            && matches!(lot.asset_type, AssetType::StockIn | AssetType::Mf)
            && (LTCG_NEAR_THRESHOLD - gain) <= LTCG_NEAR_THRESHOLD * LTCG_NEAR_PCT;
        if lot.is_short_term {
            st += gain;
        } else {
            lt += gain;
        }
    }
    Unrealised {
        totals: UnrealisedTotals {
            total_st_unrealised: st,
            total_lt_unrealised: lt,
            total_unrealised: st + lt,
            near_threshold_count: lots.iter().filter(|l| l.near_ltcg_threshold).count(),
        },
        lots,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LossTotals {
    pub loss: f64,
    pub tax_saved: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProfitPlan {
    pub exemption_limit: f64,
    pub exemption_used: f64,
    pub exemption_remaining: f64,
    pub opportunities: Vec<ProfitSale>,
}

/// What can still be sold this year to save tax: losses to set off, and long-term equity
/// gains that fit in the unused 112A exemption.
#[derive(Clone, Debug, PartialEq)]
pub struct Harvest {
    pub fy: String,
    pub opportunities: Vec<LossSale>,
    pub loss_totals: LossTotals,
    pub profit: ProfitPlan,
}

impl Harvest {
    /// As the Python app answers it.
    pub fn to_json(&self) -> serde_json::Value {
        fn sale(s: &dhan_engine::Sale) -> serde_json::Map<String, serde_json::Value> {
            let serde_json::Value::Object(o) = serde_json::json!({
                "asset_id": s.asset_id, "asset_name": s.asset_name, "asset_type": s.asset_type,
                "asset_class": s.asset_class, "units_to_sell": s.units_to_sell,
                "sale_value": s.sale_value,
            }) else {
                unreachable!("an object")
            };
            o
        }
        let loss = |r: &LossSale| {
            let mut o = sale(&r.sale);
            o.insert("unrealised_loss".into(), r.unrealised_loss.into());
            o.insert("st_loss".into(), r.st_loss.into());
            o.insert("lt_loss".into(), r.lt_loss.into());
            o.insert("tax_saved".into(), r.tax_saved.into());
            serde_json::Value::Object(o)
        };
        let profit = |r: &ProfitSale| {
            let mut o = sale(&r.sale);
            o.insert("gain".into(), r.gain.into());
            o.insert("tax_saved".into(), r.tax_saved.into());
            serde_json::Value::Object(o)
        };
        serde_json::json!({
            "fy": self.fy,
            "opportunities": self.opportunities.iter().map(loss).collect::<Vec<_>>(),
            "loss_totals": {"loss": self.loss_totals.loss, "tax_saved": self.loss_totals.tax_saved},
            "profit": {
                "exemption_limit": self.profit.exemption_limit,
                "exemption_used": self.profit.exemption_used,
                "exemption_remaining": self.profit.exemption_remaining,
                "opportunities": self.profit.opportunities.iter().map(profit).collect::<Vec<_>>(),
            },
        })
    }
}

/// # Errors
/// When this year has no tax rules.
pub fn harvest(
    income: &YearIncome,
    lots: &[UnrealisedLot],
    cx: &Context<'_>,
    individual: bool,
) -> Result<Harvest, String> {
    let fy = Fy::containing(cx.today).map_err(|e| e.to_string())?;
    let tax_with = |extra: &[(Bucket, f64)]| -> Result<TaxEstimate, String> {
        let mut y = income.clone();
        for &(b, loss) in extra {
            if loss >= 0.0 {
                y.losses[b] += loss;
            } else {
                y.gains[b] -= loss;
            }
        }
        estimate(cx, &y, fy, individual)
    };
    let now = tax_with(&[])?;
    let left = LTCG_112A_EXEMPTION_INR - now.exemption_used;
    let total = |extra: &[(Bucket, f64)]| tax_with(extra).map_or(f64::NAN, |e| e.total);
    let harvest_lots: Vec<HarvestLot> = lots
        .iter()
        .map(|l| HarvestLot {
            asset_id: l.asset_id,
            asset_name: l.asset_name.clone(),
            asset_type: l.asset_type,
            asset_class: l.asset_class,
            buy_date: l.buy_date,
            units: l.units,
            unrealised_gain: l.unrealised_gain,
            current_value: l.current_value.unwrap_or(0.0),
            ltcg_exempt_eligible: l.ltcg_exempt_eligible,
            is_short_term: l.is_short_term,
            stcg_slab: l.stcg_slab,
            ltcg_slab: l.ltcg_slab,
        })
        .collect();
    let loss_rows = loss_opportunities(&harvest_lots, |extra| now.total - total(extra));
    let mut everything: Vec<(Bucket, f64)> = Vec::new();
    for row in &loss_rows {
        for &(b, loss) in &row.buckets {
            match everything.iter_mut().find(|e| e.0 == b) {
                Some(e) => e.1 += loss,
                None => everything.push((b, 0.0 + loss)),
            }
        }
    }
    let tax_later = |gain: f64| {
        total(&[(Bucket::Ltcg112a, -left - gain)]) - total(&[(Bucket::Ltcg112a, -left)])
    };
    Ok(Harvest {
        fy: fy.label(),
        loss_totals: LossTotals {
            loss: py_round(sum(loss_rows.iter().map(|r| r.unrealised_loss)), 2),
            tax_saved: py_round(now.total - total(&everything), 2),
        },
        profit: ProfitPlan {
            exemption_limit: LTCG_112A_EXEMPTION_INR,
            exemption_used: py_round(now.exemption_used, 2),
            exemption_remaining: py_round(left, 2),
            opportunities: profit_opportunities(&harvest_lots, left, tax_later, cx.today),
        },
        opportunities: loss_rows,
    })
}
