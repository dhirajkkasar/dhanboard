//! Totals over many holdings: the Holdings page, the breakdown by type, the allocation, top
//! movers and the overview. Ported from `portfolio_returns_service.py`.
//!
//! Every total comes from one list of holdings ([`holdings`]), so the home page, the rows by
//! type and the pages of each type cannot drift apart.

use dhan_domain::{AssetClass, AssetType, india, py_round, py_sum};
use dhan_engine::{
    ClassShare, TargetRow, TrackedHolding, absolute_return, allocation, compare_with_targets,
    compute_xirr, top_movers,
};
use dhan_ports::{AllocationPlan, Portfolio, Stored};
use jiff::civil::Date;
use serde::Serialize;

use super::{AssetReturns, Context, Holding, strategy};
use dhan_domain::Asset;

/// A holding's returns and its payments as the investor sees them (money in negative).
#[derive(Clone, Debug)]
pub struct Figures<'a> {
    pub asset: &'a Stored<Asset>,
    /// The type it is reported under.
    pub asset_type: AssetType,
    pub returns: AssetReturns,
    pub cashflows: Vec<(Date, f64)>,
}

impl Figures<'_> {
    fn is_active(&self) -> bool {
        self.asset.is_active
    }
}

/// The type a holding is reported under. An SGB keeps its own type, since its tax rules
/// differ, but to the investor it is gold.
pub fn reported_type(asset_type: AssetType) -> AssetType {
    match asset_type {
        AssetType::Sgb => AssetType::Gold,
        other => other,
    }
}

/// The heading a type is listed under on the Holdings page.
fn listed_under(asset_type: AssetType) -> AssetType {
    match asset_type {
        AssetType::Rd => AssetType::Fd,
        AssetType::Rsu => AssetType::StockUs,
        other => other,
    }
}

/// Skips Python `\s*` (a `str.isspace()` character) from `i`.
fn spaces(text: &[char], mut i: usize) -> usize {
    while text.get(i).copied().is_some_and(dhan_pytext::is_space) {
        i += 1;
    }
    i
}

/// Whether `word` stands at `i`.
fn starts(text: &[char], i: usize, word: &str) -> bool {
    word.chars()
        .enumerate()
        .all(|(k, c)| text.get(i + k) == Some(&c))
}

/// Python's `\b` at `i`: a word character on one side only.
fn boundary(text: &[char], i: usize) -> bool {
    let before = i
        .checked_sub(1)
        .and_then(|b| text.get(b))
        .copied()
        .is_some_and(dhan_pytext::is_word);
    let after = text.get(i).copied().is_some_and(dhan_pytext::is_word);
    before != after
}

/// Python's `\bTIER\s*-?\s*(II|I|2|1)\b` matching at `i`.
fn tier_at(text: &[char], i: usize) -> bool {
    if !boundary(text, i) || !starts(text, i, "TIER") {
        return false;
    }
    let mut k = spaces(text, i + 4);
    if text.get(k) == Some(&'-') {
        k = spaces(text, k + 1);
    }
    ["II", "I", "2", "1"]
        .iter()
        .any(|t| starts(text, k, t) && boundary(text, k + t.chars().count()))
}

