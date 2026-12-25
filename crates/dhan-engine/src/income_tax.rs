//! Slab tax, the Section 87A rebate, surcharge and cess. Ported from
//! `app/engine/income_tax.py`. Rupees as `f64`, operations in Python's order.

use dhan_domain::{AssetType, Paise, py_min};
use dhan_rules::RegimeRules;
use jiff::civil::Date;

fn rupees(p: Paise) -> f64 {
    p.to_rupees_f64()
}

/// Tax and the marginal rate (the rate of the slab holding the top of the income).
pub fn slab_tax(income: f64, rules: &RegimeRules) -> (f64, f64) {
    let (mut tax, mut marginal, mut prev_cap) = (0.0, 0.0, 0.0);
    for band in &rules.slabs {
        let Some(top) = band.up_to.map(rupees) else {
            if income > prev_cap {
                tax += (income - prev_cap) * band.rate_pct / 100.0;
                marginal = band.rate_pct;
            }
            break;
        };
        if income <= prev_cap {
            break;
        }
        let band_top = py_min(income, top);
        tax += (band_top - prev_cap) * band.rate_pct / 100.0;
        if income > prev_cap {
            marginal = band.rate_pct;
        }
        prev_cap = top;
    }
    (tax, marginal)
}

/// The tax-free slab; 0 when the first slab is taxed.
#[allow(clippy::float_cmp)] // Python tests `rate_pct == 0`
pub fn basic_exemption(rules: &RegimeRules) -> f64 {
    match rules.slabs.first() {
        Some(first) if first.rate_pct == 0.0 => first.up_to.map_or(0.0, rupees),
        _ => 0.0,
    }
}

/// Surcharge on `tax` at the rate of the band `total_income` falls in; on capital gains the
/// rate is capped where the band says so.
pub fn surcharge(tax: f64, total_income: f64, rules: &RegimeRules, capital_gains: bool) -> f64 {
    let mut rate = 0.0;
    let mut cap = None;
    for band in &rules.surcharge {
        if total_income > rupees(band.income_above) {
            rate = band.rate_pct;
            cap = band.cap_pct_for_capital_gains;
        } else {
            break;
        }
    }
    if capital_gains
        && rate > 0.0
        && let Some(cap) = cap
    {
        rate = py_min(rate, cap);
    }
    tax * rate / 100.0
}

/// Section 87A: the whole tax, up to the limit, when total income is within the threshold.
pub fn rebate_87a(total_income: f64, tax_before_rebate: f64, rules: &RegimeRules) -> f64 {
    match &rules.rebate_87a {
        Some(r) if total_income <= rupees(r.income_threshold) => {
            py_min(tax_before_rebate, rupees(r.max_rebate))
        }
        _ => 0.0,
    }
}

/// The steps of an income-tax computation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaxComputation {
    pub taxable_income: f64,
    pub tax_before_rebate: f64,
    pub rebate_87a: f64,
    pub tax_after_rebate: f64,
    pub surcharge: f64,
    pub cess: f64,
    pub total_tax: f64,
    pub marginal_rate_pct: f64,
}

/// Slab tax, then the 87A rebate, surcharge and cess.
pub fn income_tax(total_income: f64, rules: &RegimeRules) -> TaxComputation {
    let (before, marginal) = slab_tax(total_income, rules);
    let rebate = rebate_87a(total_income, before, rules);
    let after = before - rebate;
    let surcharge = surcharge(after, total_income, rules, false);
    let cess = (after + surcharge) * rules.cess_pct / 100.0;
    TaxComputation {
        taxable_income: total_income,
        tax_before_rebate: before,
        rebate_87a: rebate,
        tax_after_rebate: after,
        surcharge,
        cess,
        total_tax: after + surcharge + cess,
        marginal_rate_pct: marginal,
    }
}

/// Surcharge (capped for capital gains), cess and the total on a capital-gains tax.
pub fn capital_gains_tax(cg_tax: f64, total_income: f64, rules: &RegimeRules) -> (f64, f64, f64) {
    let surcharge = surcharge(cg_tax, total_income, rules, true);
    let cess = (cg_tax + surcharge) * rules.cess_pct / 100.0;
    (surcharge, cess, cg_tax + surcharge + cess)
}

/// Section 112A's yearly exemption on listed-equity long-term gains (Python's constant; the
/// ITR reads the year's own figure from the rules).
pub const LTCG_EXEMPTION_LIMIT: f64 = 125_000.0;

