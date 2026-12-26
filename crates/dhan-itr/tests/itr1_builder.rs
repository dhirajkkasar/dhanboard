//! Ported from `tests/unit/test_itr1_builder.py`: the ITR-1 builder, schema-driven
//! skeleton and overlays, validated for real. Drafts come from `assemble_draft`, so the tax
//! figures are the engine's own. All details are made up.
#![allow(clippy::unwrap_used, clippy::float_cmp)] // exact figures, as the Python tests compare them

mod itr_support;

use dhan_engine::Bucket;
use dhan_itr::draft::{ReturnDraft, TaxSummary};
use dhan_itr::error::ItrError;
use dhan_itr::forms::get_builder;
use dhan_itr::input::ReturnInput;
use itr_support::{
    EMAIL, GENERATED_ON, MOBILE, PAN, TAN, assemble, assert_py_eq, assert_schema_valid, merged,
    no_gains, num, return_input, summary,
};
use serde_json::{Value, json};

fn input(extra: Value) -> ReturnInput {
    let base = json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
        "pan": PAN, "name": "Test Person", "dob": "1985-04-12",
        "salary": [{
            "employer_name": "Acme Ltd", "employer_tan": TAN, "gross_salary": 2_000_000.0,
            "exemptions_10": 50_000.0, "standard_deduction": 75_000.0,
            "professional_tax": 2_500.0, "tds": 150_000.0,
        }],
        "other_income": {"savings_interest": 10_000.0},
        "address": {"line1": "1 Test Road", "line2": "Test Area", "city": "Test City",
                    "state_code": "29", "mobile": MOBILE, "email": EMAIL},
    });
    return_input(merged(base, &[extra]))
}

fn draft_and_input(extra: Value) -> (ReturnDraft, ReturnInput) {
    let inp = input(extra);
    (assemble(&inp, &no_gains()), inp)
}

fn try_build(draft: &ReturnDraft, inp: &ReturnInput) -> Result<Value, ItrError> {
    get_builder("ITR-1", "2026-27")
        .unwrap()
        .build(draft, inp, GENERATED_ON)
}

fn build(draft: &ReturnDraft, inp: &ReturnInput) -> Value {
    try_build(draft, inp).unwrap()
}

fn build_default() -> Value {
    let (draft, inp) = draft_and_input(json!({}));
    build(&draft, &inp)
}

fn body(doc: &Value) -> &Value {
    &doc["ITR"]["ITR1"]
}

#[track_caller]
fn assert_refused(got: Result<Value, ItrError>, needle: &str) {
    let err = got.unwrap_err().to_string();
    assert!(err.contains(needle), "{err:?} does not mention {needle:?}");
}

// ── registry + schema gate ────────────────────────────────────────────────────

// Ports test_registry_resolves_itr1_for_ay2026.
#[test]
fn registry_resolves_itr1_for_ay2026() {
    assert_eq!(get_builder("ITR-1", "2026-27").unwrap().form(), "ITR-1");
}

// test_a_missing_itr1_schema_is_refused is not ported: it points Python's schema loader at
// an empty folder, and the Rust builders read schemas bundled into the binary.

// ── the document ──────────────────────────────────────────────────────────────

// Ports test_a_simple_salary_return_builds_a_valid_itr1.
#[test]
fn a_simple_salary_return_builds_a_valid_itr1() {
    let doc = build_default();
    let keys: Vec<&String> = doc.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["ITR"]);
    assert!(doc["ITR"].get("ITR1").is_some());
    assert_schema_valid(&doc, "ITR-1");
}

// Ports test_identity_and_filing_status.
#[test]
fn identity_and_filing_status() {
    let doc = build_default();
    let body = body(&doc);
    let personal = &body["PersonalInfo"];
    assert_py_eq(
        &personal["AssesseeName"],
        &json!({"SurNameOrOrgName": "Test Person"}),
    );
    assert_eq!(personal["PAN"], PAN);
    assert_eq!(personal["DOB"], "1985-04-12");
    assert_eq!(personal["Address"]["StateCode"], "29");
    assert_eq!(num(&personal["Address"]["MobileNo"]), 9_999_999_999.0);
    assert_eq!(personal["SecondaryAdd"], "Y");

    let filing = &body["FilingStatus"];
    assert_eq!(num(&filing["ReturnFileSec"]), 11.0);
    assert_eq!(filing["OptOutNewTaxRegime"], "N"); // the default is the new regime
    assert_eq!(filing["ItrFilingDueDate"], "2026-07-31");
    assert_eq!(body["Form_ITR1"]["FormName"], "ITR-1");
    assert_eq!(body["Form_ITR1"]["AssessmentYear"], "2026");
}