/// The scheme letter of an NPS scheme name ("... SCHEME E - TIER I" is E), as the Python
/// app's `scheme_key` finds it with `SCHEME\s+([A-Z])\b.*\bTIER\s*-?\s*(II|I|2|1)\b`;
/// `None` for a name without a scheme and a tier. Matched by hand, since Python's `\s` and
/// `\b` are not the `regex` crate's.
pub fn nps_scheme(name: &str) -> Option<char> {
    let upper = dhan_pytext::upper(dhan_pytext::strip(name));
    let mut text: &[char] = &upper.chars().collect::<Vec<char>>();
    let owned: Vec<char>;
    // ^NPS TRUST\s*-?\s*A/C\s*-?\s*
    if starts(text, 0, "NPS TRUST") {
        let mut k = spaces(text, 9);
        if text.get(k) == Some(&'-') {
            k = spaces(text, k + 1);
        }
        if starts(text, k, "A/C") {
            let mut k = spaces(text, k + 3);
            if text.get(k) == Some(&'-') {
                k = spaces(text, k + 1);
            }
            owned = text[k..].to_vec();
            text = &owned;
        }
    }
    for i in 0..text.len() {
        if !starts(text, i, "SCHEME") {
            continue;
        }
        let k = spaces(text, i + 6);
        if k == i + 6 {
            continue;
        }
        let Some(&letter) = text.get(k).filter(|c| c.is_ascii_uppercase()) else {
            continue;
        };
        if !boundary(text, k + 1) {
            continue;
        }
        // `.*` runs to the end of the line, and a later TIER is found by backtracking.
        let line_end = (k + 1..text.len())
            .find(|&e| text[e] == '\n')
            .unwrap_or(text.len());
        if (k + 1..line_end).any(|t| tier_at(text, t)) {
            return Some(letter);
        }
    }
    None
}

/// What a holding is invested in. An NPS equity scheme (E) holds shares, though every NPS
/// scheme is stored as debt, which its tax rules go by.
pub fn reported_class(asset: &Asset) -> AssetClass {
    if asset.asset_type == AssetType::Nps && nps_scheme(&asset.name) == Some('E') {
        return AssetClass::Equity;
    }
    asset.asset_class
}

/// The returns and payments of every holding of these members (all with `None`), closed ones
/// included, of these types when given. A holding whose figures cannot be worked out is left
/// out, as Python leaves it out with a warning.
pub fn holdings<'a>(
    portfolio: &'a Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
    asset_types: Option<&[AssetType]>,
) -> Vec<Figures<'a>> {
    let wanted: Option<Vec<AssetType>> =
        asset_types.map(|types| types.iter().copied().map(reported_type).collect());
    let mut out = Vec::new();
    for asset in portfolio.holdings(None, member_ids) {
        let asset_type = reported_type(asset.asset_type);
        if wanted
            .as_ref()
            .is_some_and(|w| !w.is_empty() && !w.contains(&asset_type))
        {
            continue;
        }
        let h = Holding::of(portfolio, asset);
        let s = strategy(asset.asset_type);
        let Ok(returns) = s.compute(&h, cx) else {
            continue;
        };
        // An open holding without a value has no closing payment: its purchases alone would
        // read as a total loss.
        let cashflows = if asset.is_active && returns.current_value.is_none() {
            Vec::new()
        } else {
            match s.portfolio_cashflows(&h, cx) {
                Ok(flows) => flows,
                Err(_) => continue,
            }
        };
        out.push(Figures {
            asset,
            asset_type,
            returns,
            cashflows,
        });
    }
    out
}

/// Totals of some holdings: open ones for the money now, all of them for XIRR and profit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Totals {
    invested: f64,
    current_value: f64,
    current_pnl: f64,
    alltime_pnl: Option<f64>,
    xirr: Option<f64>,
}

