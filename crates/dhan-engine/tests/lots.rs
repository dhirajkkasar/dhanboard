//! Ported from `tests/unit/test_lot_engine.py`.

use dhan_domain::{Paise, Txn, TxnType};
use dhan_engine::{
    GainsSummary, Lot, LotError, LotMatch, OpenLotGain, Sell, build_lots_sells, gains_summary,
    lot_unrealised, match_lots, match_lots_fifo, tax_cost_basis,
};
use jiff::civil::{Date, date};
use proptest::prelude::*;

fn lot(id: &str, buy_date: Date, units: f64, price: f64) -> Lot {
    Lot {
        lot_id: id.into(),
        buy_date,
        units,
        buy_price_per_unit: price,
        buy_amount: units * price,
    }
}

fn sell(day: Date, units: f64, amount: f64) -> Sell {
    Sell {
        date: day,
        units,
        amount,
        lot_id: None,
    }
}

fn pinned(day: Date, units: f64, amount: f64, lot_id: &str) -> Sell {
    Sell {
        lot_id: Some(lot_id.into()),
        ..sell(day, units, amount)
    }
}

#[test]
fn single_sell_consumes_earliest_lot_first() {
    let lots = [
        lot("A", date(2022, 1, 1), 10.0, 100.0),
        lot("B", date(2023, 1, 1), 10.0, 200.0),
    ];
    let m = match_lots_fifo(&lots, &[sell(date(2024, 1, 1), 10.0, 1500.0)], 365);
    assert_eq!(
        (m[0].lot_id.as_str(), m[0].units_sold, m[0].sell_date),
        ("A", 10.0, date(2024, 1, 1))
    );
}

#[test]
fn partial_lot_consumption() {
    let m = match_lots_fifo(
        &[lot("A", date(2022, 1, 1), 10.0, 100.0)],
        &[sell(date(2024, 1, 1), 4.0, 600.0)],
        365,
    );
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].units_sold, m[0].units_remaining), (4.0, 6.0));
}

#[test]
fn sell_spans_multiple_lots() {
    let lots = [
        lot("A", date(2022, 1, 1), 5.0, 100.0),
        lot("B", date(2023, 1, 1), 5.0, 200.0),
    ];
    let m = match_lots_fifo(&lots, &[sell(date(2024, 1, 1), 8.0, 1200.0)], 365);
    let got: Vec<(&str, f64)> = m
        .iter()
        .map(|m| (m.lot_id.as_str(), m.units_sold))
        .collect();
    assert_eq!(got, [("A", 5.0), ("B", 3.0)]);
}

#[test]
fn multiple_sells_deplete_lots_in_order() {
    let lots = [
        lot("A", date(2022, 1, 1), 10.0, 100.0),
        lot("B", date(2023, 1, 1), 10.0, 200.0),
    ];
    let sells = [
        sell(date(2023, 6, 1), 10.0, 1000.0),
        sell(date(2024, 1, 1), 5.0, 1500.0),
    ];
    let ids: Vec<String> = match_lots_fifo(&lots, &sells, 365)
        .into_iter()
        .map(|m| m.lot_id)
        .collect();
    assert_eq!(ids, ["A", "B"]);
}

#[test]
fn no_sells_and_overselling() {
    let lots = [lot("A", date(2022, 1, 1), 5.0, 100.0)];
    assert_eq!(match_lots_fifo(&lots, &[], 365), []);
    let m = match_lots_fifo(&lots, &[sell(date(2024, 1, 1), 10.0, 1000.0)], 365);
    assert_eq!((m.len(), m[0].units_sold), (1, 5.0));
}

