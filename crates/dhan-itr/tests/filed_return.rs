//! Ported from `tests/unit/test_itr_filed_return_parity.py`: behaviours confirmed against
//! a real, accepted ITR-2. All figures here are synthetic, and every detail is made up.
#![allow(clippy::unwrap_used, clippy::float_cmp)] // exact figures, as the Python tests compare them

mod itr_support;

use dhan_itr::draft::ReturnDraft;
use dhan_itr::forms::get_builder;
use dhan_itr::{IncomeBuckets, ItrTaxComputation, TaxOptions};
use dhan_rules::Regime;
use itr_support::{
    GENERATED_ON, PAN, TAN, assemble, merged, num, return_input, summary, tax, validate,
};
use serde_json::{Value, json};

/// `_asset(gain, sale, slab=..., exempt=..., kind=..., lots=...)`.
fn asset(gain: f64, sale: Option<f64>, extra: &Value) -> Value {
    let mut a = merged(
        json!({"asset_name": "X", "asset_type": "MF", "gain": gain, "is_slab": false,
               "ltcg_exempt_eligible": false, "ltcg_lots": []}),
        std::slice::from_ref(extra),
    );
    if let Some(sale) = sale {
        a["sale_value"] = json!(sale);
        a["cost"] = json!(sale - gain);
    }
    a
}

fn lot(units: f64, buy: f64, sell: f64) -> Value {
    json!({"buy_date": "2022-01-01", "sell_date": "2025-06-01", "units": units,
           "buy_price_per_unit": buy, "sell_price_per_unit": sell, "jan31_2018_price": null})
}

/// `_run(stcg, ltcg, cf, **form16)`: the draft, the document and its ITR-2 body.
fn run(stcg: &[Value], ltcg: &[Value], cf: Option<Value>, form16: &Value) -> (ReturnDraft, Value) {
    let job = merged(
        json!({"employer_tan": TAN, "gross_salary": 10_000_000.0, "standard_deduction": 75_000.0}),
        std::slice::from_ref(form16),
    );
    let inp = return_input(json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": PAN, "name": "T",
        "salary": [job],
    }));
    let d = assemble(
        &inp,
        &summary(json!({
            "stcg": {"assets": stcg}, "ltcg": {"assets": ltcg},
            "carryforward_opening": cf.unwrap_or_else(|| json!({})),
        })),
    );
    let doc = get_builder("ITR-2", "2026-27")
        .unwrap()
        .build(&d, &inp, GENERATED_ON)
        .unwrap();
    (d, doc)
}

fn body(doc: &Value) -> &Value {
    &doc["ITR"]["ITR2"]
}

/// `_cf(stcl, ltcl)`: losses brought forward from FY 2022-23.
fn cf(stcl: f64, ltcl: f64) -> Value {
    let row = |x: f64| {
        if x == 0.0 {
            json!([])
        } else {
            json!([{"fy_label": "2022-23", "remaining_inr": x, "expires_fy_label": "2030-31",
                    "date_of_filing": "2023-07-01"}])
        }
    };
    json!({"stcl": row(stcl), "ltcl": row(ltcl)})
}

fn compute(buckets: &IncomeBuckets, fy: &str) -> ItrTaxComputation {
    tax(buckets, fy, Regime::New, TaxOptions::default())
}

fn salary(s: f64) -> IncomeBuckets {
    IncomeBuckets {
        salary: s,
        ..IncomeBuckets::default()
    }
}

/// `pytest.approx`: within a millionth.
#[track_caller]
fn assert_approx(got: f64, want: f64) {
    assert!((got - want).abs() <= want.abs() * 1e-6, "{got} != {want}");
}

fn none() -> Value {
    json!({})
}

// ── salary ────────────────────────────────────────────────────────────────────

// Ports test_gross_salary_is_salary_plus_perquisites.
#[test]
fn gross_salary_is_salary_plus_perquisites() {
    let (_, doc) = run(&[], &[], None, &json!({"perquisites": 4_000_000.0}));
    let s = &body(&doc)["ScheduleS"]["Salaries"][0]["Salarys"];
    assert_eq!(
        (
            num(&s["Salary"]),
            num(&s["ValueOfPerquisites"]),
            num(&s["GrossSalary"])
        ),
        (6_000_000.0, 4_000_000.0, 10_000_000.0)
    );
}