fn totals(holdings: &[&Figures<'_>], today: Date) -> Totals {
    let held: Vec<&AssetReturns> = holdings
        .iter()
        .filter(|h| h.is_active())
        .map(|h| &h.returns)
        .collect();
    let current_value = py_sum(held.iter().map(|r| r.current_value.unwrap_or(0.0)));
    let mut flows: Vec<(Date, f64)> = holdings
        .iter()
        .flat_map(|h| h.cashflows.iter().copied())
        .collect();
    if current_value > 0.0 {
        flows.push((today, current_value));
    }
    let alltime: Vec<f64> = holdings
        .iter()
        .filter_map(|h| h.returns.alltime_pnl)
        .collect();
    Totals {
        invested: py_sum(held.iter().map(|r| r.invested.unwrap_or(0.0))),
        current_value,
        current_pnl: py_round(py_sum(held.iter().map(|r| r.current_pnl.unwrap_or(0.0))), 2),
        alltime_pnl: (!alltime.is_empty()).then(|| py_round(py_sum(alltime), 2)),
        xirr: compute_xirr(&flows),
    }
}

/// Python's `-sum(...)`: the negated total, and 0 (not -0) for nothing.
fn negated_sum(values: impl Iterator<Item = f64>) -> f64 {
    let values: Vec<f64> = values.collect();
    if values.is_empty() {
        0.0
    } else {
        -py_sum(values)
    }
}

/// (Put in, cashed out) over the holding's life; `None` when it has no payments.
fn money_in_and_out(h: &Figures<'_>) -> (Option<f64>, Option<f64>) {
    if h.cashflows.is_empty() {
        return (None, None);
    }
    let amounts = || h.cashflows.iter().map(|f| f.1);
    (
        Some(py_round(negated_sum(amounts().filter(|a| *a < 0.0)), 2)),
        Some(py_round(py_sum(amounts().filter(|a| *a > 0.0)), 2)),
    )
}

/// Figures of a heading or the total row, and of its closed holdings alone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GroupTotals {
    pub invested: f64,
    pub current_value: f64,
    pub current_pnl: f64,
    pub alltime_pnl: Option<f64>,
    pub xirr: Option<f64>,
    pub open_count: usize,
    pub closed_count: usize,
    pub closed: ClosedTotals,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClosedTotals {
    pub put_in: f64,
    pub cashed_out: f64,
    pub alltime_pnl: Option<f64>,
    pub xirr: Option<f64>,
}

fn group_totals(holdings: &[&Figures<'_>], today: Date) -> GroupTotals {
    let t = totals(holdings, today);
    let closed: Vec<&Figures<'_>> = holdings
        .iter()
        .copied()
        .filter(|h| !h.is_active())
        .collect();
    let c = totals(&closed, today);
    let moved: Vec<(Option<f64>, Option<f64>)> =
        closed.iter().map(|h| money_in_and_out(h)).collect();
    GroupTotals {
        invested: t.invested,
        current_value: t.current_value,
        current_pnl: t.current_pnl,
        alltime_pnl: t.alltime_pnl,
        xirr: t.xirr,
        open_count: holdings.len() - closed.len(),
        closed_count: closed.len(),
        closed: ClosedTotals {
            put_in: py_round(py_sum(moved.iter().map(|m| m.0.unwrap_or(0.0))), 2),
            cashed_out: py_round(py_sum(moved.iter().map(|m| m.1.unwrap_or(0.0))), 2),
            alltime_pnl: c.alltime_pnl,
            xirr: c.xirr,
        },
    }
}

/// One heading's totals.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub key: String,
    #[serde(flatten)]
    pub totals: GroupTotals,
}

/// The headings of each grouping, in the order their first holding appears.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Groups {
    pub asset_type: Vec<Group>,
    pub asset_class: Vec<Group>,
    pub member: Vec<Group>,
}

/// One row of the Holdings page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HoldingRow {
    pub asset_id: i64,
    pub name: String,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub member_id: Option<i64>,
    pub is_active: bool,
    pub scheme_category: Option<String>,
    pub invested: Option<f64>,
    pub current_value: Option<f64>,
    pub current_pnl: Option<f64>,
    pub put_in: Option<f64>,
    pub cashed_out: Option<f64>,
    pub alltime_pnl: Option<f64>,
    pub xirr: Option<f64>,
    pub message: Option<String>,
    pub price_is_stale: Option<bool>,
    /// Closed holdings only: the day of the last payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_on: Option<Option<Date>>,
    /// Deposits only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened_on: Option<Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matures_on: Option<Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maturity_amount: Option<Option<f64>>,
    /// Open deposits only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_to_maturity: Option<Option<i64>>,
    /// Property and PPF only: the day of the latest valuation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valued_on: Option<Option<Date>>,
}