// Ports test_salary_and_other_income_lines.
#[test]
fn salary_and_other_income_lines() {
    let doc = build_default();
    let ti = &body(&doc)["ITR1_IncomeDeductions"];
    assert_eq!(num(&ti["Salary"]), 2_000_000.0);
    assert_eq!(num(&ti["GrossSalary"]), 2_000_000.0);
    assert_py_eq(
        &ti["AllwncExemptUs10"],
        &json!({"TotalAllwncExemptUs10": 50_000}),
    );
    assert_eq!(num(&ti["NetSalary"]), 1_950_000.0);
    assert_eq!(num(&ti["DeductionUs16ia"]), 75_000.0);
    assert_eq!(num(&ti["ProfessionalTaxUs16iii"]), 0.0); // not deductible under s.115BAC
    assert_eq!(num(&ti["DeductionUs16"]), 75_000.0);
    assert_eq!(num(&ti["IncomeFromSal"]), 1_875_000.0);
    assert_eq!(num(&ti["IncomeOthSrc"]), 10_000.0);
    assert_eq!(num(&ti["GrossTotIncome"]), 1_885_000.0);
    // No 112A gain, and no Chapter VI-A claim in the new regime.
    assert_eq!(num(&ti["GrossTotIncomeIncLTCG112A"]), 1_885_000.0);
    assert_eq!(num(&ti["TotalIncome"]), 1_885_000.0);
    assert_eq!(num(&ti["DeductUndChapVIA"]["TotalChapVIADeductions"]), 0.0);
}

// Ports test_tax_computation_and_refund_lines.
#[test]
fn tax_computation_and_refund_lines() {
    let doc = build_default();
    let body = body(&doc);
    // Hand-checked new-regime tax on 18,85,000: 20,000 (4-8L @5%) + 40,000
    // (8-12L @10%) + 60,000 (12-16L @15%) + 57,000 (16-18.85L @20%) = 177,000.
    let tc = &body["ITR1_TaxComputation"];
    assert_eq!(num(&tc["Rebate87A"]), 0.0);
    assert_eq!(num(&tc["TotalTaxPayable"]), 177_000.0);
    assert_eq!(num(&tc["TaxPayableOnRebate"]), 177_000.0);
    assert_eq!(num(&tc["EducationCess"]), 7_080.0);
    assert_eq!(num(&tc["GrossTaxLiability"]), 184_080.0);
    assert_eq!(num(&tc["NetTaxLiability"]), 184_080.0);
    assert_eq!(num(&tc["TotalIntrstPay"]), 0.0);
    assert_eq!(num(&tc["TotTaxPlusIntrstPay"]), 184_080.0);

    let paid = &body["TaxPaid"]["TaxesPaid"];
    assert_eq!(num(&paid["TDS"]), 150_000.0);
    assert_eq!(num(&paid["TotalTaxesPaid"]), 150_000.0);
    // TDS falls short of the liability, so there is a balance payable and no refund.
    assert_eq!(num(&body["TaxPaid"]["BalTaxPayable"]), 34_080.0);
    assert_eq!(num(&body["Refund"]["RefundDue"]), 0.0);
}

