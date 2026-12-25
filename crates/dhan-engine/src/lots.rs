//! Tax lots: building them from transactions, matching sales against them (FIFO, or the lot a
//! sale names), and unrealised gains. Ported from `app/engine/lot_engine.py` and
//! `app/engine/lot_helper.py`.

use std::collections::HashMap;

use dhan_domain::{Txn, py_sum};
use jiff::civil::{Date, date};

/// Bought on or before this day, listed equity may use its 31 January 2018 price as cost
/// (s.112A grandfathering).
pub const GRANDFATHERING_CUTOFF: Date = date(2018, 1, 31);

/// One purchase still (partly) held. Rupees as floats, as in Python.
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub lot_id: String,
    pub buy_date: Date,
    pub units: f64,
    pub buy_price_per_unit: f64,
    pub buy_amount: f64,
}

/// One sale. `lot_id` pins it to a lot (Fidelity statements name the lot); otherwise FIFO.
#[derive(Clone, Debug, PartialEq)]
pub struct Sell {
    pub date: Date,
    pub units: f64,
    pub amount: f64,
    pub lot_id: Option<String>,
}

/// Part of a sale matched against one lot.
#[derive(Clone, Debug, PartialEq)]
pub struct LotMatch {
    pub lot_id: String,
    pub sell_date: Date,
    pub buy_date: Date,
    pub units_sold: f64,
    pub units_remaining: f64,
    pub buy_price_per_unit: f64,
    pub sell_price_per_unit: f64,
    pub realised_gain: f64,
    pub is_short_term: bool,
}

/// Transactions the lot engine cannot use.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum LotError {
    /// Units that are not a number or infinite (only bad data or a hostile file has them).
    #[error("transaction {txn_id} has units that are not a finite number")]
    NonFiniteUnits { txn_id: i64 },
    /// Rows sharing a lot ID add up to no units, so the lot has no price per unit (Python
    /// stops with a division by zero here).
    #[error("the rows of lot {lot_id:?} add up to no units")]
    EmptyLot { lot_id: String },
}

/// Lots and sales from a holding's transactions, in date order (rows on one date keep their
/// order, which decides FIFO order). Purchases, SIPs, contributions, vests, bonuses and
/// switch-ins make lots (a bonus at zero cost); rows that share a lot ID are one lot (Fidelity
/// splits a vest across rows). Sales, redemptions, withdrawals and switch-outs are sales.
/// Rows without units are skipped. A lot without an ID of its own is named after its
/// transaction's ID, as in Python.
pub fn build_lots_sells<'a>(
    txns: impl IntoIterator<Item = &'a Txn>,
) -> Result<(Vec<Lot>, Vec<Sell>), LotError> {
    let mut sorted: Vec<&Txn> = txns.into_iter().collect();
    sorted.sort_by_key(|t| t.date); // stable, like Python's sorted
    let mut lots: Vec<Lot> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut sells = Vec::new();
    for t in sorted {
        let Some(units) = t.units.filter(|u| *u != 0.0) else {
            continue;
        };
        if !units.is_finite() {
            return Err(LotError::NonFiniteUnits { txn_id: t.id });
        }
        #[allow(clippy::cast_precision_loss)] // paise far below 2^53
        let rupees = (t.amount.0 as f64 / 100.0).abs();
        let lot_id = t.lot_id.as_deref().filter(|s| !s.is_empty());
        if t.kind.adds_units() {
            let bonus = t.kind == dhan_domain::TxnType::Bonus;
            let amount = if bonus { 0.0 } else { rupees };
            if let Some(&i) = lot_id.and_then(|id| by_id.get(id)) {
                let same = &mut lots[i];
                same.units += units;
                same.buy_amount += amount;
                if same.units == 0.0 {
                    return Err(LotError::EmptyLot {
                        lot_id: same.lot_id.clone(),
                    });
                }
                same.buy_price_per_unit = same.buy_amount / same.units;
                continue;
            }
            let lot = Lot {
                lot_id: lot_id.map_or_else(|| t.id.to_string(), str::to_owned),
                buy_date: t.date,
                units,
                buy_price_per_unit: if bonus { 0.0 } else { rupees / units },
                buy_amount: amount,
            };
            by_id.insert(lot.lot_id.clone(), lots.len());
            lots.push(lot);
        } else if t.kind.sells_units() {
            sells.push(Sell {
                date: t.date,
                units,
                amount: rupees,
                lot_id: t.lot_id.clone(),
            });
        }
    }
    Ok((lots, sells))
}

/// Matches each sale against the lot it names, or against the earliest lots first when it
/// names none or a lot that is not there. Units a sale cannot find are dropped, as in Python.
pub fn match_lots(lots: &[Lot], sells: &[Sell], stcg_days: u32) -> Vec<LotMatch> {
    run_matching(lots, sells, stcg_days, true)
}

/// Matches every sale against the earliest lots first, ignoring any lot a sale names.
pub fn match_lots_fifo(lots: &[Lot], sells: &[Sell], stcg_days: u32) -> Vec<LotMatch> {
    run_matching(lots, sells, stcg_days, false)
}