/// The Holdings page: every holding, open and closed, and the totals by type, class and
/// owner.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HoldingsPage {
    pub holdings: Vec<HoldingRow>,
    pub groups: Groups,
    pub total: GroupTotals,
}

/// The day a closed holding's last payment was made; with no payments, its last transaction.
fn closed_on(portfolio: &Portfolio, h: &Figures<'_>) -> Option<Date> {
    if !h.cashflows.is_empty() {
        // Python's max of (date, amount) pairs: the latest date.
        return h.cashflows.iter().map(|f| f.0).max();
    }
    portfolio.txns_of(h.asset.id).iter().map(|t| t.date).max()
}

fn holding_row(portfolio: &Portfolio, h: &Figures<'_>) -> HoldingRow {
    let r = &h.returns;
    let asset = h.asset;
    let active = h.is_active();
    let (put_in, cashed_out) = money_in_and_out(h);
    let mut row = HoldingRow {
        asset_id: asset.id,
        name: asset.name.clone(),
        asset_type: h.asset_type,
        asset_class: reported_class(asset),
        member_id: asset.member_id,
        is_active: active,
        scheme_category: asset.scheme_category.clone(),
        invested: r.invested.filter(|_| active),
        current_value: r.current_value.filter(|_| active),
        current_pnl: r.current_pnl.filter(|_| active),
        put_in,
        cashed_out,
        alltime_pnl: r.alltime_pnl,
        xirr: r.xirr,
        message: r.message.clone(),
        price_is_stale: r.price_is_stale.filter(|_| active),
        closed_on: (!active).then(|| closed_on(portfolio, h)),
        opened_on: None,
        matures_on: None,
        maturity_amount: None,
        days_to_maturity: None,
        valued_on: None,
    };
    if matches!(asset.asset_type, AssetType::Fd | AssetType::Rd)
        && let Some(fd) = portfolio.deposit(asset.id)
    {
        row.opened_on = Some(fd.start_date);
        row.matures_on = Some(fd.maturity_date);
        row.maturity_amount = Some(r.maturity_amount);
        if active {
            row.days_to_maturity = Some(r.days_to_maturity);
        }
    }
    if matches!(asset.asset_type, AssetType::RealEstate | AssetType::Ppf) {
        row.valued_on = Some(
            portfolio
                .valuations_of(asset.id)
                .iter()
                .map(|v| v.date)
                .max(),
        );
    }
    row
}

/// Holdings grouped by a key, in the order each key first appears.
fn grouped<'h, 'a, K: PartialEq + Copy>(
    holdings: &'h [Figures<'a>],
    key: impl Fn(&Figures<'a>) -> K,
) -> Vec<(K, Vec<&'h Figures<'a>>)> {
    let mut out: Vec<(K, Vec<&'h Figures<'a>>)> = Vec::new();
    for h in holdings {
        let k = key(h);
        match out.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(h),
            None => out.push((k, vec![h])),
        }
    }
    out
}

