//! Ported from the Python unit tests of the tax computation (both regimes), deductions,
//! the choice of form, identity and HUF returns, and the unit parts of the filing-type tests.
//! Tests that need the draft assembler or the builders come with them (B7, E). All details
//! are made up.
#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::redundant_closure_for_method_calls,
    clippy::needless_pass_by_value,
    clippy::assert_is_empty
)] // exact figures, as the Python tests compare them

use deductions::{allowed_for, claims, fit, limit_claims};
use dhan_domain::Fy;
use dhan_itr::form_selector::FormSelectionInput;
use dhan_itr::input::{Dict, FilingKind, Regime, ReturnInput};
use dhan_itr::*;
use dhan_rules::{IncomeTax, TaxRules};
use identity::missing_facts;
use jiff::civil::date;
use serde_json::json;

fn rules(fy: &str) -> &'static IncomeTax {
    TaxRules::bundled()
        .year(fy.parse::<Fy>().unwrap())
        .unwrap()
        .income_tax()
        .unwrap()
}

fn tax_with(b: IncomeBuckets, fy: &str, regime: Regime, options: TaxOptions) -> ItrTaxComputation {
    let r = rules(fy);
    compute_return_tax(&b, regime, r.regime(regime), &r.itr_rates, options)
}

fn tax(b: IncomeBuckets) -> ItrTaxComputation {
    tax_with(b, "2025-26", Regime::New, TaxOptions::default())
}

fn old(b: IncomeBuckets) -> ItrTaxComputation {
    tax_with(b, "2025-26", Regime::Old, TaxOptions::default())
}

fn salary(s: f64) -> IncomeBuckets {
    IncomeBuckets {
        salary: s,
        ..Default::default()
    }
}

// ── new regime ────────────────────────────────────────────────────────────────

#[test]
fn salary_at_the_rebate_ceiling_pays_nothing() {
    let t = tax(salary(1_200_000.0));
    assert_eq!(
        (t.normal_tax_inr, t.rebate_87a_inr, t.total_tax_inr),
        (60_000.0, 60_000.0, 0.0)
    );
}

#[test]
fn salary_above_rebate_pays_slab_tax_plus_cess() {
    let t = tax(salary(1_600_000.0));
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (0.0, 124_800.0));
}

#[test]
fn marginal_relief_just_above_the_87a_threshold() {
    let t = tax(salary(1_250_000.0));
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (17_500.0, 52_000.0));
}

#[test]
fn stcg_at_slab_counts_as_normal_income() {
    let t = tax(IncomeBuckets {
        stcg_slab: 500_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.normal_income, t.rebate_87a_inr, t.total_tax_inr),
        (500_000.0, 5_000.0, 0.0)
    );
}

#[test]
fn the_112a_exemption_and_rate_and_no_rebate_on_it() {
    let t = tax(IncomeBuckets {
        salary: 400_000.0,
        ltcg_112a: 300_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.ltcg_112a_taxable, t.ltcg_112a_tax_inr, t.total_tax_inr),
        (175_000.0, 21_875.0, 22_750.0)
    );
    assert_eq!(t.rebate_87a_inr, 0.0);
    let t = tax(IncomeBuckets {
        salary: 700_000.0,
        ltcg_112a: 300_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.rebate_87a_inr, t.ltcg_112a_tax_inr, t.total_tax_inr),
        (15_000.0, 21_875.0, 22_750.0)
    );
}

#[test]
fn stcg_111a_rate() {
    let t = tax(IncomeBuckets {
        salary: 400_000.0,
        stcg_111a: 100_000.0,
        ..Default::default()
    });
    assert_eq!((t.stcg_111a_tax_inr, t.total_tax_inr), (20_000.0, 20_800.0));
}

#[test]
fn surcharge_on_slab_income_and_the_cap_on_gains() {
    let t = tax(IncomeBuckets {
        other_interest: 6_000_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.normal_tax_inr, t.surcharge_inr, t.total_tax_inr),
        (1_380_000.0, 138_000.0, 1_578_720.0)
    );
    let t = tax(IncomeBuckets {
        salary: 400_000.0,
        ltcg_other_12_5: 25_000_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.ltcg_other_tax_inr, t.surcharge_inr, t.total_tax_inr),
        (3_125_000.0, 468_750.0, 3_737_500.0)
    );
}

#[test]
fn surcharge_on_dividends_is_capped_at_15_percent() {
    let t = tax(IncomeBuckets {
        salary: 20_000_000.0,
        dividends: 10_000_000.0,
        ..Default::default()
    });
    let share = t.normal_tax_inr / 3.0;
    assert!((t.surcharge_inr - (2.0 * share * 0.25 + share * 0.15)).abs() < 1e-6);
    let same_without = tax(salary(30_000_000.0));
    assert!((same_without.surcharge_inr - t.normal_tax_inr * 0.25).abs() < 1e-6);
}

