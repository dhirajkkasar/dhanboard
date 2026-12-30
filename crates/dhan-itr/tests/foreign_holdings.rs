//! Ported from the Python tests of foreign holdings and their Schedule FA values. Made-up
//! shares only.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::format_push_string)]

use std::sync::atomic::{AtomicI64, Ordering};

use dhan_domain::{Paise, Txn, TxnType};
use dhan_itr::foreign::{
    MarketHistory, country_code, detect_foreign_holding, parse_sbi_rates, value_holding, value_lots,
};
use jiff::ToSpan;
use jiff::civil::{Date, date};

const FY: &str = "2025-26";

/// Every transaction has its own id, as in the store.
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn d(day: &str) -> Date {
    day.parse().unwrap()
}

fn t(day: &str, kind: TxnType, units: f64, rupees: f64) -> Txn {
    let sign = if matches!(kind, TxnType::Sell | TxnType::SwitchOut) {
        1.0
    } else {
        -1.0
    };
    #[allow(clippy::cast_possible_truncation)]
    let paise = (sign * rupees * 100.0) as i64;
    Txn {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        txn_id: format!("{day}{kind:?}{units}"),
        asset_id: 1,
        kind,
        date: d(day),
        units: Some(units),
        price_per_unit: None,
        forex_rate: None,
        amount: Paise(paise),
        charges: Paise::ZERO,
        lot_id: None,
        notes: None,
    }
}

fn detect(txns: &[Txn]) -> Option<dhan_itr::foreign::ForeignHolding> {
    detect_foreign_holding(1, "ACME", Some("ACME"), txns, FY).unwrap()
}

#[test]
fn held_shares_are_found() {
    let h = detect(&[t("2023-03-01", TxnType::Vest, 10.0, 1_000.0)]).unwrap();
    assert_eq!(
        (
            h.units_opening,
            h.units_closing,
            h.initial_inr,
            h.first_acquired
        ),
        (10.0, 10.0, 1_000.0, d("2023-03-01"))
    );
    let h = detect(&[
        t("2025-09-15", TxnType::Vest, 5.0, 500.0),
        t("2025-09-15", TxnType::Sell, 5.0, 510.0),
    ])
    .unwrap();
    assert_eq!((h.units_closing, h.gross_proceeds_inr), (0.0, 510.0));
    let h = detect(&[
        t("2023-03-01", TxnType::Vest, 10.0, 1_000.0),
        t("2024-06-01", TxnType::Sell, 4.0, 800.0),
        t("2025-03-01", TxnType::Vest, 5.0, 900.0),
    ])
    .unwrap();
    assert_eq!(
        (h.units_opening, h.units_closing, h.initial_inr),
        (6.0, 11.0, 1_500.0)
    );
    assert_eq!(
        detect(&[
            t("2023-03-01", TxnType::Vest, 5.0, 500.0),
            t("2024-12-31", TxnType::Sell, 5.0, 600.0)
        ]),
        None
    );
    assert_eq!(detect(&[t("2026-03-16", TxnType::Vest, 5.0, 500.0)]), None);
    for (name, code) in [
        ("UNITED STATES OF AMERICA", "2"),
        ("CANADA", "1"),
        ("RUSSIA", "8"),
        ("united kingdom", "44"),
        ("SOUTH KOREA", "82"),
    ] {
        assert_eq!(country_code(name, "2026-27").unwrap(), code);
    }
}

/// `value` every day from 20 Dec 2024 for 377 days, then the given days changed.
fn days(value: f64, changes: &[(&str, f64)]) -> Vec<(Date, f64)> {
    let first = date(2024, 12, 20);
    let mut out: Vec<(Date, f64)> = (0..377)
        .map(|i| (first.checked_add(i.days()).unwrap(), value))
        .collect();
    out.extend(changes.iter().map(|(day, v)| (d(day), *v)));
    out
}

fn market(closes: Vec<(Date, f64)>) -> MarketHistory {
    MarketHistory {
        closes,
        ..MarketHistory::default()
    }
}

fn buy(day: &str, units: f64) -> Txn {
    t(day, TxnType::Buy, units, 1.0)
}