fn groups_by<'a, K: PartialEq + Copy>(
    holdings: &[Figures<'a>],
    today: Date,
    key: impl Fn(&Figures<'a>) -> K,
    name: impl Fn(K) -> String,
) -> Vec<Group> {
    grouped(holdings, key)
        .into_iter()
        .map(|(k, rows)| Group {
            key: name(k),
            totals: group_totals(&rows, today),
        })
        .collect()
}

pub fn holdings_page(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
    asset_types: Option<&[AssetType]>,
) -> HoldingsPage {
    let all = holdings(portfolio, cx, member_ids, asset_types);
    let today = cx.today;
    let refs: Vec<&Figures<'_>> = all.iter().collect();
    HoldingsPage {
        holdings: all.iter().map(|h| holding_row(portfolio, h)).collect(),
        groups: Groups {
            asset_type: groups_by(
                &all,
                today,
                |h| listed_under(h.asset_type),
                |k| k.as_str().into(),
            ),
            asset_class: groups_by(
                &all,
                today,
                |h| reported_class(h.asset),
                |k| k.as_str().into(),
            ),
            member: groups_by(
                &all,
                today,
                |h| h.asset.member_id,
                // Python's str() of the member ID, "None" for none.
                |k| k.map_or_else(|| "None".into(), |m| m.to_string()),
            ),
        },
        total: group_totals(&refs, today),
    }
}

/// Each holding's payments and the day it was entered, for the history of money put in.
pub fn tracked_holdings(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
) -> Vec<TrackedHolding> {
    holdings(portfolio, cx, member_ids, None)
        .iter()
        .map(|h| TrackedHolding {
            // Saved times are UTC; every other date is the local one.
            entered_on: h.asset.created_at.to_zoned_datetime(india()).date(),
            cashflows: h.cashflows.clone(),
            closed_on: if h.is_active() {
                None
            } else {
                closed_on(portfolio, h)
            },
        })
        .collect()
}

/// One row per type.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BreakdownRow {
    pub asset_type: AssetType,
    pub total_invested: f64,
    pub total_current_value: f64,
    pub xirr: Option<f64>,
    pub current_pnl: f64,
    pub alltime_pnl: f64,
}