#[test]
fn foreign_dividends_and_the_foreign_tax_credit() {
    let t = tax(IncomeBuckets {
        foreign_dividends: 500_000.0,
        ..Default::default()
    });
    assert_eq!(
        (t.normal_income, t.rebate_87a_inr, t.total_tax_inr),
        (500_000.0, 5_000.0, 0.0)
    );
    let interest = IncomeBuckets {
        other_interest: 1_600_000.0,
        ..Default::default()
    };
    for (credit, allowed, left) in [
        (24_800.0, 24_800.0, 100_000.0),
        (999_999_999.0, 124_800.0, 0.0),
        (0.0, 0.0, 124_800.0),
    ] {
        let t = tax_with(
            interest,
            "2025-26",
            Regime::New,
            TaxOptions {
                ftc_inr: credit,
                ..TaxOptions::default()
            },
        );
        assert_eq!((t.ftc_inr, t.total_tax_inr), (allowed, left));
    }
}

#[test]
fn the_years_rebate_and_rates() {
    let r = rules("2025-26").new.rebate_87a.unwrap();
    assert_eq!(
        (
            r.income_threshold.to_rupees_f64(),
            r.max_rebate.to_rupees_f64()
        ),
        (1_200_000.0, 60_000.0)
    );
    let r = rules("2024-25").new.rebate_87a.unwrap();
    assert_eq!(
        (
            r.income_threshold.to_rupees_f64(),
            r.max_rebate.to_rupees_f64()
        ),
        (700_000.0, 25_000.0)
    );
    let rates = rules("2025-26").itr_rates;
    assert_eq!(
        (rates.stcg_111a_rate_pct, rates.ltcg_112a_rate_pct),
        (20.0, 12.5)
    );
    assert_eq!(rates.ltcg_112a_exemption.to_rupees_f64(), 125_000.0);
}

#[test]
fn an_unknown_regime_is_refused() {
    assert!("old-ish".parse::<Regime>().is_err());
    assert!(
        serde_json::from_value::<ReturnInput>(
            json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "regime": "flat"})
        )
        .is_err()
    );
}

// ── old regime ────────────────────────────────────────────────────────────────

#[test]
fn every_year_has_the_old_slabs() {
    for fy in ["2024-25", "2025-26", "2026-27"] {
        let o = &rules(fy).old;
        let slabs: Vec<_> = o
            .slabs
            .iter()
            .map(|s| (s.up_to.map(|p| p.to_rupees_f64()), s.rate_pct))
            .collect();
        assert_eq!(
            slabs,
            [
                (Some(250_000.0), 0.0),
                (Some(500_000.0), 5.0),
                (Some(1_000_000.0), 20.0),
                (None, 30.0)
            ]
        );
        let r = o.rebate_87a.unwrap();
        assert_eq!(
            (
                r.income_threshold.to_rupees_f64(),
                r.max_rebate.to_rupees_f64(),
                o.cess_pct
            ),
            (500_000.0, 12_500.0, 4.0)
        );
    }
}

#[test]
fn old_slabs_charge_30_percent_above_ten_lakh() {
    let t = old(salary(1_500_000.0));
    assert_eq!(
        (
            t.normal_tax_inr,
            t.rebate_87a_inr,
            t.cess_inr,
            t.total_tax_inr
        ),
        (262_500.0, 0.0, 10_500.0, 273_000.0)
    );
    assert_eq!(t.regime, Regime::Old);
    assert_eq!(tax(salary(1_500_000.0)).total_tax_inr, 109_200.0);
}

#[test]
fn the_old_rebate_covers_special_rate_gains() {
    let t = old(IncomeBuckets {
        stcg_111a: 400_000.0,
        ..Default::default()
    });
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (12_500.0, 18_200.0));
    let t = tax(IncomeBuckets {
        stcg_111a: 500_000.0,
        ..Default::default()
    });
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (0.0, 20_800.0));
}

#[test]
fn the_old_rebate_stops_above_five_lakh() {
    let t = old(salary(510_000.0));
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (0.0, 15_080.0));
}

#[test]
fn chapter_via_reduces_old_regime_income_up_to_the_income() {
    let o = |s, cv| {
        tax_with(
            salary(s),
            "2025-26",
            Regime::Old,
            TaxOptions {
                chapter_via_inr: cv,
                ..TaxOptions::default()
            },
        )
    };
    let t = o(1_000_000.0, 150_000.0);
    assert_eq!(
        (
            t.chapter_via_inr,
            t.normal_income,
            t.normal_tax_inr,
            t.total_tax_inr
        ),
        (150_000.0, 850_000.0, 82_500.0, 85_800.0)
    );
    let t = o(100_000.0, 500_000.0);
    assert_eq!(
        (t.chapter_via_inr, t.normal_income, t.total_tax_inr),
        (100_000.0, 0.0, 0.0)
    );
}