#[test]
fn unrealised_gain_and_holding_period() {
    let l = lot("X", date(2022, 1, 1), 10.0, 100.0);
    let u = lot_unrealised(&l, 150.0, 365, date(2024, 1, 1));
    assert!((u.current_value - 1500.0).abs() < 1e-9 && (u.unrealised_gain - 500.0).abs() < 1e-9);
    assert!(!u.is_short_term);
    let u = lot_unrealised(
        &lot("X", date(2022, 1, 1), 10.0, 200.0),
        150.0,
        365,
        date(2024, 1, 1),
    );
    assert!((u.unrealised_gain + 500.0).abs() < 1e-9);
    for (bought, days, as_of, short) in [
        (date(2023, 7, 1), 365, date(2024, 1, 1), true),
        (date(2023, 1, 1), 730, date(2024, 6, 1), true),
        (date(2021, 1, 1), 730, date(2024, 1, 1), false),
        (date(2020, 1, 1), 730, date(2024, 1, 1), false),
        (date(2023, 1, 1), 365, date(2024, 1, 1), false), // 365 days exactly is long term
    ] {
        assert_eq!(
            lot_unrealised(&lot("X", bought, 10.0, 100.0), 120.0, days, as_of).is_short_term,
            short
        );
    }
    assert_eq!(
        lot_unrealised(
            &lot("X", date(2023, 1, 1), 10.0, 100.0),
            110.0,
            365,
            date(2024, 1, 1)
        )
        .holding_days,
        365
    );
    let u = lot_unrealised(
        &lot("lot1", date(2023, 1, 1), 10.0, 100.0),
        130.0,
        365,
        date(2024, 1, 1),
    );
    assert!((u.unrealised_gain - 300.0).abs() < 1e-9);
}

#[test]
fn tax_cost_basis_grandfathering() {
    let l = |d: Date, price: f64| lot("X", d, 10.0, price);
    assert_eq!(tax_cost_basis(&l(date(2019, 1, 1), 100.0), None), 100.0);
    assert_eq!(
        tax_cost_basis(&l(date(2016, 1, 1), 80.0), Some(120.0)),
        120.0
    );
    assert_eq!(
        tax_cost_basis(&l(date(2016, 1, 1), 150.0), Some(100.0)),
        150.0
    );
    assert_eq!(tax_cost_basis(&l(date(2016, 1, 1), 80.0), None), 80.0);
    assert_eq!(
        tax_cost_basis(&l(date(2018, 1, 31), 80.0), Some(120.0)),
        120.0
    );
    assert_eq!(
        tax_cost_basis(&l(date(2018, 2, 1), 80.0), Some(120.0)),
        80.0
    );
}

#[test]
fn explicit_stcg_days() {
    let lots = [Lot {
        buy_amount: 1000.0,
        ..lot("lot1", date(2023, 1, 1), 10.0, 100.0)
    }];
    assert!(match_lots_fifo(&lots, &[sell(date(2023, 6, 1), 5.0, 600.0)], 365)[0].is_short_term);
    let lots = [lot("lot1", date(2022, 1, 1), 10.0, 200.0)];
    assert!(!match_lots_fifo(&lots, &[sell(date(2024, 3, 1), 5.0, 1200.0)], 730)[0].is_short_term);
}

fn matched(buy: Date, sold: Date, gain: f64, stcg_days: i32) -> LotMatch {
    LotMatch {
        lot_id: "A".into(),
        sell_date: sold,
        buy_date: buy,
        units_sold: 1.0,
        units_remaining: 0.0,
        buy_price_per_unit: 0.0,
        sell_price_per_unit: 0.0,
        realised_gain: gain,
        is_short_term: (sold - buy).get_days() < stcg_days,
    }
}

