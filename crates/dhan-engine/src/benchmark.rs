//! The same money in an index fund: every payment into a holding buys the fund's units at that
//! day's price, and every payment out of it sells them, so what the fund would be worth today,
//! and its XIRR, can stand beside the holding's own.

use jiff::civil::Date;

use crate::returns::compute_xirr;

/// What the same payments would have made in the fund.
#[derive(Clone, Debug, PartialEq)]
pub struct Mirrored {
    /// Units held today; below zero when more was taken out than the fund would hold.
    pub units: f64,
    /// `units` at the last price on or before today, in rupees.
    pub value: f64,
    /// The payments and today's value as an XIRR; `None` where it has no answer.
    pub xirr: Option<f64>,
    /// The day of the price `value` is at.
    pub priced_on: Date,
}

/// Why the payments cannot be put in the fund.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorError {
    /// There is nothing to compare.
    NoPayments,
    /// The fund has no usable price on or before today.
    NoPrices,
    /// A payment is older than the fund's first price.
    BeforePrices { first: Date },
}

/// Puts `flows` (as stored: money in negative, money out positive, in rupees) into a fund
/// whose prices are `prices` (any order), and values what it holds at the last price on or
/// before `today`. A day without a price uses the last one before it.
///
/// # Errors
/// [`MirrorError`]: no payments, no usable price, or a payment before the first price.
pub fn mirror(
    flows: &[(Date, f64)],
    prices: &[(Date, f64)],
    today: Date,
) -> Result<Mirrored, MirrorError> {
    if flows.is_empty() {
        return Err(MirrorError::NoPayments);
    }
    let mut known: Vec<(Date, f64)> = prices
        .iter()
        .copied()
        .filter(|(d, p)| *d <= today && p.is_finite() && *p > 0.0)
        .collect();
    known.sort_by_key(|p| p.0);
    let (Some(&first), Some(&last)) = (known.first(), known.last()) else {
        return Err(MirrorError::NoPrices);
    };
    let price_on = |day: Date| {
        let i = known.partition_point(|p| p.0 <= day);
        i.checked_sub(1).map(|i| known[i].1)
    };
    let mut ordered = flows.to_vec();
    ordered.sort_by_key(|f| f.0);
    let mut units = 0.0;
    for (day, amount) in &ordered {
        let price = price_on(*day).ok_or(MirrorError::BeforePrices { first: first.0 })?;
        units -= amount / price;
    }
    let value = units * last.1;
    let mut payments = ordered;
    payments.push((today, value));
    Ok(Mirrored {
        units,
        value,
        xirr: compute_xirr(&payments),
        priced_on: last.0,
    })
}