#[test]
fn the_new_regime_allows_only_the_surviving_sections() {
    let claim: Dict<f64> = [
        ("Section80C", 150_000.0),
        ("Section80CCDEmployer", 60_000.0),
        ("AnyOthSec80CCH", 5_000.0),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let r = rules("2025-26");
    let new: Vec<_> = limit_claims(&claim, r, Regime::New, 0.0, None, false)
        .into_iter()
        .collect();
    assert_eq!(
        new,
        [
            ("Section80CCDEmployer".to_owned(), 60_000),
            ("AnyOthSec80CCH".to_owned(), 5_000)
        ]
    );
    let old: Vec<_> = limit_claims(&claim, r, Regime::Old, 0.0, None, false)
        .into_values()
        .collect();
    assert_eq!(old, [150_000, 60_000, 5_000]);
}

#[test]
fn the_comparison_picks_the_cheaper_regime() {
    let r = rules("2025-26");
    let c = compare_regimes(
        &salary(1_500_000.0),
        r,
        PerRegime::default(),
        None,
        0.0,
        true,
        true,
    );
    assert_eq!(
        (
            c.new.total_tax_inr,
            c.old.total_tax_inr,
            c.better,
            c.saving_inr
        ),
        (109_200.0, 273_000.0, Regime::New, 163_800.0)
    );
    let both = serde_json::to_value(c).unwrap();
    assert_eq!(
        both.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["new", "old", "better", "saving_inr"]
    );
    let gains = IncomeBuckets {
        salary: 400_000.0,
        stcg_111a: 100_000.0,
        ..Default::default()
    };
    let c = compare_regimes(
        &gains,
        r,
        PerRegime {
            new: 0.0,
            old: 150_000.0,
        },
        None,
        0.0,
        true,
        true,
    );
    assert!(c.old.total_tax_inr < c.new.total_tax_inr && c.better == Regime::Old);
    let c = compare_regimes(
        &salary(1_000_000.0),
        r,
        PerRegime {
            new: 0.0,
            old: 150_000.0,
        },
        None,
        0.0,
        true,
        true,
    );
    assert_eq!(
        (c.old.normal_income, c.new.normal_income),
        (850_000.0, 1_000_000.0)
    );
}

#[test]
fn an_huf_gets_no_rebate_but_keeps_its_basic_exemption() {
    let options = TaxOptions {
        individual: false,
        ..TaxOptions::default()
    };
    let t = tax_with(
        IncomeBuckets {
            other_interest: 800_000.0,
            ..Default::default()
        },
        "2025-26",
        Regime::New,
        options,
    );
    assert_eq!((t.rebate_87a_inr, t.total_tax_inr), (0.0, 20_800.0));
    let t = tax_with(
        IncomeBuckets {
            stcg_111a: 300_000.0,
            ..Default::default()
        },
        "2025-26",
        Regime::New,
        options,
    );
    assert_eq!(t.total_tax_inr, 0.0);
}

#[test]
fn ten_rupee_rounding_as_python() {
    for (x, want) in [
        (1_234_564.99, 1_234_560.0),
        (1_234_565.0, 1_234_570.0),
        (-13.7, -10.0),
        (-16.0, -20.0),
        (4.9, 0.0),
        (5.0, 10.0),
    ] {
        assert_eq!(round_to_ten(x), want, "{x}");
    }
}

// ── salary and deductions ─────────────────────────────────────────────────────

fn identity() -> serde_json::Value {
    json!({
        "dob": "1985-04-12", "aadhaar": "999999990019",
        "address": {"line1": "1 Test Road", "line2": "Test Area", "city": "Test City", "state_code": "29",
                    "pin": 560038, "mobile": "9999999999", "email": "taxpayer@example.com"},
        "bank_accounts": [{"bank_name": "Test Bank", "account_number": "123456789", "ifsc": "TEST0000001",
                           "is_refund_account": true}],
        "verification": {"father_name": "Test Father"},
    })
}

fn inp(pan: &str, regime: &str, extra: serde_json::Value) -> ReturnInput {
    let mut doc = json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": pan,
                         "name": "Test Person", "regime": regime});
    for part in [identity(), extra] {
        doc.as_object_mut()
            .unwrap()
            .extend(part.as_object().unwrap().clone());
    }
    serde_json::from_value(doc).unwrap()
}