#[test]
fn peak_and_closing_in_rupees() {
    let v = value_holding(
        &[buy("2024-01-01", 10.0)],
        FY,
        &market(days(10.0, &[("2025-03-03", 12.0), ("2025-06-02", 11.9)])),
        &days(80.0, &[("2025-06-02", 90.0)]),
    )
    .unwrap();
    assert_eq!(
        (v.peak_inr, v.peak_on, v.closing_inr),
        (
            10.0 * 11.9 * 90.0,
            Some(d("2025-06-02")),
            10.0 * 10.0 * 80.0
        )
    );
    let txns = [
        buy("2024-01-01", 10.0),
        t("2025-02-01", TxnType::Sell, 6.0, 1.0),
        t("2025-08-01", TxnType::Vest, 3.0, 1.0),
    ];
    let v = value_holding(
        &txns,
        FY,
        &market(days(10.0, &[("2025-01-15", 11.0), ("2025-05-05", 20.0)])),
        &days(80.0, &[]),
    )
    .unwrap();
    assert_eq!(
        (v.peak_inr, v.peak_on, v.closing_inr),
        (10.0 * 11.0 * 80.0, Some(d("2025-01-15")), 7.0 * 10.0 * 80.0)
    );
    let same_day = [
        t("2025-09-15", TxnType::Vest, 5.0, 1.0),
        t("2025-09-15", TxnType::Sell, 5.0, 1.0),
    ];
    let v = value_holding(&same_day, FY, &market(days(10.0, &[])), &days(80.0, &[])).unwrap();
    assert_eq!((v.peak_inr, v.closing_inr), (4000.0, 0.0));
    let outside = [
        buy("2024-01-01", 10.0),
        t("2024-06-01", TxnType::Sell, 8.0, 1.0),
        buy("2026-01-05", 50.0),
    ];
    let v = value_holding(&outside, FY, &market(days(10.0, &[])), &days(80.0, &[])).unwrap();
    assert_eq!((v.peak_inr, v.closing_inr), (1600.0, 1600.0));
    let gap = |v: f64, last: f64| {
        let mut out: Vec<_> = days(v, &[])
            .into_iter()
            .filter(|(day, _)| *day != d("2025-12-31") && *day != d("2025-12-30"))
            .collect();
        out.push((d("2025-12-29"), last));
        out
    };
    let v = value_holding(
        &[buy("2024-01-01", 1.0)],
        FY,
        &market(gap(10.0, 11.0)),
        &gap(80.0, 81.0),
    )
    .unwrap();
    assert_eq!(v.closing_inr, 11.0 * 81.0);
}

#[test]
fn dividends_splits_and_missing_data() {
    let history = MarketHistory {
        dividends: vec![
            (d("2025-03-10"), 1.0),
            (d("2025-06-10"), 2.0),
            (d("2024-12-24"), 9.0),
        ],
        ..market(days(10.0, &[]))
    };
    let v = value_holding(
        &[buy("2024-01-01", 10.0), buy("2025-06-10", 5.0)],
        FY,
        &history,
        &days(80.0, &[]),
    )
    .unwrap();
    assert_eq!(v.dividends_inr, 30.0 * 80.0);
    let split = MarketHistory {
        splits: vec![d("2026-03-01")],
        ..market(days(10.0, &[]))
    };
    let err = value_holding(&[buy("2024-01-01", 1.0)], FY, &split, &days(80.0, &[]))
        .unwrap_err()
        .to_string();
    assert!(err.contains("split"), "{err}");
    let old_split = MarketHistory {
        splits: vec![d("2024-06-01")],
        ..market(days(10.0, &[]))
    };
    assert!(value_holding(&[buy("2024-01-01", 1.0)], FY, &old_split, &days(80.0, &[])).is_ok());
    let early: Vec<_> = days(80.0, &[])
        .into_iter()
        .filter(|(day, _)| *day < d("2025-11-01"))
        .collect();
    let err = value_holding(
        &[buy("2024-01-01", 1.0)],
        FY,
        &market(days(10.0, &[])),
        &early,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("exchange rate"), "{err}");
    let err = value_holding(
        &[buy("2024-01-01", 1.0)],
        FY,
        &market(early.clone()),
        &days(80.0, &[]),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("price"), "{err}");
    let late: Vec<_> = days(10.0, &[])
        .into_iter()
        .filter(|(day, _)| *day > d("2025-06-01"))
        .collect();
    assert_eq!(
        value_holding(
            &[buy("2025-07-01", 1.0)],
            FY,
            &market(late),
            &days(80.0, &[])
        )
        .unwrap()
        .closing_inr,
        800.0
    );
}

#[test]
fn sbi_rates_skip_blank_and_misread_days() {
    let mut csv = String::from("DATE,PDF FILE,TT BUY,TT SELL\n");
    for (i, r) in ["85.1", "85.2", "0.0", "85.3", "8.53", "853.0", "", "85.4"]
        .iter()
        .enumerate()
    {
        csv.push_str(&format!("2025-01-{:02} 09:00,x,{r},0\n", i + 1));
    }
    let want = vec![
        (d("2025-01-01"), 85.1),
        (d("2025-01-02"), 85.2),
        (d("2025-01-04"), 85.3),
        (d("2025-01-08"), 85.4),
    ];
    assert_eq!(parse_sbi_rates(&csv).unwrap(), want);
    assert!(
        parse_sbi_rates("<html>moved</html>")
            .unwrap_err()
            .to_string()
            .contains("exchange rate")
    );
}