#[test]
fn gains_summary_by_holding_period() {
    let s = gains_summary(
        &[],
        &[matched(date(2023, 1, 1), date(2023, 6, 1), 500.0, 365)],
    );
    assert_eq!((s.st_realised, s.lt_realised), (500.0, 0.0));
    let s = gains_summary(
        &[],
        &[matched(date(2022, 1, 1), date(2024, 1, 1), 1000.0, 365)],
    );
    assert_eq!((s.st_realised, s.lt_realised), (0.0, 1000.0));
    let open = [
        OpenLotGain {
            is_short_term: true,
            unrealised_gain: Some(10.0),
        },
        OpenLotGain {
            is_short_term: false,
            unrealised_gain: Some(-4.0),
        },
        OpenLotGain {
            is_short_term: false,
            unrealised_gain: None,
        },
    ];
    assert_eq!(
        gains_summary(&open, &[]),
        GainsSummary {
            st_unrealised: 10.0,
            lt_unrealised: -4.0,
            st_realised: 0.0,
            lt_realised: 0.0
        }
    );
}

fn txn(id: i64, kind: TxnType, day: Date, units: f64, paise: i64, lot_id: Option<&str>) -> Txn {
    Txn {
        id,
        txn_id: format!("t{id}"),
        asset_id: 1,
        kind,
        date: day,
        units: Some(units),
        price_per_unit: None,
        forex_rate: None,
        amount: Paise(paise),
        charges: Paise::ZERO,
        lot_id: lot_id.map(str::to_owned),
        notes: None,
    }
}

#[test]
fn lots_and_sells_from_transactions() {
    let txns = [
        txn(
            1,
            TxnType::Buy,
            date(2023, 1, 1),
            10.0,
            -10_000,
            Some("lot1"),
        ),
        txn(2, TxnType::Sell, date(2024, 6, 1), 10.0, 15_000, None),
    ];
    let (lots, sells) = build_lots_sells(&txns).unwrap();
    assert_eq!((lots.len(), lots[0].buy_amount, sells.len()), (1, 100.0, 1));
    let m = match_lots(&lots, &sells, 365);
    assert_eq!(m.len(), 1);
    assert!((m[0].realised_gain - 50.0).abs() < 1e-9);
    assert!(!m[0].is_short_term);
}

#[test]
fn a_sale_keeps_its_lot_id() {
    let day = date(2024, 1, 1);
    let txns = [
        txn(1, TxnType::Buy, day, 10.0, -100_000, Some("lot-buy-1")),
        txn(2, TxnType::Sell, day, 5.0, 60_000, Some("lot-buy-1")),
        txn(3, TxnType::Sell, day, 1.0, 10_000, None),
    ];
    let (_, sells) = build_lots_sells(&txns).unwrap();
    assert_eq!(sells[0].lot_id.as_deref(), Some("lot-buy-1"));
    assert_eq!(sells[1].lot_id, None);
}

#[test]
fn a_sale_naming_a_lot_takes_that_lot() {
    let lots = [
        lot("A", date(2022, 1, 1), 10.0, 100.0),
        lot("B", date(2023, 1, 1), 10.0, 200.0),
    ];
    let m = match_lots(&lots, &[pinned(date(2024, 6, 1), 5.0, 1200.0, "B")], 730);
    assert_eq!(
        (m.len(), m[0].lot_id.as_str(), m[0].units_sold),
        (1, "B", 5.0)
    );
    let m = match_lots(&lots, &[pinned(date(2024, 6, 1), 10.0, 3000.0, "B")], 730);
    assert!((m[0].realised_gain - 1000.0).abs() < 1e-9);
    // Without a lot, or with an unknown one, FIFO.
    assert_eq!(
        match_lots(&lots, &[sell(date(2024, 6, 1), 5.0, 600.0)], 730)[0].lot_id,
        "A"
    );
    assert_eq!(
        match_lots(
            &lots,
            &[pinned(date(2024, 6, 1), 5.0, 600.0, "NONEXISTENT")],
            730
        )[0]
        .lot_id,
        "A"
    );
    // match_lots_fifo ignores the named lot.
    assert_eq!(
        match_lots_fifo(&lots, &[pinned(date(2024, 6, 1), 5.0, 600.0, "B")], 730)[0].lot_id,
        "A"
    );
    let short = [lot("A", date(2023, 12, 1), 10.0, 100.0)];
    assert!(match_lots(&short, &[pinned(date(2024, 6, 1), 5.0, 600.0, "A")], 730)[0].is_short_term);
}