fn form(extra: serde_json::Value) -> serde_json::Value {
    let mut f = json!({"gross_salary": 2_000_000.0, "employer_tan": "BLRA00000Z"});
    f.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    f
}

#[test]
fn standard_deduction_and_professional_tax_depend_on_the_regime() {
    let i = inp(
        "ABCPE1234F",
        "old",
        json!({"salary": [form(json!({"standard_deduction": 75_000.0, "professional_tax": 2_500.0}))]}),
    );
    let r = rules("2025-26");
    let (n, o) = (
        salary_parts(&i, Regime::New, r),
        salary_parts(&i, Regime::Old, r),
    );
    assert_eq!((n.standard, n.professional, n.net), (75_000, 0, 1_925_000));
    assert_eq!(
        (o.standard, o.professional, o.net),
        (50_000, 2_500, 1_947_500)
    );
}

#[test]
fn two_employers_share_one_standard_deduction() {
    let i = inp(
        "ABCPE1234F",
        "new",
        json!({"salary": [form(json!({})), form(json!({}))]}),
    );
    assert_eq!(
        salary_parts(&i, Regime::New, rules("2025-26")).net,
        3_925_000
    );
}

#[test]
fn old_regime_exemptions_do_not_carry_into_the_new_one() {
    let r = rules("2025-26");
    let f = json!({"exemptions_10": 300_000.0, "opted_out_115bac": true});
    let i = inp("ABCPE1234F", "old", json!({"salary": [form(f.clone())]}));
    assert_eq!(
        (
            salary_parts(&i, Regime::Old, r).exempt,
            salary_parts(&i, Regime::New, r).exempt
        ),
        (300_000, 0)
    );
    let mut stated = f;
    stated["exemptions_10_new_regime"] = json!(100_000.0);
    let i = inp("ABCPE1234F", "old", json!({"salary": [form(stated)]}));
    assert_eq!(salary_parts(&i, Regime::New, r).exempt, 100_000);
}

fn allowed(regime: Regime, sections: serde_json::Value) -> Vec<(String, i64)> {
    let i = inp(
        "ABCPE1234F",
        "old",
        json!({"salary": [form(json!({"gross_salary": 1_000_000.0, "chapter_via": sections}))]}),
    );
    allowed_for(&i, regime, rules("2025-26"))
        .into_iter()
        .collect()
}

fn pairs(p: &[(&str, i64)]) -> Vec<(String, i64)> {
    p.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
}

#[test]
fn the_80c_family_shares_one_limit() {
    let a = allowed(
        Regime::Old,
        json!({"Section80C": 100_000.0, "Section80CCC": 30_000.0,
                                        "Section80CCDEmployeeOrSE": 60_000.0, "Section80CCD1B": 70_000.0}),
    );
    assert_eq!(
        a,
        pairs(&[
            ("Section80C", 100_000),
            ("Section80CCC", 30_000),
            ("Section80CCDEmployeeOrSE", 20_000),
            ("Section80CCD1B", 50_000)
        ])
    );
}

#[test]
fn employer_nps_is_limited_by_pay_and_regime() {
    assert_eq!(
        allowed(Regime::New, json!({"Section80CCDEmployer": 200_000.0})),
        pairs(&[("Section80CCDEmployer", 140_000)])
    );
    assert_eq!(
        allowed(Regime::Old, json!({"Section80CCDEmployer": 200_000.0})),
        pairs(&[("Section80CCDEmployer", 100_000)])
    );
}

#[test]
fn sections_without_a_simple_limit_pass_through() {
    assert_eq!(
        allowed(Regime::Old, json!({"Section80E": 400_000.0})),
        pairs(&[("Section80E", 400_000)])
    );
}

#[test]
fn ttb_is_for_seniors_and_tta_comes_from_savings_interest() {
    assert!(allowed(Regime::Old, json!({"Section80TTB": 50_000.0})).is_empty());
    let i = inp(
        "ABCHE1234F",
        "old",
        json!({"other_income": {"savings_interest": 13_000}}),
    );
    assert_eq!(
        claims(&i).into_iter().collect::<Vec<_>>(),
        [("Section80TTA".to_owned(), 13_000.0)]
    );
    let r = rules("2025-26");
    assert_eq!(
        allowed_for(&i, Regime::Old, r)
            .into_iter()
            .collect::<Vec<_>>(),
        pairs(&[("Section80TTA", 10_000)])
    );
    assert!(allowed_for(&i, Regime::New, r).is_empty());
}

#[test]
fn an_huf_cannot_claim_what_only_individuals_get() {
    let i = inp(
        "ABCHE1234F",
        "old",
        json!({"deductions": {"other": {"Section80E": 50_000, "Section80CCD1B": 50_000}}}),
    );
    assert!(allowed_for(&i, Regime::Old, rules("2025-26")).is_empty());
}