// ── losses ────────────────────────────────────────────────────────────────────

// Ports test_a_same_year_loss_reduces_total_income_once.
#[test]
fn a_same_year_loss_reduces_total_income_once() {
    let (_, doc) = run(
        &[
            asset(500_000.0, Some(900_000.0), &none()),
            asset(-300_000.0, Some(100_000.0), &none()),
        ],
        &[],
        None,
        &none(),
    );
    let b = body(&doc);
    assert_eq!(num(&b["PartB-TI"]["TotalIncome"]), 9_925_000.0 + 200_000.0);
    // That cell is for house-property/OS losses.
    assert_eq!(num(&b["PartB-TI"]["CurrentYearLoss"]), 0.0);
    let report = validate(&doc, "ITR-2");
    assert!(report.ok(), "{}", report.render());
}

// Ports test_stcl_against_ltcg_is_reported_in_its_own_cells.
#[test]
fn stcl_against_ltcg_is_reported_in_its_own_cells() {
    let (_, doc) = run(
        &[asset(-12_000.0, Some(168_000.0), &none())],
        &[asset(
            31_000.0,
            Some(600_000.0),
            &json!({"ltcg_exempt_eligible": true, "ltcg_lots": [lot(100.0, 5_690.0, 6_000.0)]}),
        )],
        Some(cf(1_000_000.0, 300_000.0)),
        &none(),
    );
    let b = body(&doc);
    let cg = &b["ScheduleCGFor23"];
    assert_eq!(num(&cg["ShortTermCapGainFor23"]["TotalSTCG"]), -12_000.0);
    assert_eq!(num(&cg["SumOfCGIncm"]), 19_000.0);
    let cur = &cg["CurrYrLosses"];
    assert_eq!(num(&cur["InLossSetOff"]["StclSetoff20Per"]), 12_000.0);
    assert_eq!(num(&cur["InLossSetOff"]["LtclSetOff12_5Per"]), 0.0);
    assert_eq!(num(&cur["TotLossSetOff"]["StclSetoff20Per"]), 12_000.0);
    for (cell, want) in [
        ("CurrYearIncome", 31_000.0),
        ("StclSetoff20Per", 12_000.0),
        ("CurrYrCapGain", 19_000.0),
    ] {
        assert_eq!(num(&cur["InLtcg12_5Per"][cell]), want, "{cell}");
    }
    // Brought-forward LTCL (usable only here) goes before the more flexible STCL.
    let left = &b["ScheduleCFL"]["TotalLossCFSummary"]["LossSummaryDetail"];
    assert_eq!(num(&left["TotalLTCGPTILossCF"]), 300_000.0 - 19_000.0);
    assert_eq!(num(&left["TotalSTCGPTILossCF"]), 1_000_000.0);
    assert_eq!(num(&b["PartB-TI"]["CapGain"]["TotalCapGains"]), 19_000.0);
    assert_eq!(num(&b["PartB-TI"]["BroughtFwdLossesSetoff"]), 19_000.0);
    assert_eq!(num(&b["PartB-TI"]["IncChargeableTaxSplRates"]), 0.0);
    assert!(b.get("ScheduleSI").is_none());
    let report = validate(&doc, "ITR-2");
    assert!(report.ok(), "{}", report.render());
}

// Ports test_cyla_and_bfla_carry_every_head.
#[test]
fn cyla_and_bfla_carry_every_head() {
    let (_, doc) = run(
        &[asset(50_000.0, Some(80_000.0), &none())],
        &[],
        None,
        &none(),
    );
    let b = body(&doc);
    for (head, amount) in [("Salary", 9_925_000.0), ("STCG20Per", 50_000.0)] {
        assert_eq!(
            num(&b["ScheduleCYLA"][head]["IncCYLA"]["IncOfCurYrAfterSetOff"]),
            amount,
            "{head}"
        );
        assert_eq!(
            num(&b["ScheduleBFLA"][head]["IncBFLA"]["IncOfCurYrAfterSetOffBFLosses"]),
            amount,
            "{head}"
        );
    }
}

