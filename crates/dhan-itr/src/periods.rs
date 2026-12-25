//! Figures a return takes from transactions: the advance-tax period of a dividend or a gain,
//! and holdings at cost. Ported from `itr/portfolio_facts.py`.

use dhan_domain::{Txn, py_max, py_round, py_sum};
use dhan_engine::{LotError, build_lots_sells, match_lots};
use indexmap::IndexMap;
use jiff::civil::Date;

use crate::input::Dict;
use crate::rounding::AMOUNT_LIMIT;

/// The form's advance-tax periods: the cell and the last month and day of each.
pub const PERIODS: [(&str, i8, i8); 5] = [
    ("Upto15Of6", 6, 15),
    ("Upto15Of9", 9, 15),
    ("Up16Of9To15Of12", 12, 15),
    ("Up16Of12To15Of3", 3, 15),
    ("Up16Of3To31Of3", 3, 31),
];

/// The period a day of the financial year starting in `fy_start_year` falls in; `None` for
/// a day outside the year (Python raises).
pub fn dividend_period(day: Date, fy_start_year: i32) -> Option<&'static str> {
    PERIODS.iter().find_map(|(cell, month, last)| {
        let year = i16::try_from(fy_start_year.checked_add(i32::from(*month < 4))?).ok()?;
        (day <= Date::new(year, *month, *last).ok()?).then_some(*cell)
    })
}

/// Python's `round(x)` for a float: the nearest whole number, ties to even. Held within
/// ±1e15, the most any figure may be, so the sums below cannot overflow.
#[allow(clippy::cast_possible_truncation)] // whole and within ±1e15
fn round_half_even(x: f64) -> i64 {
    if x.is_finite() {
        py_round(x.clamp(-AMOUNT_LIMIT, AMOUNT_LIMIT), 0) as i64
    } else {
        0
    }
}

/// The first cell holding the largest figure, as Python's `max(d, key=d.get)`.
fn largest(out: &IndexMap<&'static str, i64>) -> &'static str {
    let mut best: Option<(&'static str, i64)> = None;
    for (k, v) in out {
        if best.is_none_or(|(_, b)| *v > b) {
            best = Some((k, *v));
        }
    }
    best.map_or(PERIODS[0].0, |b| b.0)
}

/// `total` by period, or empty when the dates are not known. Typed figures win; otherwise
/// the portfolio's, with rounding and small valuation gaps put in the largest period.
pub fn split_dividends(
    total: i64,
    typed: &Dict<f64>,
    portfolio: &Dict<f64>,
) -> IndexMap<&'static str, i64> {
    let whole = |source: &Dict<f64>| -> IndexMap<&'static str, i64> {
        PERIODS
            .iter()
            .map(|(cell, _, _)| {
                (
                    *cell,
                    round_half_even(source.get(*cell).copied().unwrap_or(0.0)),
                )
            })
            .collect()
    };
    if typed.values().any(|v| *v != 0.0) {
        let out = whole(typed);
        return if out.values().sum::<i64>() == total {
            out
        } else {
            IndexMap::new()
        };
    }
    let mut out = whole(portfolio);
    let gap = total.saturating_sub(out.values().sum::<i64>());
    #[allow(clippy::cast_precision_loss)]
    let tolerance = py_max(10.0, total as f64 * 0.01);
    #[allow(clippy::cast_precision_loss)]
    if out.values().all(|v| *v == 0) || (gap.unsigned_abs() as f64) > tolerance {
        return IndexMap::new();
    }
    let at = largest(&out);
    out[at] += gap;
    out
}

/// What is `left` of a class of gains after losses, by the period of the sale. Losses take
/// the earliest gains first. A gain without a date counts in the first period, so interest
/// for late advance tax is never understated. `None` when a sale falls outside the year.
pub fn split_gains(
    dated: &[(Date, f64)],
    left: i64,
    fy_start_year: i32,
) -> Option<IndexMap<&'static str, i64>> {
    let mut sums: IndexMap<&'static str, f64> = PERIODS.iter().map(|p| (p.0, 0.0)).collect();
    for (day, gain) in dated {
        sums[dividend_period(*day, fy_start_year)?] += gain;
    }
    let mut out: IndexMap<&'static str, i64> = sums
        .into_iter()
        .map(|(k, g)| (k, round_half_even(g).max(0)))
        .collect();
    let mut gap = left.saturating_sub(out.values().sum::<i64>());
    let count = i64::try_from(dated.len()).unwrap_or(i64::MAX);
    if 0 < gap && gap <= 2.max(count) {
        let at = largest(&out);
        out[at] += gap;
    } else if gap > 0 {
        out["Upto15Of6"] = out["Upto15Of6"].saturating_add(gap);
    }
    for (_, v) in &mut out {
        let taken = (*v).min(0.max(gap.saturating_neg()));
        *v -= taken;
        gap = gap.saturating_add(taken);
    }
    Some(out)
}

/// Cost of the lots still held after `txns`.
pub fn cost_held<'a>(txns: impl IntoIterator<Item = &'a Txn>) -> Result<f64, LotError> {
    let (lots, sells) = build_lots_sells(txns)?;
    let mut sold: IndexMap<String, f64> = IndexMap::new();
    for m in match_lots(&lots, &sells, 365) {
        *sold.entry(m.lot_id).or_insert(0.0) += m.units_sold;
    }
    Ok(py_sum(lots.iter().map(|lot| {
        lot.buy_amount
            * py_max(
                0.0,
                lot.units - sold.get(&lot.lot_id).copied().unwrap_or(0.0),
            )
            / lot.units
    })))
}

/// Monthly instalments from `start` up to and including `end`.
pub fn instalments_paid(start: Date, end: Date) -> i32 {
    (i32::from(end.year()) - i32::from(start.year())) * 12 + i32::from(end.month())
        - i32::from(start.month())
        + i32::from(end.day() >= start.day())
}