fn typed_claims() -> serde_json::Value {
    json!({
        "section_80c": [{"amount": 120_000, "reference": "POL-1"}, {"amount": 60_000, "reference": "PPF-2"}],
        "health": {"self_premium": 28_000, "self_insurer": "Test Insurer", "self_policy": "H-1",
                   "parents_premium": 40_000, "parents_insurer": "Test Insurer", "parents_policy": "H-2",
                   "parents_senior": true},
    })
}

#[test]
fn typed_claims_are_limited_and_replace_the_form16_figure() {
    let i = inp(
        "ABCPE1234F",
        "old",
        json!({"deductions": typed_claims(), "salary": [form(json!({"chapter_via": {"Section80C": 100_000.0}}))]}),
    );
    assert_eq!(
        claims(&i).into_iter().collect::<Vec<_>>(),
        [
            ("Section80C".to_owned(), 180_000.0),
            ("Section80D".to_owned(), 68_000.0)
        ]
    );
    assert_eq!(
        allowed_for(&i, Regime::Old, rules("2025-26"))
            .into_iter()
            .collect::<Vec<_>>(),
        pairs(&[("Section80C", 150_000), ("Section80D", 65_000)])
    );
    let s = deductions::schedules(&i);
    assert_eq!(s["Schedule80C"]["TotalAmt"], 180_000);
    assert_eq!(
        s["Schedule80D"]["Sec80DSelfFamSrCtznHealth"]["EligibleAmountOfDedn"],
        65_000
    );
    assert_eq!(
        s["Schedule80D"]["Sec80DSelfFamSrCtznHealth"]["Sec80DParentsSrCtznHIDtls"]["TotalPayments"],
        40_000
    );
}

#[test]
fn health_checkups_share_one_small_limit() {
    let health = json!({"self_premium": 10_000, "self_checkup": 4_000, "parents_premium": 10_000, "parents_checkup": 4_000});
    let i = inp(
        "ABCPE1234F",
        "old",
        json!({"deductions": {"health": health}}),
    );
    assert_eq!(
        allowed_for(&i, Regime::Old, rules("2025-26"))["Section80D"],
        25_000
    );
}

#[test]
fn deductions_stop_at_the_income_available() {
    let claimed: Dict<i64> = [
        ("Section80C".to_owned(), 150_000),
        ("Section80D".to_owned(), 25_000),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        fit(&claimed, 160_000.0).into_values().collect::<Vec<_>>(),
        [150_000, 10_000]
    );
}

#[test]
fn missing_policy_numbers_and_unsupported_schedules_are_pointed_out() {
    let i = inp(
        "ABCPE1234F",
        "old",
        json!({"salary": [form(json!({"chapter_via": {"Section80C": 50_000.0, "Section80G": 5_000.0}}))]}),
    );
    let w = deductions::notes(&i).join("\n");
    assert!(w.contains("80C") && w.contains("80G"), "{w}");
}

#[test]
fn employer_reported_deductions_left_out_are_named() {
    let mut i = inp(
        "ABCPE1234F",
        "old",
        json!({"prefill": {"deductions": {"Section80CCDEmployer": 123_456.0, "Section80C": 1_500.4}}}),
    );
    let r = rules("2025-26");
    assert_eq!(
        deductions::unused_reported(&i, r).unwrap(),
        "Your employer reported deductions this return does not use: 80CCD (employer) Rs 123,456, 80C Rs 1,500. Add them under Deductions if you can prove them"
    );
    i.regime = Regime::New;
    assert!(
        deductions::unused_reported(&i, r)
            .unwrap()
            .contains("80CCD (employer)")
    );
    assert!(
        !deductions::unused_reported(&i, r)
            .unwrap()
            .contains("80C Rs")
    );
}

// ── form choice ───────────────────────────────────────────────────────────────

#[test]
fn itr1_or_itr2() {
    let base = FormSelectionInput::default;
    assert_eq!(select_form(&base()).form, "ITR1");
    let itr2 = |f: FormSelectionInput| select_form(&f).form == "ITR2";
    assert!(itr2(FormSelectionInput {
        total_income: 5_100_000.0,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        has_foreign_assets: true,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        has_foreign_income: true,
        ..base()
    }));
    assert!(!itr2(FormSelectionInput {
        ltcg_112a: 125_000.0,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        ltcg_112a: 125_001.0,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        stcg_111a: 1.0,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        other_capital_gains: 1.0,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        has_carry_forward_losses: true,
        ..base()
    }));
    assert!(!itr2(FormSelectionInput {
        house_property_count: 1,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        house_property_count: 2,
        ..base()
    }));
    for status in [input::ResidentialStatus::Nri, input::ResidentialStatus::Nor] {
        assert!(itr2(FormSelectionInput {
            residential_status: status,
            ..base()
        }));
    }
    assert!(itr2(FormSelectionInput {
        has_unlisted_shares: true,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        has_crypto: true,
        ..base()
    }));
    assert!(itr2(FormSelectionInput {
        is_huf: true,
        ..base()
    }));
    let sel = select_form(&FormSelectionInput {
        has_foreign_assets: true,
        ltcg_112a: 300_000.0,
        stcg_111a: 50_000.0,
        ..base()
    });
    assert!(sel.form == "ITR2" && sel.reasons.len() >= 2);
}