/// Taxable long-term gain and the exemption used, for an asset type that can use the 112A
/// exemption (Indian shares and mutual funds) and a positive gain.
pub fn apply_ltcg_exemption(lt_gain: f64, asset_type: AssetType) -> (f64, f64) {
    if !matches!(asset_type, AssetType::StockIn | AssetType::Mf) || lt_gain <= 0.0 {
        return (lt_gain, 0.0);
    }
    let exemption = py_min(lt_gain, LTCG_EXEMPTION_LIMIT);
    (lt_gain - exemption, exemption)
}

/// Days held, and whether that is short term (fewer than `stcg_days`).
pub fn classify_holding(buy: Date, sell: Date, stcg_days: u32) -> (i64, bool) {
    let days = i64::from((sell - buy).get_days());
    (days, days < i64::from(stcg_days))
}

/// The next advance-tax instalment date (15 June, September, December, March) in the
/// financial year of `today`; `None` once 15 March has passed.
pub fn next_advance_tax_date(today: Date) -> Option<Date> {
    let start = if today.month() >= 4 {
        today.year()
    } else {
        today.year() - 1
    };
    [
        (start, 6),
        (start, 9),
        (start, 12),
        (start.saturating_add(1), 3),
    ]
    .into_iter()
    .filter_map(|(y, m)| Date::new(y, m, 15).ok()) // fails only beyond year 9999
    .find(|d| *d >= today)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // Ported from tests/unit/test_tax_engine.py.
    #[test]
    fn holding_periods() {
        for (buy, sell, days, want_days, short) in [
            (date(2023, 1, 1), date(2023, 12, 31), 365, 364, true),
            (date(2023, 1, 1), date(2024, 1, 1), 365, 365, false),
            (date(2023, 1, 1), date(2024, 12, 30), 730, 729, true),
            (date(2023, 1, 1), date(2025, 1, 2), 730, 732, false),
            (date(2022, 1, 1), date(2024, 12, 30), 1095, 1094, true),
            (date(2022, 1, 1), date(2025, 1, 2), 1095, 1097, false),
            (date(2023, 1, 1), date(2023, 6, 1), 365, 151, true),
            (date(2022, 1, 1), date(2023, 6, 1), 365, 516, false),
        ] {
            assert_eq!(
                classify_holding(buy, sell, days),
                (want_days, short),
                "{buy} {sell}"
            );
        }
    }

    #[test]
    fn ltcg_exemption() {
        assert_eq!(
            apply_ltcg_exemption(100_000.0, AssetType::StockIn),
            (0.0, 100_000.0)
        );
        assert_eq!(
            apply_ltcg_exemption(200_000.0, AssetType::StockIn),
            (75_000.0, LTCG_EXEMPTION_LIMIT)
        );
        assert_eq!(
            apply_ltcg_exemption(125_000.0, AssetType::StockIn),
            (0.0, LTCG_EXEMPTION_LIMIT)
        );
        assert_eq!(apply_ltcg_exemption(200_000.0, AssetType::Mf).0, 75_000.0);
        for t in [AssetType::StockUs, AssetType::Gold, AssetType::RealEstate] {
            assert_eq!(apply_ltcg_exemption(100_000.0, t), (100_000.0, 0.0));
        }
        assert_eq!(
            apply_ltcg_exemption(-5000.0, AssetType::StockIn),
            (-5000.0, 0.0)
        );
    }

    #[test]
    fn advance_tax_dates() {
        assert_eq!(
            next_advance_tax_date(date(2025, 4, 1)),
            Some(date(2025, 6, 15))
        );
        assert_eq!(
            next_advance_tax_date(date(2025, 6, 15)),
            Some(date(2025, 6, 15))
        );
        assert_eq!(
            next_advance_tax_date(date(2025, 12, 16)),
            Some(date(2026, 3, 15))
        );
        assert_eq!(
            next_advance_tax_date(date(2026, 2, 1)),
            Some(date(2026, 3, 15))
        );
        assert_eq!(next_advance_tax_date(date(2026, 3, 16)), None);
        assert_eq!(
            next_advance_tax_date(date(9999, 5, 1)),
            Some(date(9999, 6, 15))
        );
        assert_eq!(next_advance_tax_date(date(9999, 12, 16)), None);
    }
}