#[test]
fn rows_sharing_a_lot_id_are_one_lot() {
    let day = date(2025, 3, 17);
    let txns = [
        txn(1, TxnType::Vest, day, 61.0, -610_000, Some("vest-1")),
        txn(2, TxnType::Vest, day, 36.0, -360_000, Some("vest-1")),
        txn(3, TxnType::Vest, day, 7.0, -70_000, Some("vest-1")),
        txn(4, TxnType::Sell, day, 36.0, 396_000, Some("vest-1")),
    ];
    let (lots, sells) = build_lots_sells(&txns).unwrap();
    assert_eq!(
        lots.iter()
            .map(|l| (l.units, l.buy_amount, l.buy_price_per_unit))
            .collect::<Vec<_>>(),
        [(104.0, 10_400.0, 100.0)]
    );
    let m = match_lots(&lots, &sells, 730);
    assert_eq!(m.iter().map(|m| m.units_sold).sum::<f64>(), 36.0);
    assert_eq!(m[0].units_remaining, 68.0);
    assert_eq!(m.iter().map(|m| m.realised_gain).sum::<f64>(), 360.0);
}

#[test]
fn bonus_units_cost_nothing_and_rows_without_units_are_skipped() {
    let day = date(2024, 1, 1);
    let mut no_units = txn(3, TxnType::Buy, day, 0.0, -5_000, None);
    no_units.units = None;
    let txns = [
        txn(1, TxnType::Buy, day, 10.0, -100_000, None),
        txn(2, TxnType::Bonus, day, 10.0, 0, None),
        no_units,
        txn(4, TxnType::Billing, day, 1.0, 0, None),
    ];
    let (lots, sells) = build_lots_sells(&txns).unwrap();
    assert_eq!(
        lots.iter()
            .map(|l| (l.lot_id.as_str(), l.buy_amount))
            .collect::<Vec<_>>(),
        [("1", 1000.0), ("2", 0.0)]
    );
    assert_eq!(sells, []);
}

proptest! {
    #[test]
    fn matching_never_sells_more_than_a_lot_holds(
        lots in prop::collection::vec((0_i32..2000, 0.5_f64..100.0, 1.0_f64..500.0), 1..8),
        sells in prop::collection::vec((0_i32..3000, 0.1_f64..150.0, 0_usize..10), 0..8),
    ) {
        let start = date(2018, 1, 1);
        let lots: Vec<Lot> = lots.iter().enumerate()
            .map(|(i, (d, u, p))| lot(&format!("L{i}"), start.checked_add(jiff::Span::new().days(*d)).unwrap(), *u, *p))
            .collect();
        let sells: Vec<Sell> = sells.iter()
            .map(|(d, u, pin)| Sell {
                lot_id: (*pin < lots.len()).then(|| format!("L{pin}")),
                ..sell(start.checked_add(jiff::Span::new().days(*d)).unwrap(), *u, *u * 120.0)
            })
            .collect();
        let matches = match_lots(&lots, &sells, 365);
        for l in &lots {
            let sold: f64 = matches.iter().filter(|m| m.lot_id == l.lot_id).map(|m| m.units_sold).sum();
            prop_assert!(sold <= l.units + 1e-9);
        }
        for m in &matches {
            prop_assert!(m.units_sold > 0.0 && m.units_remaining >= -1e-9);
        }
    }
}

