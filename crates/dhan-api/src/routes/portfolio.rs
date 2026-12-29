//! The portfolio: the overview screen in one answer, the holdings, a holding's lots, the
//! allocation targets and the retirement plan.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_domain::AssetType;
use dhan_ports::{AllocationPlan, Store, TrialCopy};
use dhan_services::returns::portfolio::Allocation;
use dhan_services::returns::retirement::{PotKind, RetirementInput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Shared, run};
use crate::ApiError;
use crate::extract::{Body, Ids, Params, member_ids};
use crate::views::shown_as_json;

/// Comma-separated asset types, as `STOCK_IN,MF`.
fn asset_types(text: Option<&str>) -> Result<Option<Vec<AssetType>>, ApiError> {
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(None);
    };
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            t.parse::<AssetType>()
                .map_err(|_| ApiError::invalid("query.types: asset types separated by commas"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|mut types| {
            // At most one of each kind, so the list is short whatever is sent.
            types.sort_unstable_by_key(|t| t.as_str());
            types.dedup();
            Some(types)
        })
}

/// The allocation as Python answered it.
pub(crate) fn allocation_json(a: &Allocation) -> Value {
    json!({
        "total_value": a.total_value,
        "allocations": a.allocations.iter().map(|s| json!({
            "asset_class": s.asset_class.as_str(), "value_inr": s.value, "pct_of_total": s.pct_of_total,
        })).collect::<Vec<_>>(),
        "plan": {
            "targets_apply": a.targets_apply,
            "band": a.band,
            "classes": a.classes.iter().map(|r| json!({
                "asset_class": r.asset_class.as_str(), "value_inr": r.value, "pct": r.pct,
                "target_pct": r.target_pct, "drift_pts": r.drift_pts, "outside_range": r.outside_range,
                "move_inr": r.move_inr, "new_money_inr": r.new_money_inr,
            })).collect::<Vec<_>>(),
        },
    })
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct PageQuery {
    /// Comma-separated member IDs.
    member_ids: Option<String>,
    /// Comma-separated asset types; narrows the overview's totals.
    types: Option<String>,
    /// How many best and worst holdings, 1 to 20.
    #[serde(default = "five")]
    n: usize,
}

const fn five() -> usize {
    5
}

#[utoipa::path(get, path = "/api/portfolio", tag = "portfolio", params(PageQuery),
    responses((status = 200, description = "`overview`, `breakdown`, `allocation` and `gainers` (with `losers`), as the overview screen shows them")))]
pub(crate) async fn page<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<PageQuery>,
) -> Answer<Value> {
    if !(1..=20).contains(&q.n) {
        return Err(ApiError::invalid("query.n: from 1 to 20"));
    }
    let members = member_ids(q.member_ids.as_deref())?;
    let types = asset_types(q.types.as_deref())?;
    let page = run(app.0, move |app| {
        app.returns()
            .page(members.as_deref(), types.as_deref(), q.n)
    })
    .await?;
    Ok(axum::Json(json!({
        "overview": page.overview,
        "breakdown": {"breakdown": page.breakdown},
        "allocation": allocation_json(&page.allocation),
        "gainers": {"gainers": page.gainers, "losers": page.losers},
    })))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct HoldingsQuery {
    /// Comma-separated member IDs.
    member_ids: Option<String>,
    /// Comma-separated asset types.
    types: Option<String>,
}

#[utoipa::path(get, path = "/api/holdings", tag = "portfolio", params(HoldingsQuery),
    responses((status = 200, description = "Each holding with its figures, grouped by class and type, and the totals")))]