// ── identity ──────────────────────────────────────────────────────────────────

fn karta() -> serde_json::Value {
    json!({"name": "Test Karta", "pan": "ABCPE1234F", "father_name": "Karta Father"})
}

#[test]
fn complete_details_pass() {
    assert_eq!(
        missing_facts(&inp("ABCPE1234F", "new", json!({}))),
        Vec::<String>::new()
    );
    assert_eq!(
        missing_facts(&inp(
            "ABCHE1234F",
            "new",
            json!({"aadhaar": "", "verification": karta()})
        )),
        Vec::<String>::new()
    );
}

#[test]
fn an_empty_return_lists_everything_it_needs() {
    let empty = ReturnInput::new(1, "2025-26".parse().unwrap());
    assert_eq!(empty.ay_label, "2026-27");
    let text = missing_facts(&empty).join("\n");
    for fact in [
        "PAN",
        "name",
        "date of birth",
        "Aadhaar",
        "address",
        "city",
        "state",
        "PIN",
        "mobile",
        "email",
        "father",
        "bank account",
    ] {
        assert!(text.contains(fact), "{fact}");
    }
}

#[test]
fn malformed_details_are_listed() {
    let addr = |k: &str, v: serde_json::Value| {
        let mut a = identity()["address"].clone();
        a[k] = v;
        json!({"address": a})
    };
    let bank = |k: &str, v: serde_json::Value| {
        let mut b = identity()["bank_accounts"][0].clone();
        b[k] = v;
        json!({"bank_accounts": [b]})
    };
    for (change, hint) in [
        (json!({"dob": "12/04/1985"}), "date of birth"),
        (json!({"aadhaar": "123"}), "Aadhaar"),
        (addr("mobile", json!("12345")), "mobile"),
        (addr("pin", json!(12)), "PIN"),
        (addr("state_code", json!("Karnataka")), "state"),
        (bank("is_refund_account", json!(false)), "refund"),
        (bank("ifsc", json!("BAD")), "IFSC"),
    ] {
        let missing = missing_facts(&inp("ABCPE1234F", "new", change));
        assert!(
            missing.iter().any(|m| m.contains(hint)),
            "{hint}: {missing:?}"
        );
    }
}

#[test]
fn an_huf_return_without_karta_details_is_blocked() {
    assert!(
        missing_facts(&inp("ABCHE1234F", "new", json!({})))
            .iter()
            .any(|m| m.contains("own PAN of the Karta"))
    );
}

#[test]
fn names_and_bank_rows_in_the_forms_shape() {
    let i = inp(
        "ABCPE1234F",
        "new",
        json!({"name": "", "first_name": "Asha", "middle_name": "M", "last_name": "Test"}),
    );
    assert_eq!(
        serde_json::Value::from(identity::assessee_name(&i)),
        json!({"FirstName": "Asha", "MiddleName": "M", "SurNameOrOrgName": "Test"})
    );
    assert_eq!(i.full_name(), "Asha M Test");
    let (personal, address) = identity::optional_cells(&i);
    assert_eq!(personal["AadhaarCardNo"], "999999990019");
    assert_eq!(address["PinCode"], 560038);
    assert_eq!(
        identity::bank_rows(&i.bank_accounts),
        [json!({
        "IFSCCode": "TEST0000001", "BankName": "Test Bank", "BankAccountNo": "123456789",
        "AccountType": "SB", "UseForRefund": "true"})]
    );
}

// ── filing ────────────────────────────────────────────────────────────────────

fn filing(kind: &str, receipt: &str, filed_on: &str) -> ReturnInput {
    serde_json::from_value(
        json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
        "filing": {"kind": kind, "receipt_no": receipt, "filed_on": filed_on}}),
    )
    .unwrap()
}