// Ports test_a_refund_when_tds_exceeds_the_liability.
#[test]
fn a_refund_when_tds_exceeds_the_liability() {
    let job = |tds: f64| {
        json!({"salary": [{"employer_tan": TAN, "gross_salary": 2_000_000.0,
                           "standard_deduction": 75_000.0, "tds": tds}]})
    };
    let (draft, inp) = draft_and_input(job(250_000.0));
    let doc = build(&draft, &inp);
    let body = body(&doc);
    let liability = num(&body["ITR1_TaxComputation"]["TotTaxPlusIntrstPay"]);
    assert_eq!(
        num(&body["TaxPaid"]["TaxesPaid"]["TotalTaxesPaid"]),
        250_000.0
    );
    assert_eq!(num(&body["TaxPaid"]["BalTaxPayable"]), 0.0);
    assert_eq!(num(&body["Refund"]["RefundDue"]), 250_000.0 - liability);

    // ...and the reverse when TDS falls short.
    let (draft2, inp2) = draft_and_input(job(1_000.0));
    let doc2 = build(&draft2, &inp2);
    let body2 = &doc2["ITR"]["ITR1"];
    assert_eq!(num(&body2["Refund"]["RefundDue"]), 0.0);
    assert_eq!(
        num(&body2["TaxPaid"]["BalTaxPayable"]),
        num(&body2["ITR1_TaxComputation"]["TotTaxPlusIntrstPay"]) - 1_000.0
    );
}

// Ports test_verification_includes_the_required_place.
#[test]
fn verification_includes_the_required_place() {
    let doc = build_default();
    let ver = &body(&doc)["Verification"];
    assert_eq!(ver["Declaration"]["AssesseeVerPAN"], PAN);
    assert_eq!(ver["Declaration"]["AssesseeVerName"], "Test Person");
    assert_eq!(ver["Capacity"], "S");
    assert_eq!(ver["Place"], "Test City");
}

// ── 112A ──────────────────────────────────────────────────────────────────────

// Ports test_no_112a_gain_omits_the_ltcg_schedule.
#[test]
fn no_112a_gain_omits_the_ltcg_schedule() {
    assert!(body(&build_default()).get("LTCG112A").is_none());
}

// Ports test_a_112a_gain_within_the_exemption_is_reported.
#[test]
fn a_112a_gain_within_the_exemption_is_reported() {
    let summary: TaxSummary = summary(json!({
        "stcg": {"assets": []},
        "ltcg": {"assets": [{
            "gain": 100_000.0, "ltcg_exempt_eligible": true,
            "asset_name": "Test Equity Fund", "isin": "INE002A01018",
            "ltcg_lots": [{
                "buy_date": "2023-01-01", "sell_date": "2025-06-01",
                "units": 100.0, "buy_price_per_unit": 500.0,
                "sell_price_per_unit": 600.0, "jan31_2018_price": null,
            }],
        }]},
        "interest": {"assets": []},
        "carryforward_balances": {"stcl": [], "ltcl": []},
    }));
    let inp = input(json!({}));
    let draft = assemble(&inp, &summary);
    assert_eq!(draft.form, "ITR1");
    let doc = build(&draft, &inp);
    let body = body(&doc);
    assert_py_eq(
        &body["LTCG112A"],
        &json!({"TotSaleCnsdrn": 60_000, "TotCstAcqisn": 50_000, "LongCap112A": 10_000}),
    );
    assert_eq!(
        num(&body["ITR1_IncomeDeductions"]["GrossTotIncomeIncLTCG112A"]),
        1_895_000.0
    );
}

// ── Chapter VI-A (old regime) ─────────────────────────────────────────────────

// Ports test_old_regime_chapter_via_reaches_the_form_and_the_tax.
#[test]
fn old_regime_chapter_via_reaches_the_form_and_the_tax() {
    let (draft, inp) = draft_and_input(json!({
        "regime": "old",
        "salary": [{
            "employer_tan": TAN, "gross_salary": 2_000_000.0, "exemptions_10": 50_000.0,
            "standard_deduction": 75_000.0, "professional_tax": 2_500.0, "tds": 150_000.0,
            "chapter_via": {"Section80C": 150_000.0},
        }],
    }));
    let doc = build(&draft, &inp);
    let body = body(&doc);
    let ti = &body["ITR1_IncomeDeductions"];
    assert_eq!(num(&ti["UsrDeductUndChapVIA"]["Section80C"]), 150_000.0);
    assert_eq!(num(&ti["DeductUndChapVIA"]["Section80C"]), 150_000.0);
    // With 80TTA on savings interest.
    assert_eq!(
        num(&ti["DeductUndChapVIA"]["TotalChapVIADeductions"]),
        160_000.0
    );
    // The deduction is what the tax engine actually applied, so TotalIncome agrees.
    assert_eq!(
        num(&ti["TotalIncome"]),
        1_907_500.0 - draft.tax.chapter_via_inr
    );
    assert_eq!(body["FilingStatus"]["OptOutNewTaxRegime"], "Y");
    assert_schema_valid(&doc, "ITR-1");
}

