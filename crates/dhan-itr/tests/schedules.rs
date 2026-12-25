//! Ported from the Python unit tests of Schedules CFL, BFLA and 112A, and the gain periods.
//! The taxes-paid schedules and merges are checked against the recorded Python answers
//! (parity.rs) and by the builder tests in B7. All details are made up.
#![allow(clippy::float_cmp, clippy::unwrap_used)]

use dhan_engine::{Bucket, PerBucket};
use dhan_itr::cfl::{BroughtForwardLoss, build_schedule_bfla, build_schedule_cfl};
use dhan_itr::input::LossType;
use dhan_itr::periods::split_gains;
use dhan_itr::s112a::{Schedule112ALot, build_schedule_112a};
use jiff::civil::{Date, date};
use serde_json::{Map, Value};

fn bf(kind: LossType, ay: &str, amount: f64, filed: &str) -> BroughtForwardLoss {
    BroughtForwardLoss {
        loss_type: kind,
        ay_label: ay.into(),
        amount,
        remaining: amount,
        filing_date: filed.into(),
    }
}

fn cfl(losses: &[BroughtForwardLoss], setoff_stcl: f64, created_stcl: f64) -> Map<String, Value> {
    build_schedule_cfl("2026-27", losses, setoff_stcl, 0.0, created_stcl, 0.0)
}