#[test]
fn dates_that_do_not_fit_are_pointed_out() {
    let due = Some(date(2026, 7, 31));
    let said = |i: &ReturnInput, today| filing::notes(i, due, today, None).join(" ");
    assert_eq!(said(&filing("original", "", ""), date(2026, 7, 1)), "");
    assert!(said(&filing("original", "", ""), date(2026, 8, 1)).contains("late"));
    assert!(said(&filing("original", "", ""), date(2026, 8, 1)).contains("31 July 2026"));
    assert!(said(&filing("late", "", ""), date(2026, 7, 1)).contains("not passed"));
    assert!(said(&filing("late", "", ""), date(2027, 1, 1)).contains("31 December 2026"));
    assert!(said(&filing("revised", "", ""), date(2027, 1, 1)).contains("fee"));
}

#[test]
fn what_stops_the_file_and_the_cells() {
    let mut i = filing("revised", "12345", "2026-03-01");
    let p = filing::problems(&i, None).join(" ");
    assert!(
        p.contains("15-digit") && p.contains("date the first return"),
        "{p}"
    );
    i.filing.receipt_no = " 123456789012345 ".into();
    i.filing.filed_on = "2026-08-10".into();
    assert!(filing::problems(&i, Some(date(2026, 7, 31))).is_empty());
    i.regime = Regime::Old;
    assert!(
        filing::problems(&i, Some(date(2026, 7, 31)))
            .iter()
            .any(|m| m.contains("cannot use the old regime"))
    );
    assert_eq!(
        serde_json::Value::from(filing::cells(&i)),
        json!({
        "ReturnFileSec": 17, "OptOutNewTaxRegime": "Y", "ReceiptNo": "123456789012345", "OrigRetFiledDate": "2026-08-10"})
    );
    i.filing.kind = FilingKind::Late;
    assert_eq!(filing::cells(&i)["ReturnFileSec"], 12);
    let n = filing::notes(
        &filing("revised", "", ""),
        None,
        date(2026, 9, 1),
        Some(Regime::Old),
    )
    .join(" ");
    assert!(n.contains("first return used the old regime"));
}

// ── the input document ────────────────────────────────────────────────────────

#[test]
fn a_python_document_reads_back_unchanged() {
    let doc = json!({"member_id": 7, "fy_label": "2025-26", "ay_label": "2026-27", "unknown_field": 1,
                     "salary": [{"chapter_via": {"Section80CCDEmployer": 1.0, "Section80C": 2.0}}],
                     "settled": {"tds_others": {"ours": 1.0, "theirs": 2.0}}});
    let i: ReturnInput = serde_json::from_value(doc).unwrap();
    assert_eq!(
        i.salary[0].chapter_via.keys().collect::<Vec<_>>(),
        ["Section80CCDEmployer", "Section80C"]
    );
    let back = serde_json::to_value(&i).unwrap();
    assert_eq!(back["address"]["country_code"], "91");
    assert_eq!(back["foreign"]["country"], "UNITED STATES OF AMERICA");
    assert_eq!(back["regime"], "new");
    assert!(back.get("unknown_field").is_none());
    let keys: Vec<_> = back.as_object().unwrap().keys().take(5).collect();
    assert_eq!(
        keys,
        [
            "member_id",
            "fy_label",
            "ay_label",
            "regime",
            "residential_status"
        ]
    );
    assert_eq!(
        serde_json::from_value::<ReturnInput>(back.clone()).unwrap(),
        i
    );
}

#[test]
fn what_pydantic_refuses() {
    let i = inp(
        "ABCPE1234F",
        "new",
        json!({"residence_condition": "12", "challans": [{"amount": -1.0}]}),
    );
    assert_eq!(i.problems().len(), 2);
    assert!(
        inp("ABCPE1234F", "new", json!({"residence_condition": "3"}))
            .problems()
            .is_empty()
    );
}

#[test]
fn huf_and_full_name() {
    assert!(inp(" abche1234f ", "new", json!({})).is_huf());
    assert!(!inp("ABCPE1234F", "new", json!({})).is_huf());
    assert_eq!(
        inp("ABCPE1234F", "new", json!({"name": " Asha "})).full_name(),
        "Asha"
    );
}

// ── the estimate ──────────────────────────────────────────────────────────────

#[test]
fn the_estimate_charges_each_kind_what_it_adds() {
    let r = rules("2025-26");
    let mut income = YearIncome {
        salary: 1_000_000.0,
        ..YearIncome::default()
    };
    for (k, v) in [
        ("rent", 0.0),
        ("other", 0.0),
        ("interest", 300_000.0),
        ("dividends", 0.0),
    ] {
        income.slab.insert(k.into(), v);
    }
    income.gains[dhan_engine::Bucket::Ltcg112a] = 200_000.0;
    let e = estimate_tax(&income, &r.new, &r.itr_rates, true);
    assert_eq!(
        e.tax.keys().collect::<Vec<_>>(),
        [
            "rent",
            "other",
            "interest",
            "dividends",
            "stcg_slab",
            "stcg_111a",
            "ltcg_other_12_5",
            "ltcg_112a"
        ]
    );
    // Rs 10L salary pays nothing (rebate); with Rs 3L interest the slab income is Rs 13L.
    assert_eq!(e.taxable["ltcg_112a"], 75_000.0);
    assert_eq!(e.exemption_used, 125_000.0);
    assert!(e.total > 0.0);
    assert_eq!(e.slab_pct, 15.0);
}