// Ports test_slab_rated_long_term_gain_is_not_taxed_at_12_5_percent.
#[test]
fn slab_rated_long_term_gain_is_not_taxed_at_12_5_percent() {
    let (d, _) = run(
        &[],
        &[asset(40_000.0, Some(90_000.0), &json!({"is_slab": true}))],
        None,
        &none(),
    );
    assert_eq!(d.buckets.stcg_slab, 40_000.0);
    assert_eq!(d.buckets.ltcg_other_12_5, 0.0);
}

// ── Schedule CG ───────────────────────────────────────────────────────────────

// Ports test_schedule_cg_reports_the_real_consideration_and_cost.
#[test]
fn schedule_cg_reports_the_real_consideration_and_cost() {
    let (_, doc) = run(
        &[asset(50_000.0, Some(800_000.0), &none())],
        &[asset(20_000.0, Some(300_000.0), &none())],
        None,
        &none(),
    );
    let cg = &body(&doc)["ScheduleCGFor23"];
    let st = &cg["ShortTermCapGainFor23"]["EquityMFonSTT"][0]["EquityMFonSTTDtls"];
    assert_eq!(
        (
            num(&st["FullConsideration"]),
            num(&st["DeductSec48"]["TotalDedn"]),
            num(&st["BalanceCG"])
        ),
        (800_000.0, 750_000.0, 50_000.0)
    );
    let lt = &cg["LongTermCapGain23"]["SaleofAssetNADtls"]["SaleofAssetNA"];
    assert_eq!(
        (
            num(&lt["FullConsideration"]),
            num(&lt["DeductSec48"]["AquisitCost"])
        ),
        (300_000.0, 280_000.0)
    );
}

// Ports test_foreign_shares_are_reported_as_unquoted_even_at_zero_gain.
#[test]
fn foreign_shares_are_reported_as_unquoted_even_at_zero_gain() {
    let (_, doc) = run(
        &[asset(
            0.0,
            Some(700_000.0),
            &json!({"is_slab": true, "asset_type": "STOCK_US"}),
        )],
        &[],
        None,
        &none(),
    );
    let row = &body(&doc)["ScheduleCGFor23"]["ShortTermCapGainFor23"]["SaleOnOtherAssets"];
    assert_eq!(num(&row["FullValueConsdRecvUnqshr"]), 700_000.0);
    assert_eq!(num(&row["FullConsideration"]), 700_000.0);
    assert_eq!(num(&row["DeductSec48"]["TotalDedn"]), 700_000.0);
}

// Ports test_four_decimal_units_pass_validation.
#[test]
fn four_decimal_units_pass_validation() {
    let (_, doc) = run(
        &[],
        &[asset(
            39_653.0,
            None,
            &json!({"ltcg_exempt_eligible": true, "ltcg_lots": [lot(39_653.026, 10.0, 11.0)]}),
        )],
        None,
        &none(),
    );
    let rendered = validate(&doc, "ITR-2").render();
    assert!(!rendered.contains("NumSharesUnits"), "{rendered}");
}

// ── tax ───────────────────────────────────────────────────────────────────────

// Ports test_total_income_is_rounded_to_ten_rupees.
#[test]
fn total_income_is_rounded_to_ten_rupees() {
    let (d, doc) = run(&[], &[], None, &json!({"gross_salary": 10_075_004.0}));
    assert_eq!(num(&body(&doc)["PartB-TI"]["TotalIncome"]), 10_000_000.0);
    assert_eq!(d.tax.normal_tax_inr, 2_580_000.0);
}

