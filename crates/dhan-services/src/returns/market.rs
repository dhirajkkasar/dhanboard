//! Holdings bought in units and valued at a looked-up price: shares, funds, NPS, gold, SGBs
//! and RSUs. Ported from `market_based.py` and `asset_types/mf.py`.

use std::collections::HashMap;

use dhan_domain::{Txn, py_round, py_sum};
use dhan_engine::{
    Lot, LotMatch, Sell, build_lots_sells, cagr, gains_summary, lot_unrealised, match_lots,
};
use dhan_ports::Stored;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{
    AssetReturns, Context, Holding, OpenLotRow, Result, ReturnsError, Strategy, alltime_pnl,
    base_compute, days, rupees,
};

/// Fund houses round units to 3 or 4 decimals, so a full exit can leave a sliver.
const UNIT_TOLERANCE: f64 = 0.01;
/// Float noise left after matching sales to lots; no provider issues units this small.
const ROUNDING_UNITS: f64 = 1e-6;

/// Valued at units × the looked-up price.
#[derive(Debug)]
pub struct Market {
    /// Held for fewer days than this is short term.
    stcg_days: u32,
    /// Each lot's term comes from the tax rules of the year (debt and overseas funds, gold
    /// ETFs, the ISINs the rules name), not from `stcg_days` alone.
    by_rule: bool,
}

impl Market {
    pub const fn plain(stcg_days: u32) -> Market {
        Market {
            stcg_days,
            by_rule: false,
        }
    }

    pub const fn by_rule(stcg_days: u32) -> Market {
        Market {
            stcg_days,
            by_rule: true,
        }
    }
}

/// An open (wholly or partly unsold) lot after matching.
struct OpenLot<'l> {
    lot: &'l Lot,
    units_remaining: f64,
    cost: f64,
    holding_days: i64,
    is_short_term: bool,
    unrealised_gain: Option<f64>,
}

/// Units held: added less removed, as Python's `_compute_total_units`.
fn total_units(txns: &[Stored<Txn>]) -> f64 {
    let mut total = 0.0;
    for t in txns {
        let units = t.units.unwrap_or(0.0);
        if t.kind.adds_units() {
            total += units;
        } else if t.kind.removes_units() {
            total -= units;
        }
    }
    total
}

/// Python's `isoformat()` of a stored time, which the Python app keeps without a zone.
pub(crate) fn py_isoformat(at: Timestamp) -> String {
    let t = at.to_zoned_datetime(TimeZone::UTC).datetime();
    let whole = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    );
    match t.subsec_nanosecond() / 1000 {
        0 => whole,
        micros => format!("{whole}.{micros:06}"),
    }
}

impl Market {
    fn lots(txns: &[Stored<Txn>]) -> Result<(Vec<Lot>, Vec<Sell>)> {
        Ok(build_lots_sells(txns.iter().map(|t| &**t))?)
    }

    /// Matches the sales and returns the lots still held, valued at `price` when known.
    fn open<'l>(
        &self,
        h: &Holding<'_>,
        cx: &Context<'_>,
        lots: &'l [Lot],
        sells: &[Sell],
        price: Option<f64>,
    ) -> (Vec<OpenLot<'l>>, Vec<LotMatch>) {
        let as_of = cx.today;
        let mut matched = match_lots(lots, sells, self.stcg_days);
        let mut sold: HashMap<&str, f64> = HashMap::new();
        for m in &matched {
            *sold.entry(m.lot_id.as_str()).or_insert(0.0) += m.units_sold;
        }
        let mut open = Vec::new();
        for lot in lots {
            let units_remaining = lot.units - sold.get(lot.lot_id.as_str()).copied().unwrap_or(0.0);
            if units_remaining <= ROUNDING_UNITS {
                continue;
            }
            let scale = if lot.units == 0.0 {
                0.0
            } else {
                units_remaining / lot.units
            };
            let holding_days = days(lot.buy_date, as_of);
            let mut ol = OpenLot {
                lot,
                units_remaining,
                cost: lot.buy_amount * scale,
                holding_days,
                is_short_term: holding_days < i64::from(self.stcg_days),
                unrealised_gain: None,
            };
            if let Some(price) = price {
                let u = lot_unrealised(lot, price, self.stcg_days, as_of);
                ol.unrealised_gain = Some(u.unrealised_gain * scale);
                ol.is_short_term = u.is_short_term;
            }
            open.push(ol);
        }
        if self.by_rule {
            // Matched with the class default; each term then comes from the year's rules.
            for ol in &mut open {
                let limit = cx.stcg_days(h.asset, ol.lot.buy_date, as_of, self.stcg_days);
                ol.is_short_term = days(ol.lot.buy_date, as_of) < i64::from(limit);
            }
            for m in &mut matched {
                let limit = cx.stcg_days(h.asset, m.buy_date, m.sell_date, self.stcg_days);
                m.is_short_term = days(m.buy_date, m.sell_date) < i64::from(limit);
            }
        }
        (open, matched)
    }

    fn price(h: &Holding<'_>) -> Option<f64> {
        h.price.map(|p| rupees(p.price))
    }
}