#[test]
fn a_loss_lands_in_the_block_of_its_year_and_the_summaries_add_up() {
    let c = cfl(
        &[bf(LossType::Stcl, "2025-26", 50_000.0, "2025-07-31")],
        20_000.0,
        0.0,
    );
    let blk = &c["LossCFFromPrevYrToAY"]["CarryFwdLossDetail"];
    assert_eq!(
        (
            blk["TotalSTCGPTILossCF"].as_i64(),
            blk["DateOfFiling"].as_str()
        ),
        (Some(50_000), Some("2025-07-31"))
    );
    let s = |k: &str| {
        c[k]["LossSummaryDetail"]["TotalSTCGPTILossCF"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(
        (
            s("TotalOfBFLossesEarlierYrs"),
            s("AdjTotBFLossInBFLA"),
            s("TotalLossCFSummary")
        ),
        (50_000, 20_000, 30_000)
    );
    let c = cfl(
        &[bf(LossType::Ltcl, "2023-24", 10_000.0, "2023-07-31")],
        0.0,
        0.0,
    );
    assert_eq!(
        c["LossCFFromPrev3rdYearFromAY"]["CarryFwdLossDetail"]["TotalLTCGPTILossCF"],
        10_000
    );
}

#[test]
fn expired_losses_are_dropped_and_one_year_shares_a_block() {
    let c = cfl(
        &[bf(LossType::Stcl, "2017-18", 5_000.0, "2017-07-31")],
        0.0,
        0.0,
    );
    assert_eq!(
        c["TotalOfBFLossesEarlierYrs"]["LossSummaryDetail"]["TotalSTCGPTILossCF"],
        0
    );
    assert!(!c.contains_key("LossCFFromPrev8thYearFromAY"));
    let c = cfl(
        &[
            bf(LossType::Stcl, "2025-26", 30_000.0, "2025-07-31"),
            bf(LossType::Ltcl, "2025-26", 12_000.0, "2025-07-31"),
        ],
        0.0,
        0.0,
    );
    let blk = &c["LossCFFromPrevYrToAY"]["CarryFwdLossDetail"];
    assert_eq!(
        (
            blk["TotalSTCGPTILossCF"].as_i64(),
            blk["TotalLTCGPTILossCF"].as_i64()
        ),
        (Some(30_000), Some(12_000))
    );
}

#[test]
fn nothing_brought_forward_this_years_loss_and_the_fallback_date() {
    let c = cfl(&[], 0.0, 0.0);
    assert!(!c.keys().any(|k| k.starts_with("LossCFFrom")));
    assert_eq!(
        c["TotalLossCFSummary"]["LossSummaryDetail"]["TotalLTCGPTILossCF"],
        0
    );
    let c = cfl(&[], 0.0, 7_500.0);
    assert_eq!(
        c["CurrentAYloss"]["LossSummaryDetail"]["TotalSTCGPTILossCF"],
        7_500
    );
    assert_eq!(
        c["TotalLossCFSummary"]["LossSummaryDetail"]["TotalSTCGPTILossCF"],
        7_500
    );
    let c = cfl(&[bf(LossType::Stcl, "2024-25", 1_000.0, "")], 0.0, 0.0);
    assert_eq!(
        c["LossCFFromPrev2ndYearFromAY"]["CarryFwdLossDetail"]["DateOfFiling"],
        "2025-07-31"
    );
}

fn buckets(stcg_111a: f64, ltcg_112a: f64, ltcg_other: f64) -> PerBucket {
    let mut p = PerBucket::default();
    p[Bucket::Stcg111a] = stcg_111a;
    p[Bucket::Ltcg112a] = ltcg_112a;
    p[Bucket::LtcgOther] = ltcg_other;
    p
}

#[test]
fn bfla_heads_and_the_tie_to_cfl() {
    let b = build_schedule_bfla(
        &buckets(15_000.0, 0.0, 0.0),
        &buckets(10_000.0, 0.0, 0.0),
        5_000.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let h = &b["STCG20Per"]["IncBFLA"];
    assert_eq!(
        (
            h["IncOfCurYrUndHeadFromCYLA"].as_i64(),
            h["BFlossPrevYrUndSameHeadSetoff"].as_i64(),
            h["IncOfCurYrAfterSetOffBFLosses"].as_i64()
        ),
        (Some(15_000), Some(5_000), Some(10_000))
    );
    let zero = PerBucket::default();
    assert_eq!(
        build_schedule_bfla(&zero, &zero, 5_000.0, 3_000.0, 0.0, 0.0, 0.0)["TotalBFLossSetOff"]["TotBFLossSetoff"],
        8_000
    );
    let b = build_schedule_bfla(
        &buckets(0.0, 50_000.0, 20_000.0),
        &buckets(0.0, 40_000.0, 20_000.0),
        0.0,
        10_000.0,
        0.0,
        0.0,
        0.0,
    );
    let h = &b["LTCG12_5Per"]["IncBFLA"];
    assert_eq!(
        (
            h["IncOfCurYrUndHeadFromCYLA"].as_i64(),
            h["BFlossPrevYrUndSameHeadSetoff"].as_i64()
        ),
        (Some(70_000), Some(10_000))
    );
    let b = build_schedule_bfla(&zero, &zero, 0.0, 0.0, 1_234_567.0, 0.0, 0.0);
    for head in ["Salary", "STCG30Per", "STCGDTAARate", "LTCGDTAARate"] {
        assert!(b.contains_key(head));
    }
    assert_eq!(b["IncomeOfCurrYrAftCYLABFLA"], 1_234_567);
}

fn lot(
    isin: &str,
    units: f64,
    bought: Date,
    cost: f64,
    sale: f64,
    fmv: f64,
    expenses: f64,
) -> Schedule112ALot {
    Schedule112ALot {
        isin: isin.into(),
        name: "Test Share".into(),
        units,
        buy_date: bought,
        cost_per_unit: cost,
        sale_price_per_unit: sale,
        fmv_31jan2018_per_unit: fmv,
        transfer_expenses: expenses,
    }
}

const LATE: Date = date(2024, 5, 1);
const EARLY: Date = date(2017, 6, 1);

#[test]
fn later_sales_are_one_consolidated_row() {
    let s = build_schedule_112a(&[lot("INE000A01011", 100.0, LATE, 50.0, 80.0, 0.0, 0.0)]);
    let r = &s.rows[0];
    assert_eq!(
        (r.share_on_or_before, r.isin.as_str(), r.name.as_str()),
        ("AE", "INNOTREQUIRD", "CONSOLIDATED")
    );
    assert_eq!(
        (
            r.tot_sale_value,
            r.cost_acq_without_indx,
            r.acquisition_cost,
            r.total_deductions,
            r.balance
        ),
        (8000, 5000, 5000.0, 5000, 3000)
    );
    let s = build_schedule_112a(&[
        lot("INE000A01011", 100.0, LATE, 50.0, 80.0, 0.0, 0.0),
        lot("INE000B01012", 50.0, LATE, 10.0, 20.0, 0.0, 0.0),
    ]);
    assert_eq!(
        (
            s.rows.len(),
            s.rows[0].units,
            s.rows[0].tot_sale_value,
            s.rows[0].balance
        ),
        (1, 150.0, 9000, 3500)
    );
    let s = build_schedule_112a(&[lot("INE000A01011", 100.0, LATE, 50.0, 80.0, 0.0, 100.0)]);
    assert_eq!(
        (
            s.rows[0].exp_transfer,
            s.rows[0].total_deductions,
            s.rows[0].balance
        ),
        (100.0, 5100, 2900)
    );
}

#[test]
fn grandfathering_on_earlier_purchases() {
    let row = |cost, fmv| {
        build_schedule_112a(&[lot("INE000A01011", 100.0, EARLY, cost, 100.0, fmv, 0.0)]).rows[0]
            .clone()
    };
    let r = row(40.0, 70.0);
    assert_eq!(
        (
            r.share_on_or_before,
            r.tot_fmv,
            r.ltcg_before_lower,
            r.acquisition_cost,
            r.balance
        ),
        ("BE", 7000, 7000, 7000.0, 3000)
    );
    let r = row(40.0, 150.0);
    assert_eq!(
        (
            r.tot_fmv,
            r.ltcg_before_lower,
            r.acquisition_cost,
            r.balance
        ),
        (15000, 10000, 10000.0, 0)
    );
    let r = row(120.0, 70.0);
    assert_eq!(
        (r.cost_acq_without_indx, r.acquisition_cost, r.balance),
        (12000, 12000.0, -2000)
    );
    let r = row(40.0, 0.0);
    assert_eq!(
        (r.tot_fmv, r.acquisition_cost, r.balance),
        (0, 4000.0, 6000)
    );
}

#[test]
fn order_and_totals() {
    let s = build_schedule_112a(&[
        lot(
            "INE999A01099",
            100.0,
            date(2017, 1, 1),
            50.0,
            80.0,
            0.0,
            0.0,
        ),
        lot(
            "INE002A01018",
            100.0,
            date(2016, 1, 1),
            50.0,
            80.0,
            0.0,
            0.0,
        ),
        lot(
            "INE000A01011",
            100.0,
            date(2024, 1, 1),
            50.0,
            80.0,
            0.0,
            0.0,
        ),
    ]);
    let order: Vec<_> = s
        .rows
        .iter()
        .map(|r| (r.share_on_or_before, r.isin.as_str()))
        .collect();
    assert_eq!(
        order,
        [
            ("BE", "INE002A01018"),
            ("BE", "INE999A01099"),
            ("AE", "INNOTREQUIRD")
        ]
    );
    assert_eq!(s.balance, s.rows.iter().map(|r| r.balance).sum::<i64>());
    assert_eq!((s.total_balance, s.balance), (9000, 9000));
    let empty = build_schedule_112a(&[]);
    assert!(empty.rows.is_empty() && empty.balance == 0);
    let small = build_schedule_112a(&[lot("INE000A01011", 100.0, LATE, 10.0, 20.0, 0.0, 0.0)]);
    assert_eq!(small.balance, 1000); // the exemption is claimed elsewhere
}

fn only(split: &indexmap::IndexMap<&'static str, i64>) -> Vec<(&'static str, i64)> {
    split
        .iter()
        .filter(|(_, v)| **v != 0)
        .map(|(k, v)| (*k, *v))
        .collect()
}

#[test]
fn gains_by_advance_tax_period() {
    let (june, september, march) = (date(2025, 6, 1), date(2025, 9, 1), date(2026, 3, 20));
    let s = |dated: &[(Date, f64)], left| only(&split_gains(dated, left, 2025).unwrap());
    assert_eq!(
        s(&[(june, 100.4), (march, 50.0)], 150),
        [("Upto15Of6", 100), ("Up16Of3To31Of3", 50)]
    );
    assert_eq!(
        s(&[(june, 100.0), (september, 80.0), (march, 20.0)], 90),
        [("Upto15Of9", 70), ("Up16Of3To31Of3", 20)]
    );
    assert_eq!(
        s(&[(june, 100.0), (september, -30.0)], 70),
        [("Upto15Of6", 70)]
    );
    assert_eq!(s(&[(june, 100.0)], 0), []);
    assert_eq!(
        s(&[(march, 50.0)], 80),
        [("Upto15Of6", 30), ("Up16Of3To31Of3", 50)]
    );
    assert_eq!(
        s(&[(june, 10.4), (march, 100.4)], 111),
        [("Upto15Of6", 10), ("Up16Of3To31Of3", 101)]
    );
    assert!(split_gains(&[(date(2026, 4, 1), 1.0)], 1, 2025).is_none());
}

// ── review fixes ──────────────────────────────────────────────────────────────

#[test]
fn tiny_figures_quantize_to_a_signed_zero() {
    use dhan_engine::py_quantize;
    assert_eq!(
        py_quantize(3.000_000_000_000_000_3e-13, 4).map(f64::to_bits),
        Some(0.0_f64.to_bits())
    );
    assert_eq!(
        py_quantize(-1e-30, 4).map(f64::to_bits),
        Some((-0.0_f64).to_bits())
    );
    assert_eq!(py_quantize(8.881_784_197_001_252e-16, 4), Some(0.0));
    assert_eq!(py_quantize(1.234_56, 4), Some(1.2346));
    assert_eq!(py_quantize(1e25, 4), None); // beyond Python's 28 digits
}

#[test]
fn challan_serials_compare_as_python_numbers() {
    use dhan_itr::input::ChallanIn;
    use dhan_itr::taxes_paid::{Serial, challan_key};
    let key = |serial: &str| {
        challan_key(&ChallanIn {
            serial: serial.into(),
            ..ChallanIn::default()
        })
        .2
    };
    assert_eq!(key(" 007 "), Serial::Number("7".into()));
    assert_eq!(key("٣"), Serial::Number("3".into()));
    assert_eq!(key("9".repeat(40).as_str()), Serial::Number("9".repeat(40)));
    assert_eq!(key("x"), Serial::NotANumber);
    assert_eq!(key("²"), Serial::NotANumber);
}

#[test]
fn huge_lists_and_figures_do_not_overflow() {
    let lots: Vec<Schedule112ALot> = (0..9_300)
        .map(|_| lot("INE000A01011", 1e8, LATE, 1.0, 1e7, 0.0, 0.0))
        .collect();
    let s = build_schedule_112a(&lots);
    assert_eq!(s.sale_value, i64::MAX);
    let mut portfolio = dhan_itr::input::Dict::new();
    portfolio.insert("Upto15Of6".into(), 6e18);
    portfolio.insert("Upto15Of9".into(), 6e18);
    let _ = dhan_itr::periods::split_dividends(i64::MIN, &dhan_itr::input::Dict::new(), &portfolio);
    let _ = split_gains(
        &[(date(2025, 6, 1), 1e300), (date(2025, 9, 1), 1e300)],
        i64::MIN,
        2025,
    );
    assert!(dhan_itr::periods::dividend_period(date(2025, 6, 1), i32::MAX).is_none());
}