// Ports test_gross_tax_liability_includes_cess_and_amt_cells_stay_zero.
#[test]
fn gross_tax_liability_includes_cess_and_amt_cells_stay_zero() {
    let (_, doc) = run(&[], &[], None, &none());
    let tti = &body(&doc)["PartB_TTI"];
    let c = &tti["ComputationOfTaxLiability"];
    assert_eq!(
        num(&c["GrossTaxLiability"]),
        num(&c["TaxPayableOnRebate"]) + num(&c["TotalSurcharge"]) + num(&c["EducationCess"])
    );
    assert_eq!(num(&c["GrossTaxLiability"]), num(&c["NetTaxLiability"]));
    assert_eq!(
        num(&c["NetTaxLiability"]),
        num(&c["GrossTaxPay"]["TaxInc17"])
    );
    assert_eq!(num(&c["SurchargeOnAboveCrore"]), num(&c["TotalSurcharge"]));
    assert!(num(&c["TotalSurcharge"]) > 0.0);
    for cell in ["Surcharge", "HealthEduCess", "TotalTaxPayablDeemedTotInc"] {
        assert_eq!(num(&tti[cell]), 0.0, "{cell}");
    }
}

// Ports test_new_regime_surcharge_stops_at_25_percent (each of its three years).
#[test]
fn new_regime_surcharge_stops_at_25_percent() {
    for fy in ["2024-25", "2025-26", "2026-27"] {
        let t = compute(&salary(100_000_000.0), fy);
        assert_approx(t.surcharge_inr, t.normal_tax_inr * 0.25);
    }
}

// Ports test_old_regime_surcharge_still_reaches_37_percent.
#[test]
fn old_regime_surcharge_still_reaches_37_percent() {
    let t = tax(
        &salary(100_000_000.0),
        "2025-26",
        Regime::Old,
        TaxOptions::default(),
    );
    assert_approx(t.surcharge_inr, t.normal_tax_inr * 0.37);
}

// Ports test_surcharge_marginal_relief_just_above_50_lakh.
#[test]
fn surcharge_marginal_relief_just_above_50_lakh() {
    // Tax at 50L is 10,80,000; at 50.1L it may rise by at most the extra 10,000.
    let t = compute(&salary(5_010_000.0), "2025-26");
    assert_eq!(t.normal_tax_inr, 1_083_000.0);
    assert_eq!(t.surcharge_inr, 7_000.0);
    assert_eq!(t.surcharge_before_relief_inr, 108_300.0);
}

// Ports test_surcharge_marginal_relief_at_a_higher_band_counts_the_lower_bands_surcharge.
#[test]
fn surcharge_marginal_relief_at_a_higher_band_counts_the_lower_bands_surcharge() {
    // At 1 cr: tax 25,80,000 + 10% surcharge. Rs 10,000 more income cannot cost more.
    let t = compute(&salary(10_010_000.0), "2025-26");
    assert_eq!(
        t.normal_tax_inr + t.surcharge_inr,
        2_580_000.0 * 1.10 + 10_000.0
    );
}

// ── s.87A ─────────────────────────────────────────────────────────────────────

// Ports test_87a_threshold_counts_special_rate_gains (a Rust name cannot start with a digit).
#[test]
fn threshold_87a_counts_special_rate_gains() {
    // Rs 11L of salary alone is rebated; with Rs 10L of LTCG total income is Rs 21L.
    let t = compute(
        &IncomeBuckets {
            salary: 1_100_000.0,
            ltcg_112a: 1_000_000.0,
            ..IncomeBuckets::default()
        },
        "2025-26",
    );
    assert_eq!(t.rebate_87a_inr, 0.0);
}

// Ports test_87a_marginal_relief_measures_the_excess_of_total_income (renamed likewise).
#[test]
fn marginal_relief_87a_measures_the_excess_of_total_income() {
    // Total 12,10,000: tax on slab income may not exceed the Rs 10,000 excess.
    let t = compute(
        &IncomeBuckets {
            salary: 1_100_000.0,
            ltcg_112a: 110_000.0,
            ..IncomeBuckets::default()
        },
        "2025-26",
    );
    assert_eq!(t.normal_tax_inr - t.rebate_87a_inr, 10_000.0);
}

// ── Form 16 → return ──────────────────────────────────────────────────────────