// Ports test_the_new_regime_shows_no_chapter_via_deduction.
#[test]
fn the_new_regime_shows_no_chapter_via_deduction() {
    let (draft, inp) = draft_and_input(json!({
        "salary": [{
            "employer_tan": TAN, "gross_salary": 2_000_000.0, "standard_deduction": 75_000.0,
            "chapter_via": {"Section80C": 150_000.0},
        }],
    }));
    let doc = build(&draft, &inp);
    let ti = &body(&doc)["ITR1_IncomeDeductions"];
    assert_eq!(num(&ti["UsrDeductUndChapVIA"]["Section80C"]), 0.0);
    // s.115BAC forgoes the deduction, so the claim changes nothing: 1,925,000 of
    // salary + 10,000 of interest is the whole total income.
    assert_eq!(num(&ti["TotalIncome"]), 1_935_000.0);
    assert_eq!(num(&ti["DeductUndChapVIA"]["TotalChapVIADeductions"]), 0.0);
}

// Ports test_an_unknown_chapter_via_section_is_refused.
#[test]
fn an_unknown_chapter_via_section_is_refused() {
    let (draft, inp) = draft_and_input(json!({
        "regime": "old",
        "salary": [{
            "employer_tan": TAN, "gross_salary": 2_000_000.0, "standard_deduction": 75_000.0,
            "chapter_via": {"Section80XYZ": 1_000.0},
        }],
    }));
    assert_refused(try_build(&draft, &inp), "Section80XYZ");
}

// ── eligibility guard ─────────────────────────────────────────────────────────

// Ports test_short_term_gains_are_refused.
#[test]
fn short_term_gains_are_refused() {
    let inp = input(json!({}));
    let summary = summary(json!({
        "stcg": {"assets": [{"gain": 10_000.0, "is_slab": false}]},
        "ltcg": {"assets": []}, "interest": {"assets": []},
        "carryforward_balances": {"stcl": [], "ltcl": []},
    }));
    let draft = assemble(&inp, &summary);
    assert_refused(try_build(&draft, &inp), "ITR-2");
}

// Ports test_foreign_income_is_refused.
#[test]
fn foreign_income_is_refused() {
    let (draft, inp) =
        draft_and_input(json!({"foreign": {"dividends": 5_000.0, "tax_paid_abroad": 500.0}}));
    assert_refused(try_build(&draft, &inp), "foreign");
}

// Ports test_a_112a_gain_above_the_limit_is_refused.
#[test]
fn a_112a_gain_above_the_limit_is_refused() {
    let (mut draft, inp) = draft_and_input(json!({}));
    // Force the fact the selector would never produce, to prove the guard fires.
    draft.gross.gains[Bucket::Ltcg112a] = 200_000.0;
    assert_refused(try_build(&draft, &inp), "1.25L");
}

// Ports test_taxable_epf_interest_has_its_own_line.
#[test]
fn taxable_epf_interest_has_its_own_line() {
    let inp = input(json!({}));
    let summary = summary(json!({
        "stcg": {"assets": []}, "ltcg": {"assets": []},
        "interest": {"assets": [{"asset_type": "FD", "interest": 5_000.0},
                                {"asset_type": "EPF", "interest": 12_345.4}]},
        "carryforward_balances": {"stcl": [], "ltcl": []},
    }));
    let doc = build(&assemble(&inp, &summary), &inp);
    let rows = body(&doc)["ITR1_IncomeDeductions"]["OthersInc"]["OthersIncDtlsOthSrc"]
        .as_array()
        .unwrap();
    let by_nature: serde_json::Map<String, Value> = rows
        .iter()
        .map(|r| {
            (
                r["OthSrcNatureDesc"].as_str().unwrap().to_owned(),
                r["OthSrcOthAmount"].clone(),
            )
        })
        .collect();
    assert_py_eq(
        &Value::Object(by_nature),
        &json!({"SAV": 10_000, "IFD": 5_000, "10(12)(iP)": 12_345}),
    );
    assert_schema_valid(&doc, "ITR-1");
}