pub(crate) async fn holdings<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<HoldingsQuery>,
) -> Answer<Value> {
    let members = member_ids(q.member_ids.as_deref())?;
    let types = asset_types(q.types.as_deref())?;
    let page = run(app.0, move |app| {
        shown_as_json(
            &app.returns()
                .holdings(members.as_deref(), types.as_deref())?,
        )
    })
    .await?;
    Ok(axum::Json(page))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct LotsQuery {
    #[serde(default = "first")]
    open_page: usize,
    #[serde(default = "first")]
    matched_page: usize,
    /// 10, 25 or 50.
    #[serde(default = "ten")]
    page_size: usize,
}

const fn first() -> usize {
    1
}

const fn ten() -> usize {
    10
}

/// A page of `items`, as Python's `_paginate`.
fn paginate(items: &[Value], page: usize, size: usize) -> Value {
    let total = items.len();
    let start = page.saturating_sub(1).saturating_mul(size).min(total);
    let end = start.saturating_add(size).min(total);
    json!({
        "items": items[start..end],
        "total": total,
        "page": page,
        "page_size": size,
        "total_pages": if total > 0 { total.div_ceil(size) } else { 1 },
    })
}

#[utoipa::path(get, path = "/api/assets/{asset_id}/lots", tag = "portfolio",
    params(("asset_id" = i64, Path), LotsQuery),
    responses((status = 200, description = "Open lots and matched sales, each a page"), (status = 404)))]
pub(crate) async fn lots<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(q): Params<LotsQuery>,
) -> Answer<Value> {
    if q.open_page < 1 || q.matched_page < 1 {
        return Err(ApiError::invalid("query: pages count from 1"));
    }
    if ![10, 25, 50].contains(&q.page_size) {
        return Err(ApiError::invalid("query.page_size: one of 10, 25, 50"));
    }
    let (open, sold) = run(app.0, move |app| app.returns().lots_and_sales(id)).await?;
    let open: Vec<Value> = open
        .iter()
        .map(|l| {
            json!({
                "lot_id": l.lot_id, "buy_date": l.buy_date, "units_remaining": l.units,
                "buy_price_per_unit": l.buy_price_per_unit, "buy_amount_inr": l.buy_amount_inr,
                "current_price": l.current_price, "current_value": l.current_value,
                "holding_days": l.holding_days, "is_short_term": l.is_short_term,
                "unrealised_gain": l.unrealised_gain, "unrealised_gain_pct": l.unrealised_gain_pct,
            })
        })
        .collect();
    let sold: Vec<Value> = sold
        .iter()
        .map(|m| {
            json!({
                "lot_id": m.lot_id, "sell_date": m.sell_date, "buy_date": m.buy_date,
                "units_sold": m.units_sold, "units_remaining": m.units_remaining,
                "buy_price_per_unit": m.buy_price_per_unit, "sell_price_per_unit": m.sell_price_per_unit,
                "realised_gain_inr": m.realised_gain, "is_short_term": m.is_short_term,
            })
        })
        .collect();
    Ok(axum::Json(json!({
        "open_lots": paginate(&open, q.open_page, q.page_size),
        "matched_sells": paginate(&sold, q.matched_page, q.page_size),
    })))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct Targets {
    /// Percent by class (`EQUITY`, `DEBT`, `GOLD`); a class left out has no target.
    #[schema(value_type = Object)]
    targets: serde_json::Map<String, Value>,
    /// How far off, in points, is worth mentioning: 1 to 20.
    #[serde(default = "band")]
    band: i64,
}

const fn band() -> i64 {
    5
}

#[utoipa::path(put, path = "/api/portfolio/targets", tag = "portfolio", request_body = Targets,
    responses((status = 200, description = "The household's allocation with the new targets"), (status = 422)))]
pub(crate) async fn targets<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(t): Body<Targets>,
) -> Answer<Value> {
    let mut plan = AllocationPlan {
        band_pts: t.band,
        ..AllocationPlan::default()
    };
    for (class, pct) in t.targets {
        // A whole number, as pydantic's int takes it: 60 or 60.0.
        let pct = pct
            .as_i64()
            .or_else(|| {
                pct.as_f64()
                    .filter(|f| f.fract() == 0.0 && f.abs() <= 1e6)
                    .map(|f| {
                        #[allow(
                            clippy::cast_possible_truncation,
                            reason = "a whole number of at most a million"
                        )]
                        let whole = f as i64;
                        whole
                    })
            })
            .ok_or_else(|| ApiError::invalid("body.targets: whole percents"))?;
        plan.targets.insert(class, pct);
    }
    let allocation = run(app.0, move |app| {
        let returns = app.returns();
        returns.save_targets(&plan)?;
        returns.allocation(None)
    })
    .await?;
    Ok(axum::Json(allocation_json(&allocation)))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct BenchmarkQuery {
    /// Comma-separated member IDs; everyone's holdings when left out.
    member_ids: Option<String>,
    /// One holding instead of the members' holdings.
    asset_id: Option<i64>,
}