// Ports test_employer_nps_is_deducted_once_under_the_new_regime.
#[test]
fn employer_nps_is_deducted_once_under_the_new_regime() {
    let (d, doc) = run(
        &[],
        &[],
        None,
        &json!({
            "gross_salary": 2_500_000.0, "total_taxable_income": 2_325_000.0, "tds": 400_000.0,
            "chapter_via": {"Section80CCDEmployer": 100_000.0, "Section80C": 150_000.0},
        }),
    );
    let b = body(&doc);
    // Not the figure already net of VI-A.
    assert_eq!(num(&b["PartB-TI"]["Salaries"]), 2_425_000.0);
    let via = &b["ScheduleVIA"]["DeductUndChapVIA"];
    assert_eq!(
        (
            num(&via["Section80CCDEmployer"]),
            via.get("Section80C").map_or(0.0, num)
        ),
        (100_000.0, 0.0)
    );
    assert_eq!(num(&b["PartB-TI"]["DeductionsUnderScheduleVIA"]), 100_000.0);
    assert_eq!(num(&b["PartB-TI"]["TotalIncome"]), 2_325_000.0);
    assert_eq!(d.regime_comparison.new.chapter_via_inr, 100_000.0);
    assert_eq!(d.regime_comparison.old.chapter_via_inr, 250_000.0);
}

// Ports test_salary_tds_is_listed_and_counted_as_paid.
#[test]
fn salary_tds_is_listed_and_counted_as_paid() {
    let (_, doc) = run(
        &[],
        &[],
        None,
        &json!({"tds": 400_000.0, "employer_name": "Acme", "profits_in_lieu": 5_000.0}),
    );
    let b = body(&doc);
    let tds = &b["ScheduleTDS1"];
    assert_eq!(num(&tds["TotalTDSonSalaries"]), 400_000.0);
    assert_eq!(num(&tds["TDSonSalary"][0]["TotalTDSSal"]), 400_000.0);
    assert_eq!(num(&tds["TDSonSalary"][0]["IncChrgSal"]), 9_925_000.0);
    let paid = &b["PartB_TTI"]["TaxPaid"]["TaxesPaid"];
    assert_eq!(num(&paid["TDS"]), 400_000.0);
    assert_eq!(num(&paid["TotalTaxesPaid"]), 400_000.0);
    assert_eq!(
        num(&b["ScheduleS"]["Salaries"][0]["Salarys"]["ProfitsinLieuOfSalary"]),
        5_000.0
    );
}

// ── Unused basic exemption (provisos to s.111A, 112 and 112A) ─────────────────

// Ports test_unused_basic_exemption_covers_special_rate_gains.
#[test]
fn unused_basic_exemption_covers_special_rate_gains() {
    let t = compute(
        &IncomeBuckets {
            salary: 100_000.0,
            stcg_111a: 100_000.0,
            ..IncomeBuckets::default()
        },
        "2025-26",
    );
    assert_eq!(t.total_tax_inr, 0.0);
}

// Ports test_unused_basic_exemption_is_used_against_the_highest_rate_first.
#[test]
fn unused_basic_exemption_is_used_against_the_highest_rate_first() {
    // 4L limit - 1L salary = 3L: all 2L of STCG, then 1L of the other LTCG.
    let t = compute(
        &IncomeBuckets {
            salary: 100_000.0,
            stcg_111a: 200_000.0,
            ltcg_other_12_5: 1_500_000.0,
            ..IncomeBuckets::default()
        },
        "2025-26",
    );
    assert_eq!(
        (t.stcg_111a_taxable, t.ltcg_other_taxable),
        (0.0, 1_400_000.0)
    );
}

// Ports test_non_residents_get_no_such_adjustment.
#[test]
fn non_residents_get_no_such_adjustment() {
    let t = tax(
        &IncomeBuckets {
            salary: 100_000.0,
            stcg_111a: 100_000.0,
            ..IncomeBuckets::default()
        },
        "2025-26",
        Regime::New,
        TaxOptions {
            resident: false,
            ..TaxOptions::default()
        },
    );
    assert_eq!(t.stcg_111a_tax_inr, 20_000.0);
}