// ── review fixes ──────────────────────────────────────────────────────────────

#[test]
fn debug_output_hides_identity_numbers() {
    let i = inp("ABCPE1234F", "new", json!({}));
    let text = format!("{i:?} {:?} {:?}", i.address, i.bank_accounts);
    for secret in [
        "ABCPE1234F",
        "999999990019",
        "123456789",
        "9999999999",
        "taxpayer@example.com",
        "1985-04-12",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(text.contains("2025-26"));
}

#[test]
fn huge_or_negative_amounts_are_refused_and_cannot_overflow() {
    let huge = inp(
        "ABCPE1234F",
        "old",
        json!({
        "salary": [{"gross_salary": 1e19, "exemptions_10": -1e19, "chapter_via": {"Section80CCDEmployer": 1e19}},
                   {"gross_salary": 1e19, "chapter_via": {"Section80CCDEmployer": -1e19}}],
        "deductions": {"section_80c": [{"amount": 1e19, "reference": "X"}, {"amount": 1e19, "reference": "Y"}],
                       "health": {"parents_premium": 1e19, "parents_checkup": 1}, "other": {"Section80C": -1e19, "Section80CCC": 5}},
        "prefill": {"tds": [{"tds": -5}], "challans": [{"amount": -1}], "salary": [{"basic_salary": -1}]}}),
    );
    let problems = huge.problems();
    assert!(
        problems
            .iter()
            .any(|p| p == "salary.0.gross_salary is out of range"),
        "{problems:?}"
    );
    for what in [
        "tds must be 0 or more",
        "challan amount must be 0 or more",
        "basic_salary must be 0 or more",
    ] {
        assert!(problems.iter().any(|p| p == what), "{what}: {problems:?}");
    }
    assert!(
        problems
            .iter()
            .all(|p| !p.contains("1e19") && !p.contains("10000000000000000000"))
    );
    // The library still answers, without panicking, if a caller skips the check.
    let r = rules("2025-26");
    for regime in [Regime::New, Regime::Old] {
        let _ = (
            salary_parts(&huge, regime, r),
            allowed_for(&huge, regime, r),
        );
    }
    let _ = (
        deductions::schedules(&huge),
        deductions::employer_nps(&huge),
        deductions::basic_pay_problems(&huge),
    );
}

#[test]
fn year_labels_must_be_valid_and_follow_each_other() {
    let bad = |fy: &str, ay: &str| {
        let mut i = inp("ABCPE1234F", "new", json!({}));
        (i.fy_label, i.ay_label) = (fy.into(), ay.into());
        i.problems()
    };
    assert!(bad("2025-26", "2026-27").is_empty());
    assert_eq!(
        bad("2025-26", "2027-28"),
        ["ay_label must be the year after fy_label"]
    );
    assert_eq!(
        bad("abcd-ef", "2026-27"),
        ["fy_label is not a year like 2025-26"]
    );
    assert!(
        ReturnInput::parse_validated(
            r#"{"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27"}"#
        )
        .is_ok()
    );
    let err = ReturnInput::parse_validated(
        r#"{"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": 7}"#,
    )
    .unwrap_err();
    assert!(err[0].starts_with("the return is not a valid document"));
}

#[test]
fn state_codes_and_years_read_as_python_reads_them() {
    let state = |code: &str| {
        let mut i = inp("ABCPE1234F", "new", json!({}));
        i.address.state_code = code.into();
        !missing_facts(&i).iter().any(|m| m.contains("state"))
    };
    assert!(state("29") && state(" 7 ") && state("٢٩"));
    assert!(!state("38") && !state("0") && !state("²") && !state("+7") && !state("1_0"));
    let mut i = filing("late", "", "");
    i.ay_label = "２０２６-27".into();
    let n = filing::notes(&i, None, date(2027, 1, 5), None).join(" ");
    assert!(n.contains("31 December 2026"), "{n}");
}

#[test]
fn ten_rupee_rounding_of_huge_figures_is_exact() {
    assert_eq!(
        round_to_ten(-3.573_411_129_995_129_6e16),
        -3.573_411_129_995_13e16
    );
    assert_eq!(round_to_ten(1e300), 1e300);
}
