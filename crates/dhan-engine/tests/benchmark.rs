//! The same money in an index fund: each payment buys or sells the fund's units at that day's price.

use dhan_engine::{MirrorError, Mirrored, compute_xirr, mirror};
use jiff::civil::date;

#[test]
fn money_put_in_buys_units_at_that_days_price_and_is_valued_at_todays() {
    let prices = [(date(2024, 1, 1), 10.0), (date(2025, 1, 1), 12.0)];
    let flows = [(date(2024, 1, 1), -1000.0)];
    let m = mirror(&flows, &prices, date(2025, 1, 1)).unwrap();
    assert!((m.units - 100.0).abs() < 1e-9);
    assert!((m.value - 1200.0).abs() < 1e-9);
    assert_eq!(m.priced_on, date(2025, 1, 1));
    assert_eq!(
        m.xirr,
        compute_xirr(&[(date(2024, 1, 1), -1000.0), (date(2025, 1, 1), 1200.0)])
    );
}

#[test]
fn a_day_without_a_price_uses_the_last_one_before_it() {
    // A Saturday payment buys at Friday's price.
    let prices = [(date(2024, 6, 7), 20.0), (date(2024, 6, 10), 25.0)];
    let m = mirror(&[(date(2024, 6, 8), -200.0)], &prices, date(2024, 6, 10)).unwrap();
    assert!((m.units - 10.0).abs() < 1e-9);
    assert!((m.value - 250.0).abs() < 1e-9);
}

#[test]
fn money_taken_out_sells_units_and_counts_in_the_rate() {
    let prices = [
        (date(2024, 1, 1), 10.0),
        (date(2024, 7, 1), 15.0),
        (date(2025, 1, 1), 20.0),
    ];
    let flows = [(date(2024, 1, 1), -1000.0), (date(2024, 7, 1), 600.0)];
    let m = mirror(&flows, &prices, date(2025, 1, 1)).unwrap();
    assert!((m.units - 60.0).abs() < 1e-9);
    assert!((m.value - 1200.0).abs() < 1e-9);
    assert_eq!(
        m.xirr,
        compute_xirr(&[
            (date(2024, 1, 1), -1000.0),
            (date(2024, 7, 1), 600.0),
            (date(2025, 1, 1), 1200.0),
        ])
    );
}

#[test]
fn prices_in_any_order_and_prices_after_today_are_not_used() {
    let prices = [
        (date(2026, 1, 1), 99.0),
        (date(2025, 1, 1), 12.0),
        (date(2024, 1, 1), 10.0),
    ];
    let m = mirror(&[(date(2024, 1, 1), -100.0)], &prices, date(2025, 6, 1)).unwrap();
    assert!((m.value - 120.0).abs() < 1e-9);
    assert_eq!(m.priced_on, date(2025, 1, 1));
}

#[test]
fn taking_out_more_than_the_fund_would_hold_leaves_a_shortfall() {
    let prices = [(date(2024, 1, 1), 10.0), (date(2025, 1, 1), 10.0)];
    let flows = [(date(2024, 1, 1), -100.0), (date(2025, 1, 1), 300.0)];
    let m = mirror(&flows, &prices, date(2025, 1, 1)).unwrap();
    assert!((m.units + 20.0).abs() < 1e-9);
    assert!((m.value + 200.0).abs() < 1e-9);
}

#[test]
fn what_cannot_be_compared_says_why() {
    let prices = [(date(2013, 1, 2), 30.0)];
    assert_eq!(
        mirror(&[(date(2012, 5, 1), -100.0)], &prices, date(2025, 1, 1)),
        Err(MirrorError::BeforePrices {
            first: date(2013, 1, 2)
        })
    );
    assert_eq!(
        mirror(&[], &prices, date(2025, 1, 1)),
        Err(MirrorError::NoPayments)
    );
    assert_eq!(
        mirror(&[(date(2024, 1, 1), -100.0)], &[], date(2025, 1, 1)),
        Err(MirrorError::NoPrices)
    );
    // A price of zero or less is a broken feed, not a fund.
    assert_eq!(
        mirror(
            &[(date(2024, 1, 1), -100.0)],
            &[(date(2023, 1, 1), 0.0)],
            date(2025, 1, 1)
        ),
        Err(MirrorError::NoPrices)
    );
}

#[test]
fn the_answer_is_a_plain_value() {
    let m = Mirrored {
        units: 1.0,
        value: 2.0,
        xirr: None,
        priced_on: date(2025, 1, 1),
    };
    assert_eq!(m.clone(), m);
}