/// The holdings beside the fund.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct BenchmarkComparison {
    /// The first payment, `YYYY-MM-DD`.
    #[schema(value_type = String)]
    from: jiff::civil::Date,
    /// The day of the fund's price used for today's value, `YYYY-MM-DD`.
    #[schema(value_type = String)]
    priced_on: jiff::civil::Date,
    /// What the holdings are worth today, in rupees.
    your_value: f64,
    /// Their XIRR, as a fraction; none when it has no answer.
    your_xirr: Option<f64>,
    /// What the fund would be worth today, in rupees; below zero when more was taken out than
    /// the fund would have held.
    fund_value: f64,
    /// The fund's XIRR on the same payments, as a fraction.
    fund_xirr: Option<f64>,
}

/// The same money, paid in and taken out on the same days, in a Nifty 50 index fund.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct BenchmarkView {
    /// The fund compared with.
    fund: String,
    /// Its AMFI scheme code.
    scheme_code: String,
    /// Whether the fund's price includes the dividends of its shares.
    dividends_included: bool,
    /// The figures; none when they cannot be worked out, and `message` says why.
    compared: Option<BenchmarkComparison>,
    message: Option<String>,
}

#[utoipa::path(get, path = "/api/benchmark", tag = "portfolio", params(BenchmarkQuery),
    responses((status = 200, body = BenchmarkView), (status = 404, description = "No such holding"), (status = 422)))]