#[test]
fn bad_units_are_refused() {
    let day = date(2024, 1, 1);
    for units in [f64::NAN, f64::INFINITY] {
        let txns = [txn(7, TxnType::Sell, day, units, 100, None)];
        assert_eq!(
            build_lots_sells(&txns),
            Err(LotError::NonFiniteUnits { txn_id: 7 })
        );
    }
    let txns = [
        txn(1, TxnType::Buy, day, 5.0, -500, Some("L")),
        txn(2, TxnType::Buy, day, -5.0, -500, Some("L")),
    ];
    assert_eq!(
        build_lots_sells(&txns),
        Err(LotError::EmptyLot { lot_id: "L".into() })
    );
}

#[test]
fn unrealised_gains_add_up_like_python_sum() {
    let open: Vec<OpenLotGain> = [0.1, 0.2, 0.3]
        .into_iter()
        .map(|g| OpenLotGain {
            is_short_term: true,
            unrealised_gain: Some(g),
        })
        .collect();
    assert_eq!(gains_summary(&open, &[]).st_unrealised, 0.6); // plain += gives 0.6000000000000001
}

#[test]
fn many_lots_and_sales_match_in_linear_time() {
    let start = date(2000, 1, 1);
    let n = 20_000;
    let lots: Vec<Lot> = (0..n)
        .map(|i| {
            lot(
                &format!("L{i}"),
                start.checked_add(jiff::Span::new().days(i)).unwrap(),
                1.0,
                10.0,
            )
        })
        .collect();
    let sells: Vec<Sell> = (0..n)
        .map(|i| {
            sell(
                start.checked_add(jiff::Span::new().days(i + 1)).unwrap(),
                1.0,
                12.0,
            )
        })
        .collect();
    let t = std::time::Instant::now();
    let m = match_lots(&lots, &sells, 365);
    assert_eq!(m.len(), 20_000);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}

/// Python's matching, written plainly (every sale scans FIFO from the first lot).
fn reference(lots: &[Lot], sells: &[Sell]) -> Vec<(String, f64, f64)> {
    let mut remaining: std::collections::HashMap<&str, f64> =
        lots.iter().map(|l| (l.lot_id.as_str(), l.units)).collect();
    let mut order: Vec<&Lot> = lots.iter().collect();
    order.sort_by_key(|l| l.buy_date);
    let mut out = vec![];
    for s in sells {
        let mut left = s.units;
        let pinned = s.lot_id.as_deref().filter(|id| remaining.contains_key(id));
        let ids: Vec<&str> = match pinned {
            Some(id) => vec![id],
            None => order.iter().map(|l| l.lot_id.as_str()).collect(),
        };
        for id in ids {
            if left <= 0.0 {
                break;
            }
            let avail = remaining[id];
            if avail <= 0.0 {
                continue;
            }
            let used = if left < avail { left } else { avail };
            remaining.insert(id, avail - used);
            left -= used;
            out.push((id.to_owned(), used, avail - used));
        }
    }
    out
}

proptest! {
    #[test]
    fn skipping_used_up_lots_changes_nothing(
        lots in prop::collection::vec((0_i32..400, 0.5_f64..20.0), 1..12),
        sells in prop::collection::vec((0_i32..800, 0.1_f64..30.0, 0_usize..20), 0..16),
    ) {
        let start = date(2018, 1, 1);
        let lots: Vec<Lot> = lots.iter().enumerate()
            .map(|(i, (d, u))| lot(&format!("L{i}"), start.checked_add(jiff::Span::new().days(*d)).unwrap(), *u, 10.0))
            .collect();
        let sells: Vec<Sell> = sells.iter()
            .map(|(d, u, pin)| Sell {
                lot_id: (*pin < lots.len()).then(|| format!("L{pin}")),
                ..sell(start.checked_add(jiff::Span::new().days(*d)).unwrap(), *u, *u * 12.0)
            })
            .collect();
        let got: Vec<(String, f64, f64)> = match_lots(&lots, &sells, 365).into_iter().map(|m| (m.lot_id, m.units_sold, m.units_remaining)).collect();
        prop_assert_eq!(got, reference(&lots, &sells));
    }
}