/// One row per reported type, the largest value first: invested, value and unrealised
/// profit of open holdings; XIRR and all-time profit of open and closed ones. A type with
/// nothing invested, held or made is left out.
pub fn breakdown(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
) -> Vec<BreakdownRow> {
    let all = holdings(portfolio, cx, member_ids, None);
    let mut rows: Vec<BreakdownRow> = grouped(&all, |h| h.asset_type)
        .into_iter()
        .filter_map(|(asset_type, rows)| {
            let t = totals(&rows, cx.today);
            if t.invested <= 0.0 && t.current_value <= 0.0 && t.alltime_pnl.is_none_or(|p| p == 0.0)
            {
                return None;
            }
            Some(BreakdownRow {
                asset_type,
                total_invested: t.invested,
                total_current_value: t.current_value,
                xirr: t.xirr,
                current_pnl: t.current_pnl,
                alltime_pnl: t.alltime_pnl.unwrap_or(0.0),
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.total_current_value
            .partial_cmp(&a.total_current_value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows
}

/// The open holdings' values by class, each with its share, and the household's targets.
#[derive(Clone, Debug, PartialEq)]
pub struct Allocation {
    pub total_value: f64,
    pub allocations: Vec<ClassShare>,
    /// Targets are for everyone's holdings together, so they apply only when nobody is
    /// left out.
    pub targets_apply: bool,
    pub band: i64,
    pub classes: Vec<TargetRow>,
}

pub fn allocation_of(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
    plan: &AllocationPlan,
    all_members: &[i64],
) -> Allocation {
    let mut entries = Vec::new();
    for asset in portfolio.holdings(Some(true), member_ids) {
        let h = Holding::of(portfolio, asset);
        if let Ok(r) = strategy(asset.asset_type).compute(&h, cx)
            && let Some(value) = r.current_value.filter(|v| *v > 0.0)
        {
            entries.push((reported_class(asset), value));
        }
    }
    let everyone = member_ids.is_none_or(|ids| all_members.iter().all(|m| ids.contains(m)));
    let (total_value, shares) = allocation(entries);
    let values: Vec<(AssetClass, f64)> = shares.iter().map(|s| (s.asset_class, s.value)).collect();
    let targets: Vec<(AssetClass, i64)> = if everyone {
        plan.targets
            .iter()
            .filter_map(|(class, pct)| class.parse::<AssetClass>().ok().map(|c| (c, *pct)))
            .collect()
    } else {
        Vec::new()
    };
    Allocation {
        total_value,
        classes: compare_with_targets(&values, &targets, plan.band_pts),
        allocations: shares,
        targets_apply: everyone,
        band: plan.band_pts,
    }
}

/// A holding ranked by its return.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mover {
    pub asset_id: i64,
    pub name: String,
    pub asset_type: AssetType,
    pub total_invested: f64,
    pub current_value: Option<f64>,
    pub absolute_return_pct: Option<f64>,
    pub xirr: Option<f64>,
}

/// The `n` open holdings with the best return, and the `n` with the worst. A holding
/// without a value has no return to rank, rather than a loss of everything.
pub fn movers(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    n: usize,
    member_ids: Option<&[i64]>,
) -> (Vec<Mover>, Vec<Mover>) {
    let mut entries = Vec::new();
    for asset in portfolio.holdings(Some(true), member_ids) {
        let h = Holding::of(portfolio, asset);
        let Ok(r) = strategy(asset.asset_type).compute(&h, cx) else {
            continue;
        };
        let invested = r.invested.unwrap_or(0.0);
        entries.push(Mover {
            asset_id: asset.id,
            name: asset.name.clone(),
            asset_type: reported_type(asset.asset_type),
            total_invested: invested,
            current_value: r.current_value,
            absolute_return_pct: r
                .current_value
                .filter(|_| invested > 0.0)
                .map(|c| (c - invested) / invested * 100.0),
            xirr: r.xirr,
        });
    }
    let gainers = top_movers(entries.iter().cloned(), n, true, |m| m.absolute_return_pct);
    let losers = top_movers(entries, n, false, |m| m.absolute_return_pct);
    (gainers, losers)
}

/// The portfolio's returns, of some types when given.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Overview {
    pub total_invested: f64,
    pub total_current_value: f64,
    pub current_pnl: f64,
    pub alltime_pnl: Option<f64>,
    pub absolute_return: Option<f64>,
    pub xirr: Option<f64>,
    pub st_unrealised_gain: Option<f64>,
    pub lt_unrealised_gain: Option<f64>,
    pub st_realised_gain: Option<f64>,
    pub lt_realised_gain: Option<f64>,
    pub total_taxable_interest: Option<f64>,
    pub total_potential_tax: Option<f64>,
}

pub fn overview(
    portfolio: &Portfolio,
    cx: &Context<'_>,
    member_ids: Option<&[i64]>,
    asset_types: Option<&[AssetType]>,
) -> Overview {
    let all = holdings(portfolio, cx, member_ids, asset_types);
    let refs: Vec<&Figures<'_>> = all.iter().collect();
    let t = totals(&refs, cx.today);
    let held: Vec<&Figures<'_>> = all.iter().filter(|h| h.is_active()).collect();
    let total = |rows: &[&Figures<'_>], field: fn(&AssetReturns) -> Option<f64>| {
        let values: Vec<f64> = rows.iter().filter_map(|h| field(&h.returns)).collect();
        (!values.is_empty()).then(|| py_sum(values))
    };
    let has_values = t.invested > 0.0 && t.current_value > 0.0;
    Overview {
        total_invested: t.invested,
        total_current_value: t.current_value,
        current_pnl: t.current_pnl,
        alltime_pnl: t.alltime_pnl,
        absolute_return: has_values.then(|| absolute_return(t.invested, t.current_value)),
        xirr: t.xirr,
        st_unrealised_gain: total(&held, |r| r.st_unrealised_gain),
        lt_unrealised_gain: total(&held, |r| r.lt_unrealised_gain),
        st_realised_gain: total(&refs, |r| r.st_realised_gain),
        lt_realised_gain: total(&refs, |r| r.lt_realised_gain),
        total_taxable_interest: total(&held, |r| r.taxable_interest),
        total_potential_tax: total(&held, |r| r.potential_tax_30pct),
    }
}
