//! The portfolio: the overview screen in one answer, the holdings, a holding's lots and
//! the allocation targets.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_domain::AssetType;
use dhan_ports::{AllocationPlan, Store, TrialCopy};
use dhan_services::returns::portfolio::Allocation;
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
