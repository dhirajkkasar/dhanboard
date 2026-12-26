//! Asset allocation, top movers and allocation targets. Ported from
//! `app/engine/allocation.py`.

use dhan_domain::{AssetClass, py_round, py_sum};

/// Classes a target can be set for. Property counts in the shares but has no target: it
/// cannot be bought or sold in small steps.
pub const TARGET_CLASSES: [AssetClass; 3] =
    [AssetClass::Equity, AssetClass::Debt, AssetClass::Gold];

/// One class's share of the total.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassShare {
    pub asset_class: AssetClass,
    pub value: f64,
    pub pct_of_total: f64,
}

/// Values per class, in the order classes first appear.
fn grouped(entries: impl IntoIterator<Item = (AssetClass, f64)>) -> Vec<(AssetClass, f64)> {
    let mut out: Vec<(AssetClass, f64)> = Vec::new();
    for (class, value) in entries {
        match out.iter_mut().find(|g| g.0 == class) {
            Some(g) => g.1 += value,
            None => out.push((class, 0.0 + value)),
        }
    }
    out
}

/// The total, and each class with a positive value as a share of it (4 decimals), largest
/// first. A total of zero or less gives no shares and a total of 0.
pub fn allocation(entries: impl IntoIterator<Item = (AssetClass, f64)>) -> (f64, Vec<ClassShare>) {
    let groups = grouped(entries);
    let total = py_sum(groups.iter().map(|g| g.1));
    if total <= 0.0 || !total.is_finite() {
        return (0.0, Vec::new());
    }
    let mut shares: Vec<ClassShare> = groups
        .iter()
        .filter(|g| g.1 > 0.0)
        .map(|&(asset_class, value)| ClassShare {
            asset_class,
            value,
            pct_of_total: py_round(value / total * 100.0, 4),
        })
        .collect();
    shares.sort_by(|a, b| {
        b.value
            .partial_cmp(&a.value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    (total, shares)
}

/// The `n` items with the best return (or the worst, when `gainers` is false), leaving out
/// items without one. Ties keep their order. A return that is not a finite number counts as
/// none (Python would sort it somewhere unpredictable).
pub fn top_movers<T>(
    items: impl IntoIterator<Item = T>,
    n: usize,
    gainers: bool,
    ret: impl Fn(&T) -> Option<f64>,
) -> Vec<T> {
    let mut valid: Vec<(f64, T)> = items
        .into_iter()
        .filter_map(|i| ret(&i).map(|r| (r, i)))
        .collect();
    valid.sort_by(|a, b| {
        let o = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal);
        if gainers { o.reverse() } else { o }
    });
    valid.into_iter().take(n).map(|(_, i)| i).collect()
}

/// What is wrong with a set of targets (class name, percent), or `None`. A class may be left
/// without one. `band` is the allowed drift in points.
pub fn check_targets(targets: &[(String, i64)], band: i64) -> Option<String> {
    let allowed = TARGET_CLASSES.map(AssetClass::as_str);
    if let Some((unknown, _)) = targets.iter().find(|(c, _)| !allowed.contains(&c.as_str())) {
        // A class of the app is named; anything else sent is not repeated back.
        let named = unknown
            .parse::<AssetClass>()
            .map_or("That class", AssetClass::as_str);
        return Some(format!(
            "{named} cannot have a target; only {} can.",
            allowed.join(", ")
        ));
    }
    if targets.iter().any(|(_, t)| !(0..=100).contains(t)) {
        return Some("Each target must be between 0 and 100.".into());
    }
    if !(1..=20).contains(&band) {
        return Some("Choose a range from 1 to 20 points.".into());
    }
    let total: i64 = targets.iter().map(|(_, t)| t).sum();
    (total > 100).then(|| format!("The targets add up to {total}%. They cannot go over 100%."))
}

/// A class's share against its target, and the money that would bring it back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetRow {
    pub asset_class: AssetClass,
    pub value: f64,
    pub pct: f64,
    pub target_pct: Option<i64>,
    pub drift_pts: Option<f64>,
    pub outside_range: bool,
    /// Money to move into the class (negative: out of it).
    pub move_inr: Option<f64>,
    /// New money to add instead: to the class when below target, to the others when above.
    pub new_money_inr: Option<f64>,
}

/// Each class's share against its target. Target classes come first, then the other classes
/// in the order of `values`; a class with no value and no target is left out.
pub fn compare_with_targets(
    values: &[(AssetClass, f64)],
    targets: &[(AssetClass, i64)],
    band: i64,
) -> Vec<TargetRow> {
    let total = py_sum(values.iter().map(|v| v.1));
    if total <= 0.0 || !total.is_finite() {
        return Vec::new();
    }
    let mut order: Vec<AssetClass> = TARGET_CLASSES.to_vec();
    for (c, _) in values {
        if !order.contains(c) {
            order.push(*c);
        }
    }
    let mut rows = Vec::new();
    for class in order {
        let value = values.iter().find(|v| v.0 == class).map_or(0.0, |v| v.1);
        let target = targets.iter().find(|t| t.0 == class).map(|t| t.1);
        if value == 0.0 && target.is_none() {
            continue;
        }
        let mut row = TargetRow {
            asset_class: class,
            value,
            pct: py_round(value / total * 100.0, 2),
            target_pct: target,
            drift_pts: None,
            outside_range: false,
            move_inr: None,
            new_money_inr: None,
        };
        if let Some(t) = target {
            #[allow(clippy::cast_precision_loss)] // 0..=100
            let (t, band) = (t as f64, band as f64);
            let share = t / 100.0;
            let drift = value / total * 100.0 - t;
            let move_inr = share * total - value;
            let new_money = if move_inr > 0.0 {
                (share < 1.0).then(|| move_inr / (1.0 - share))
            } else {
                (share != 0.0).then(|| value / share - total)
            };
            row.drift_pts = Some(py_round(drift, 2));
            row.outside_range = drift.abs() > band;
            row.move_inr = Some(py_round(move_inr, 2));
            row.new_money_inr = new_money.map(|m| py_round(m, 2));
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use AssetClass::{Debt, Equity, Gold, RealEstate};

    // Ported from tests/unit/test_allocation.py, plus values from the Python engine.
    #[test]
    fn allocation_by_class() {
        assert_eq!(allocation([]), (0.0, vec![]));
        let (total, shares) = allocation([(Equity, 100_000.0)]);
        assert_eq!((total, shares[0].pct_of_total), (100_000.0, 100.0));
        let (_, shares) = allocation([(Equity, 30_000.0), (Equity, 70_000.0), (Debt, 100_000.0)]);
        assert_eq!(
            shares
                .iter()
                .map(|s| (s.asset_class, s.value))
                .collect::<Vec<_>>(),
            [(Equity, 100_000.0), (Debt, 100_000.0)]
        );
        let (_, shares) = allocation([(Gold, 10_000.0), (Equity, 90_000.0), (RealEstate, 0.0)]);
        assert_eq!(
            shares.iter().map(|s| s.asset_class).collect::<Vec<_>>(),
            [Equity, Gold]
        );
        let (total, shares) = allocation([
            (Equity, 123456.78),
            (Debt, 65432.1),
            (Equity, 0.33),
            (Gold, -5.0),
            (RealEstate, 7777777.7),
        ]);
        assert_eq!(total, 7966661.91);
        let got: Vec<(AssetClass, f64, f64)> = shares
            .iter()
            .map(|s| (s.asset_class, s.value, s.pct_of_total))
            .collect();
        assert_eq!(
            got,
            [
                (RealEstate, 7777777.7, 97.6291),
                (Equity, 123457.11, 1.5497),
                (Debt, 65432.1, 0.8213)
            ]
        );
    }

    #[test]
    fn top_and_bottom_movers() {
        let items = [(1, Some(5.0)), (2, Some(20.0)), (3, Some(10.0)), (4, None)];
        assert_eq!(
            top_movers(items, 5, true, |i| i.1)
                .iter()
                .map(|i| i.0)
                .collect::<Vec<_>>(),
            [2, 3, 1]
        );
        let ten: Vec<(i32, Option<f64>)> = (0..10).map(|i| (i, Some(f64::from(i)))).collect();
        assert_eq!(top_movers(ten, 5, true, |i| i.1).len(), 5);
        let losers = [(1, Some(-15.0)), (2, Some(5.0)), (3, Some(-30.0))];
        assert_eq!(
            top_movers(losers, 2, false, |i| i.1)
                .iter()
                .map(|i| i.0)
                .collect::<Vec<_>>(),
            [3, 1]
        );
    }

    fn t(c: &str, v: i64) -> (String, i64) {
        (c.into(), v)
    }

    #[test]
    fn target_checks_word_for_word() {
        assert_eq!(
            check_targets(&[t("EQUITY", 60), t("CASH", 10)], 5).unwrap(),
            "That class cannot have a target; only EQUITY, DEBT, GOLD can."
        );
        assert_eq!(
            check_targets(&[t("REAL_ESTATE", 10)], 5).unwrap(),
            "REAL_ESTATE cannot have a target; only EQUITY, DEBT, GOLD can."
        );
        assert_eq!(
            check_targets(&[t("EQUITY", 160)], 5).unwrap(),
            "Each target must be between 0 and 100."
        );
        assert_eq!(
            check_targets(&[t("EQUITY", 60)], 0).unwrap(),
            "Choose a range from 1 to 20 points."
        );
        assert_eq!(
            check_targets(&[t("EQUITY", 60), t("DEBT", 50)], 5).unwrap(),
            "The targets add up to 110%. They cannot go over 100%."
        );
        assert_eq!(check_targets(&[t("EQUITY", 60), t("DEBT", 40)], 5), None);
    }

    #[test]
    fn targets_match_python() {
        let rows = compare_with_targets(
            &[
                (Equity, 700000.5),
                (Debt, 250000.0),
                (RealEstate, 4000000.0),
            ],
            &[(Equity, 60), (Debt, 30), (Gold, 10)],
            5,
        );
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.asset_class,
                    r.pct,
                    r.drift_pts,
                    r.outside_range,
                    r.move_inr,
                    r.new_money_inr,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    Equity,
                    14.14,
                    Some(-45.86),
                    true,
                    Some(2269999.8),
                    Some(5674999.5)
                ),
                (
                    Debt,
                    5.05,
                    Some(-24.95),
                    true,
                    Some(1235000.15),
                    Some(1764285.93)
                ),
                (
                    Gold,
                    0.0,
                    Some(-10.0),
                    true,
                    Some(495000.05),
                    Some(550000.06)
                ),
                (RealEstate, 80.81, None, false, None, None),
            ]
        );
        let rows = compare_with_targets(
            &[(Equity, 100.0), (Debt, 0.0)],
            &[(Equity, 100), (Debt, 0)],
            5,
        );
        assert_eq!(
            (rows[0].move_inr, rows[0].new_money_inr),
            (Some(0.0), Some(0.0))
        );
        assert_eq!((rows[1].move_inr, rows[1].new_money_inr), (Some(0.0), None));
        assert_eq!(compare_with_targets(&[], &[(Equity, 50)], 5), []);
    }
}
