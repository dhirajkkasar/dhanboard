//! Tax harvesting: which open lots can be sold this year to save tax. Ported from
//! `app/engine/tax_harvest.py`.
//!
//! Indian shares and fund units leave a demat account or folio first-in first-out, so a lot
//! can only be sold together with every older lot. US brokers let the seller pick the lot.

use std::cmp::Ordering;
use std::collections::HashMap;

use dhan_domain::{AssetClass, AssetType, py_round, py_sum};
use jiff::civil::Date;

use crate::capital_gains::{Bucket, bucket_for};

const MIN_AMOUNT: f64 = 1.0;

/// An open lot as the harvesting suggestions see it.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // the flags Python passes, one per tax question
pub struct HarvestLot {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub buy_date: Date,
    pub units: f64,
    /// `None` when there is no price: such lots are left out.
    pub unrealised_gain: Option<f64>,
    pub current_value: f64,
    pub ltcg_exempt_eligible: bool,
    pub is_short_term: bool,
    /// Whether a short-term (or long-term) gain on it is taxed at slab.
    pub stcg_slab: bool,
    pub ltcg_slab: bool,
}

impl HarvestLot {
    fn gain(&self) -> f64 {
        self.unrealised_gain.unwrap_or(0.0)
    }
}

/// What to sell of one asset.
#[derive(Clone, Debug, PartialEq)]
pub struct Sale {
    pub asset_id: i64,
    pub asset_name: String,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub units_to_sell: f64,
    pub sale_value: f64,
}

fn sale(lot: &HarvestLot, units: f64, value: f64) -> Sale {
    Sale {
        asset_id: lot.asset_id,
        asset_name: lot.asset_name.clone(),
        asset_type: lot.asset_type,
        asset_class: lot.asset_class,
        units_to_sell: py_round(units, 3),
        sale_value: py_round(value, 2),
    }
}

/// Held strictly longer than `months` months, as the Act words it: the anniversary is too
/// early. A day past the month's end is the month's last day (31 Jan + 1 month = 28/29 Feb).
fn held_over(buy: Date, months: i32, today: Date) -> bool {
    let index = i32::from(buy.month()) - 1 + months;
    let year = i32::from(buy.year()) + index.div_euclid(12);
    let month = i8::try_from(index.rem_euclid(12) + 1).unwrap_or(1);
    let Ok(year) = i16::try_from(year) else {
        return false;
    };
    let Ok(first) = Date::new(year, month, 1) else {
        return false;
    };
    let day = buy.day().min(first.days_in_month());
    first
        .with()
        .day(day)
        .build()
        .is_ok_and(|anniversary| today > anniversary)
}

/// Lots with a price, of assets that can be sold, grouped by asset in order of first
/// appearance, each group by purchase date (ties keep their order).
fn by_asset(lots: &[HarvestLot]) -> Vec<Vec<&HarvestLot>> {
    let mut groups: Vec<Vec<&HarvestLot>> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    for lot in lots
        .iter()
        // Lots with no units or figures that are not numbers are left out: Python stops with
        // a division by zero on them.
        .filter(|l| {
            l.unrealised_gain.is_some_and(f64::is_finite)
                && l.units.is_finite()
                && l.units > 0.0
                && l.current_value.is_finite()
                && l.asset_type != AssetType::Nps
        })
    {
        let i = *index.entry(lot.asset_id).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[i].push(lot);
    }
    for g in &mut groups {
        g.sort_by_key(|l| l.buy_date);
    }
    groups
}

/// A sale for a gain that the remaining 112A exemption covers.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfitSale {
    pub sale: Sale,
    pub gain: f64,
    pub tax_saved: f64,
}

/// Per asset, the units to sell now for a gain that fits in what is left of the exemption,
/// largest gain first. Each row is an alternative: together they may exceed the exemption.
///
/// `exemption_left` must be a finite number: with anything else there is nothing to suggest.
/// Python stops with a division by zero where a lot's gain is exactly 0 and the exemption is
/// already used up; this then gives the row the lots before it make.
pub fn profit_opportunities(
    lots: &[HarvestLot],
    exemption_left: f64,
    tax_on: impl Fn(f64) -> f64,
    today: Date,
) -> Vec<ProfitSale> {
    if !exemption_left.is_finite() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for asset_lots in by_asset(lots) {
        let (mut units, mut value, mut gain) = (0.0, 0.0, 0.0);
        for lot in &asset_lots {
            if !lot.ltcg_exempt_eligible || !held_over(lot.buy_date, 12, today) {
                break; // selling further would book a taxable gain
            }
            let per_unit = lot.gain() / lot.units;
            let mut take = lot.units;
            if gain + lot.gain() > exemption_left {
                take = (exemption_left - gain) / per_unit;
                let step = if matches!(lot.asset_type, AssetType::StockIn | AssetType::Sgb) {
                    1.0
                } else {
                    1000.0
                };
                // Round the running total down: a unit too many is a taxed unit.
                let running = ((units + take) * step + 1e-6).floor() / step - units;
                take = if running > 0.0 { running } else { 0.0 };
            }
            units += take;
            gain += take * per_unit;
            value += take * lot.current_value / lot.units;
            if take < lot.units {
                break;
            }
        }
        if gain >= MIN_AMOUNT {
            rows.push(ProfitSale {
                sale: sale(asset_lots[0], units, value),
                gain: py_round(gain, 2),
                tax_saved: py_round(tax_on(gain), 2),
            });
        }
    }
    // Python's sorted(reverse=True) is stable and compares with ==, so -0.0 equals 0.0.
    rows.sort_by(|a, b| b.gain.partial_cmp(&a.gain).unwrap_or(Ordering::Equal));
    rows
}