/// A vesting with its price in dollars, as a broker's statement gives it.
fn vest(day: &str, units: f64, dollars: f64) -> Txn {
    Txn {
        price_per_unit: Some(dollars),
        forex_rate: Some(80.0),
        ..t(day, TxnType::Vest, units, units * dollars * 80.0)
    }
}

#[test]
fn each_vesting_has_its_own_values() {
    let txns = [
        vest("2025-03-15", 10.0, 100.0),
        vest("2025-09-15", 12.0, 110.0),
    ];
    let rates = days(87.0, &[("2025-03-15", 86.0), ("2025-09-15", 88.0)]);
    let v = value_lots(
        &txns,
        FY,
        &market(days(105.0, &[("2025-11-03", 120.0)])),
        &rates,
    )
    .unwrap();
    let got: Vec<_> = v
        .lots
        .iter()
        .map(|l| {
            (
                l.acquired,
                l.units,
                l.initial_inr,
                l.peak_inr,
                l.closing_inr,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            // SBI's rate of the day, not the 80 the transaction was recorded at.
            (d("2025-03-15"), 10.0, 86_000.0, 104_400.0, 91_350.0),
            (d("2025-09-15"), 12.0, 116_160.0, 125_280.0, 109_620.0),
        ]
    );
    let on = |day: &str| v.days.iter().find(|x| x.0 == d(day)).unwrap().1;
    assert_eq!(v.days.len(), 365);
    assert_eq!(on("2025-01-01"), 0.0);
    assert_eq!(on("2025-11-03"), 22.0 * 120.0 * 87.0);
}

#[test]
fn a_lots_sales_dividends_and_cost_are_its_own() {
    let history = MarketHistory {
        dividends: vec![(d("2025-06-10"), 2.0)],
        ..market(days(10.0, &[]))
    };
    let txns = [
        t("2023-03-01", TxnType::Vest, 10.0, 1_000.0),
        t("2024-06-01", TxnType::Sell, 4.0, 800.0),
        t("2025-03-01", TxnType::Vest, 5.0, 9_000.0),
        t("2025-08-01", TxnType::Sell, 7.0, 1_400.0),
    ];
    let v = value_lots(&txns, FY, &history, &days(80.0, &[])).unwrap();
    let [old, new] = &v.lots[..] else {
        panic!("{v:?}")
    };
    // The four sold before the year are gone; the sale takes the earliest first.
    assert_eq!((old.units, old.initial_inr), (6.0, 600.0));
    assert_eq!((old.closing_inr, old.proceeds_inr), (0.0, 1_200.0));
    assert_eq!((new.closing_inr, new.proceeds_inr), (4.0 * 800.0, 200.0));
    assert_eq!((old.dividends_inr, new.dividends_inr), (960.0, 800.0));
    // Worth its cost on the day it came, though no later close reached it.
    assert_eq!(new.peak_inr, 9_000.0);
    let whole = value_holding(&txns, FY, &history, &days(80.0, &[])).unwrap();
    assert_eq!(whole.closing_inr, new.closing_inr);
    assert_eq!(whole.dividends_inr, old.dividends_inr + new.dividends_inr);

    // Sold before the year, or bought after it: not in the window.
    let outside = [
        t("2023-03-01", TxnType::Vest, 5.0, 500.0),
        t("2024-12-31", TxnType::Sell, 5.0, 600.0),
        t("2026-01-05", TxnType::Vest, 5.0, 500.0),
    ];
    let none = value_lots(&outside, FY, &history, &days(80.0, &[])).unwrap();
    assert_eq!(none.lots, []);
}

#[test]
fn shares_sold_for_tax_the_day_they_vest_are_not_in_the_accounts_balance() {
    let sale = |day: &str, units: f64| Txn {
        price_per_unit: Some(100.0),
        forex_rate: Some(80.0),
        ..t(day, TxnType::Sell, units, units * 8_000.0)
    };
    let txns = [
        vest("2025-03-15", 10.0, 100.0),
        sale("2025-03-15", 4.0),
        sale("2025-06-02", 6.0),
    ];
    let v = value_lots(&txns, FY, &market(days(100.0, &[])), &days(87.0, &[])).unwrap();
    let on = |day: &str| v.days.iter().find(|x| x.0 == d(day)).unwrap().1;
    assert_eq!(on("2025-03-15"), 6.0 * 8_700.0);
    assert_eq!(on("2025-06-01"), 6.0 * 8_700.0);
    assert_eq!(on("2025-06-02"), 0.0);
    let lot = &v.lots[0];
    assert_eq!((lot.initial_inr, lot.peak_inr), (87_000.0, 87_000.0));
    // At SBI's rate of the day, not the 80 of the statement.
    assert_eq!((lot.closing_inr, lot.proceeds_inr), (0.0, 87_000.0));
}