pub(crate) async fn benchmark<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<BenchmarkQuery>,
) -> Answer<BenchmarkView> {
    let members = member_ids(q.member_ids.as_deref())?;
    let b = run(app.0, move |app| {
        app.benchmark().compare(members.as_deref(), q.asset_id)
    })
    .await?;
    Ok(axum::Json(BenchmarkView {
        fund: b.fund,
        scheme_code: b.scheme_code,
        dividends_included: b.dividends_included,
        compared: b.compared.map(|c| BenchmarkComparison {
            from: c.from,
            priced_on: c.priced_on,
            your_value: c.your_value,
            your_xirr: c.your_xirr,
            fund_value: c.fund_value,
            fund_xirr: c.fund_xirr,
        }),
        message: b.message,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct RetirementQuery {
    /// Comma-separated member IDs.
    member_ids: Option<String>,
    age_now: Option<u32>,
    retire_at: Option<u32>,
    /// The money should last until this age.
    plan_to: Option<u32>,
    /// Spending a month in retirement, in today's rupees.
    monthly_spending: Option<f64>,
    /// Saved each month until retirement, already.
    monthly_saving: Option<f64>,
    inflation_pct: Option<f64>,
    return_before_pct: Option<f64>,
    return_after_pct: Option<f64>,
    epf_pct: Option<f64>,
    ppf_pct: Option<f64>,
    nps_annuity_pct: Option<f64>,
    annuity_rate_pct: Option<f64>,
}

/// Money a retirement plan starts from.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RetirementPotView {
    /// `EPF`, `NPS`, `PPF` or `OTHER`.
    kind: &'static str,
    label: String,
    value: f64,
    /// PPF only: the day it matures, `YYYY-MM-DD`.
    #[schema(value_type = Option<String>)]
    matures_on: Option<jiff::civil::Date>,
}

/// Every assumption, the defaults filled in. `age_now` and `monthly_spending` are 0 until given.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RetirementAssumptions {
    age_now: u32,
    retire_at: u32,
    plan_to: u32,
    monthly_spending: f64,
    monthly_saving: f64,
    inflation_pct: f64,
    return_before_pct: f64,
    return_after_pct: f64,
    epf_pct: f64,
    ppf_pct: f64,
    nps_annuity_pct: f64,
    annuity_rate_pct: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RetirementAge {
    age: u32,
    /// All the money at the start of that year of age.
    total: f64,
}

/// What the plan comes to.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RetirementPlanView {
    /// Spending a month in the first month of retirement, after inflation.
    spending_at_retirement: f64,
    /// All the money on the first day of retirement.
    at_retirement: f64,
    /// What the NPS annuity pays a month once it starts.
    annuity_monthly: f64,
    /// The age in whose year the money runs out; null when it lasts to `plan_to`.
    runs_out_at: Option<u32>,
    /// The saving a month on top of `monthly_saving` that makes it last: 0 when it does,
    /// null when there is no month left before retirement.
    extra_monthly: Option<f64>,
    by_age: Vec<RetirementAge>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RetirementView {
    pots: Vec<RetirementPotView>,
    /// Property, which the plan leaves out.
    property: f64,
    assumptions: RetirementAssumptions,
    /// Null until `age_now` and `monthly_spending` are given, or when `problem` says why
    /// the assumptions cannot be worked with.
    plan: Option<RetirementPlanView>,
    problem: Option<String>,
}

#[utoipa::path(get, path = "/api/retirement", tag = "portfolio", params(RetirementQuery),
    responses((status = 200, body = RetirementView, description = "The open holdings by when each can be spent, every assumption with the defaults filled in, and, once the age now and the monthly spending are given, whether the money lasts and the extra saving a month that would make it")))]
pub(crate) async fn retirement<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<RetirementQuery>,
) -> Answer<RetirementView> {
    let members = member_ids(q.member_ids.as_deref())?;
    let input = RetirementInput {
        age_now: q.age_now,
        retire_at: q.retire_at,
        plan_to: q.plan_to,
        monthly_spending: q.monthly_spending,
        monthly_saving: q.monthly_saving,
        inflation_pct: q.inflation_pct,
        return_before_pct: q.return_before_pct,
        return_after_pct: q.return_after_pct,
        epf_pct: q.epf_pct,
        ppf_pct: q.ppf_pct,
        nps_annuity_pct: q.nps_annuity_pct,
        annuity_rate_pct: q.annuity_rate_pct,
    };
    let r = run(app.0, move |app| {
        app.returns().retirement(members.as_deref(), &input)
    })
    .await?;
    let a = r.assumptions;
    Ok(axum::Json(RetirementView {
        pots: r
            .pots
            .into_iter()
            .map(|p| RetirementPotView {
                kind: match p.kind {
                    PotKind::Epf => "EPF",
                    PotKind::Nps => "NPS",
                    PotKind::Ppf => "PPF",
                    PotKind::Other => "OTHER",
                },
                label: p.label,
                value: p.value,
                matures_on: p.matures_on,
            })
            .collect(),
        property: r.property,
        assumptions: RetirementAssumptions {
            age_now: a.age_now,
            retire_at: a.retire_at,
            plan_to: a.plan_to,
            monthly_spending: a.monthly_spending,
            monthly_saving: a.monthly_saving,
            inflation_pct: a.inflation_pct,
            return_before_pct: a.return_before_pct,
            return_after_pct: a.return_after_pct,
            epf_pct: a.epf_pct,
            ppf_pct: a.ppf_pct,
            nps_annuity_pct: a.nps_annuity_pct,
            annuity_rate_pct: a.annuity_rate_pct,
        },
        plan: r.plan.map(|p| RetirementPlanView {
            spending_at_retirement: p.spending_at_retirement,
            at_retirement: p.at_retirement,
            annuity_monthly: p.annuity_monthly,
            runs_out_at: p.runs_out_at,
            extra_monthly: p.extra_monthly,
            by_age: p
                .by_age
                .into_iter()
                .map(|(age, total)| RetirementAge { age, total })
                .collect(),
        }),
        problem: r.problem,
    }))
}