fn run_matching(
    lots: &[Lot],
    sells: &[Sell],
    stcg_days: u32,
    honour_lot_id: bool,
) -> Vec<LotMatch> {
    // As in Python's dicts: a repeated lot ID keeps the last lot's units and fields.
    let mut remaining: HashMap<&str, f64> = HashMap::new();
    let mut index: HashMap<&str, &Lot> = HashMap::new();
    for lot in lots {
        remaining.insert(&lot.lot_id, lot.units);
        index.insert(&lot.lot_id, lot);
    }
    let mut fifo: Vec<&Lot> = lots.iter().collect();
    fifo.sort_by_key(|l| l.buy_date);
    let fifo: Vec<&str> = fifo.iter().map(|l| l.lot_id.as_str()).collect();
    // Lots before this index are used up. Units only go down, so FIFO can start here instead
    // of rescanning from the first lot for every sale (Python's loop is quadratic).
    let mut first_open = 0;

    let mut matches = Vec::new();
    for sell in sells {
        debug_assert!(sell.units.is_finite(), "sales come from build_lots_sells");
        while first_open < fifo.len()
            && remaining.get(fifo[first_open]).copied().unwrap_or(0.0) <= 0.0
        {
            first_open += 1;
        }
        let mut to_sell = sell.units;
        let sell_price = if sell.units > 0.0 {
            sell.amount / sell.units
        } else {
            0.0
        };
        let pinned = sell
            .lot_id
            .as_deref()
            .filter(|id| honour_lot_id && !id.is_empty() && index.contains_key(id));
        let order: &[&str] = match &pinned {
            Some(id) => std::slice::from_ref(id),
            None => &fifo[first_open..],
        };
        for &lot_id in order {
            if to_sell <= 0.0 {
                break;
            }
            let avail = remaining.get(lot_id).copied().unwrap_or(0.0);
            if avail <= 0.0 {
                continue;
            }
            let lot = index[lot_id];
            // Python's min(avail, to_sell): the first unless the second is smaller.
            let consumed = if to_sell < avail { to_sell } else { avail };
            let left = avail - consumed;
            remaining.insert(lot_id, left);
            to_sell -= consumed;
            let holding_days = i64::from((sell.date - lot.buy_date).get_days());
            matches.push(LotMatch {
                lot_id: lot_id.to_owned(),
                sell_date: sell.date,
                buy_date: lot.buy_date,
                units_sold: consumed,
                units_remaining: left,
                buy_price_per_unit: lot.buy_price_per_unit,
                sell_price_per_unit: sell_price,
                realised_gain: sell_price * consumed - lot.buy_price_per_unit * consumed,
                is_short_term: holding_days < i64::from(stcg_days),
            });
        }
    }
    matches
}

/// Unrealised position of a whole lot at `current_price` on `as_of`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unrealised {
    pub current_value: f64,
    pub unrealised_gain: f64,
    pub holding_days: i64,
    pub is_short_term: bool,
}

pub fn lot_unrealised(lot: &Lot, current_price: f64, stcg_days: u32, as_of: Date) -> Unrealised {
    let holding_days = i64::from((as_of - lot.buy_date).get_days());
    let current_value = lot.units * current_price;
    Unrealised {
        current_value,
        unrealised_gain: current_value - lot.buy_amount,
        holding_days,
        is_short_term: holding_days < i64::from(stcg_days),
    }
}

/// Cost per unit for tax: for a lot bought on or before 31 January 2018, the higher of its
/// price and that day's price when known.
pub fn tax_cost_basis(lot: &Lot, jan31_2018_price: Option<f64>) -> f64 {
    match jan31_2018_price {
        // Python's max(price, p): the first unless the second is larger.
        Some(p) if lot.buy_date <= GRANDFATHERING_CUTOFF && p > lot.buy_price_per_unit => p,
        _ => lot.buy_price_per_unit,
    }
}

/// An open lot's share in [`gains_summary`]: whether it is short term, and its unrealised
/// gain when a price is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenLotGain {
    pub is_short_term: bool,
    pub unrealised_gain: Option<f64>,
}

/// Short- and long-term gains of a holding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GainsSummary {
    pub st_unrealised: f64,
    pub lt_unrealised: f64,
    pub st_realised: f64,
    pub lt_realised: f64,
}

/// Adds up open lots' unrealised gains and matched sales' realised gains by holding period.
/// Each match carries its own short/long-term flag (Python recomputes it only for matches
/// that lack one, which `match_lots` never produces).
pub fn gains_summary(open_lots: &[OpenLotGain], matches: &[LotMatch]) -> GainsSummary {
    // Python adds the unrealised gains with sum() and the realised ones with +=.
    let unrealised = |short: bool| {
        py_sum(
            open_lots
                .iter()
                .filter(|l| l.is_short_term == short)
                .filter_map(|l| l.unrealised_gain),
        )
    };
    let mut s = GainsSummary {
        st_unrealised: unrealised(true),
        lt_unrealised: unrealised(false),
        ..GainsSummary::default()
    };
    for m in matches {
        if m.is_short_term {
            s.st_realised += m.realised_gain;
        } else {
            s.lt_realised += m.realised_gain;
        }
    }
    s
}