/// Losses per bucket in the order the lots first reach each bucket (a negative loss is a gain).
pub fn losses_by_bucket(lots: &[&HarvestLot]) -> Vec<(Bucket, f64)> {
    let mut out: Vec<(Bucket, f64)> = Vec::new();
    for lot in lots {
        let short = lot.is_short_term;
        let bucket = bucket_for(
            short,
            if short { lot.stcg_slab } else { lot.ltcg_slab },
            lot.ltcg_exempt_eligible,
        );
        match out.iter_mut().find(|o| o.0 == bucket) {
            Some(slot) => slot.1 -= lot.gain(),
            None => out.push((bucket, 0.0 - lot.gain())),
        }
    }
    out
}

/// Python's `-sum(...)`: an empty sum is the integer 0, which stays 0 (not -0.0).
fn neg_sum(values: impl Iterator<Item = f64>) -> f64 {
    let values: Vec<f64> = values.collect();
    if values.is_empty() {
        0.0
    } else {
        -py_sum(values)
    }
}

/// A sale that books a loss.
#[derive(Clone, Debug, PartialEq)]
pub struct LossSale {
    pub sale: Sale,
    pub unrealised_loss: f64,
    pub st_loss: f64,
    pub lt_loss: f64,
    pub tax_saved: f64,
    pub buckets: Vec<(Bucket, f64)>,
}

/// Per asset, the sale that books the largest loss and the tax it saves this year, most
/// tax saved first. `tax_saved_by` takes the losses per bucket.
pub fn loss_opportunities(
    lots: &[HarvestLot],
    tax_saved_by: impl Fn(&[(Bucket, f64)]) -> f64,
) -> Vec<LossSale> {
    let mut rows = Vec::new();
    for asset_lots in by_asset(lots) {
        let chosen: Vec<&HarvestLot> = if matches!(
            asset_lots[0].asset_type,
            AssetType::StockUs | AssetType::Rsu
        ) {
            asset_lots
                .iter()
                .copied()
                .filter(|l| l.gain() < 0.0)
                .collect()
        } else {
            let (mut running, mut lowest, mut upto) = (0.0, 0.0, 0);
            for (n, lot) in asset_lots.iter().enumerate() {
                running += lot.gain();
                if running < lowest {
                    lowest = running;
                    upto = n + 1;
                }
            }
            asset_lots[..upto].to_vec()
        };
        let loss = neg_sum(chosen.iter().map(|l| l.gain()));
        if loss < MIN_AMOUNT {
            continue;
        }
        let st = neg_sum(chosen.iter().filter(|l| l.is_short_term).map(|l| l.gain()));
        let buckets = losses_by_bucket(&chosen);
        rows.push(LossSale {
            sale: sale(
                chosen[0],
                py_sum(chosen.iter().map(|l| l.units)),
                py_sum(chosen.iter().map(|l| l.current_value)),
            ),
            unrealised_loss: py_round(loss, 2),
            st_loss: py_round(st, 2),
            lt_loss: py_round(loss - st, 2),
            tax_saved: py_round(tax_saved_by(&buckets), 2),
            buckets,
        });
    }
    // Python compares the (tax_saved, loss) tuples with ==: -0.0 ties with 0.0 (a tax saving
    // rounded from float noise is often -0.0), and then the larger loss goes first.
    let desc = |x: f64, y: f64| y.partial_cmp(&x).unwrap_or(Ordering::Equal);
    rows.sort_by(|a, b| {
        desc(a.tax_saved, b.tax_saved).then(desc(a.unrealised_loss, b.unrealised_loss))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn lot(asset_id: i64, units: f64, gain: f64) -> HarvestLot {
        HarvestLot {
            asset_id,
            asset_name: format!("Asset {asset_id}"),
            asset_type: AssetType::StockIn,
            asset_class: AssetClass::Equity,
            buy_date: date(2023, 1, 1),
            units,
            unrealised_gain: Some(gain),
            current_value: 1000.0,
            ltcg_exempt_eligible: true,
            is_short_term: false,
            stcg_slab: false,
            ltcg_slab: false,
        }
    }

    #[test]
    fn a_tax_saving_of_minus_zero_ties_with_zero() {
        // Asset 1 saves 0.0, asset 2 -0.0 with a larger loss: as in Python, asset 2 first.
        let lots = [lot(1, 10.0, -51.76), lot(2, 10.0, -17225.9)];
        let rows = loss_opportunities(&lots, |b| if b[0].1 > 1000.0 { -0.0 } else { 0.0 });
        assert_eq!(
            rows.iter().map(|r| r.sale.asset_id).collect::<Vec<_>>(),
            [2, 1]
        );
    }

    #[test]
    fn lots_without_units_are_left_out() {
        let lots = [lot(1, 0.0, -500.0), lot(2, f64::NAN, -500.0)];
        assert_eq!(loss_opportunities(&lots, |_| 0.0), []);
        assert_eq!(
            profit_opportunities(&lots, f64::NAN, |g| g, date(2025, 6, 1)),
            []
        );
    }

    #[test]
    fn held_over_is_strictly_after_the_anniversary() {
        assert!(!held_over(date(2024, 1, 31), 12, date(2025, 1, 31)));
        assert!(held_over(date(2024, 1, 31), 12, date(2025, 2, 1)));
        assert!(!held_over(date(2024, 2, 29), 12, date(2025, 2, 28)));
        assert!(held_over(date(2024, 2, 29), 12, date(2025, 3, 1)));
        assert!(!held_over(date(2024, 12, 15), 2, date(2025, 2, 15)));
    }
}