impl Strategy for Market {
    /// Open position: the cost of the lots still held. Wholly sold, or closed: the cost of
    /// every lot ever bought, for the gains of the past.
    fn invested(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Option<f64>> {
        let (lots, sells) = Self::lots(h.txns)?;
        if lots.is_empty() {
            return Ok(Some(0.0));
        }
        let (open, _) = self.open(h, cx, &lots, &sells, None);
        if open.is_empty() || !h.asset.is_active {
            return Ok(Some(py_sum(lots.iter().map(|l| l.buy_amount))));
        }
        let cost = py_sum(open.iter().map(|o| o.cost));
        Ok(Some(if cost > 0.0 { cost } else { 0.0 }))
    }

    fn current_value(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Option<f64>> {
        let Some(price) = h.price.filter(|p| p.price.0 > 0) else {
            return Ok(None);
        };
        let units = total_units(h.txns);
        if units <= 0.0 {
            return Ok(None);
        }
        Ok(Some(py_round(units * rupees(price.price), 2)))
    }

    /// Every real payment; none when more units were sold than ever bought, since a sale
    /// whose purchase was never recorded would count as pure profit.
    fn portfolio_cashflows(&self, h: &Holding<'_>, _cx: &Context<'_>) -> Result<Vec<(Date, f64)>> {
        if total_units(h.txns) < -UNIT_TOLERANCE {
            return Ok(Vec::new());
        }
        Ok(h.txns
            .iter()
            .filter(|t| !t.kind.is_excluded_from_xirr())
            .map(|t| (t.date, rupees(t.amount)))
            .collect())
    }

    fn open_lots(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<Vec<OpenLotRow>> {
        let (lots, sells) = Self::lots(h.txns)?;
        if lots.is_empty() {
            return Ok(Vec::new());
        }
        let price = Self::price(h);
        let (open, _) = self.open(h, cx, &lots, &sells, price);
        Ok(open
            .into_iter()
            .map(|ol| {
                let gain = ol.unrealised_gain;
                OpenLotRow {
                    lot_id: ol.lot.lot_id.clone(),
                    buy_date: ol.lot.buy_date,
                    units: ol.units_remaining,
                    buy_price_per_unit: ol.lot.buy_price_per_unit,
                    buy_amount_inr: ol.cost,
                    current_price: price.unwrap_or(0.0),
                    current_value: price.map_or(0.0, |p| p * ol.units_remaining),
                    holding_days: ol.holding_days,
                    is_short_term: ol.is_short_term,
                    unrealised_gain: gain.unwrap_or(0.0),
                    unrealised_gain_pct: match gain {
                        Some(g) if g != 0.0 && ol.cost > 0.0 => g / ol.cost * 100.0,
                        _ => 0.0,
                    },
                }
            })
            .collect())
    }

    /// Matched by the class default alone, as the Python lots page shows them.
    fn matched_sells(&self, h: &Holding<'_>) -> Result<Vec<LotMatch>> {
        let (lots, sells) = Self::lots(h.txns)?;
        Ok(match_lots(&lots, &sells, self.stcg_days))
    }

    /// Adds the lot breakdown, the price and the units held to the common figures.
    fn compute(&self, h: &Holding<'_>, cx: &Context<'_>) -> Result<AssetReturns> {
        let base = base_compute(self, h, cx)?;
        let units = total_units(h.txns);
        let price = Self::price(h);
        let invested = base.invested;
        let avg_price = match invested {
            Some(i) if units > 0.0 && i != 0.0 => Some(i / units),
            _ => None,
        };
        let (lots, sells) = Self::lots(h.txns)?;
        let (open, matched) = if lots.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            self.open(h, cx, &lots, &sells, price)
        };
        let unrealised = |short: bool| {
            py_sum(
                open.iter()
                    .filter(|o| o.is_short_term == short)
                    .map(|o| o.unrealised_gain.unwrap_or(0.0)),
            )
        };
        let realised =
            (!lots.is_empty() && !sells.is_empty()).then(|| gains_summary(&[], &matched));
        let mut message = base.message.clone();
        if units < -UNIT_TOLERANCE {
            message = Some(
                "Sold more units than were bought. Add the missing purchase to see profit and XIRR."
                    .into(),
            );
        }
        let mut growth = None;
        let counted: Vec<&Stored<Txn>> = h
            .txns
            .iter()
            .filter(|t| !t.kind.is_excluded_from_xirr())
            .collect();
        if let (Some(i), Some(c)) = (invested, base.current_value)
            && !counted.is_empty()
            && i > 0.0
            && c != 0.0
        {
            let oldest = counted.iter().map(|t| t.date).min().unwrap_or(cx.today);
            #[allow(clippy::cast_precision_loss)] // days fit in f64 exactly
            let years = days(oldest, cx.today) as f64 / 365.0;
            growth = cagr(i, c, years);
            // Python stops on a complex or overflowing rate, and the holding is left out.
            if growth.is_none() && years > 0.0 {
                return Err(ReturnsError::NoAnswer("growth rate"));
            }
        }
        Ok(AssetReturns {
            total_units: (units > 0.0).then_some(units),
            avg_price,
            current_price: price,
            st_unrealised_gain: (!open.is_empty()).then(|| unrealised(true)),
            lt_unrealised_gain: (!open.is_empty()).then(|| unrealised(false)),
            st_realised_gain: realised.map(|g| g.st_realised),
            lt_realised_gain: realised.map(|g| g.lt_realised),
            alltime_pnl: alltime_pnl(self, h, cx, base.current_value)?,
            message,
            cagr: growth,
            price_is_stale: h.price.map(|p| p.is_stale),
            price_fetched_at: h.price.map(|p| py_isoformat(p.fetched_at)),
            ..base
        })
    }
}
