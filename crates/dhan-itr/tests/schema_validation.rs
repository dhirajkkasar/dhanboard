//! Ported from `tests/unit/test_schema_validation.py`: the check of a built file, its
//! structure (the schema) and its tie-outs (the semantic audit). All details are made up.
#![allow(clippy::unwrap_used)]

mod itr_support;

use dhan_engine::Bucket;
use dhan_itr::forms::get_builder;
use dhan_itr::s112a::{Schedule112ALot, build_schedule_112a};
use dhan_itr::{IncomeBuckets, TaxOptions};
use itr_support::{GENERATED_ON, PAN, blank_draft, new_tax, return_input, set_gross, validate};
use jiff::civil::date;
use serde_json::{Value, json};

fn valid_doc() -> Value {
    let lots = [Schedule112ALot {
        isin: "INE002A01018".into(),
        name: "Test Equity Shares".into(),
        units: 100.0,
        buy_date: date(2023, 1, 10),
        cost_per_unit: 1500.0,
        sale_price_per_unit: 2000.0,
        fmv_31jan2018_per_unit: 0.0,
        transfer_expenses: 0.0,
    }];
    let schedule = build_schedule_112a(&lots);
    #[allow(clippy::cast_precision_loss)] // whole rupees
    let balance = schedule.balance as f64;
    let buckets = IncomeBuckets {
        salary: 925_000.0,
        other_interest: 10_000.0,
        dividends: 5_000.0,
        stcg_111a: 50_000.0,
        ltcg_112a: balance,
        ..IncomeBuckets::default()
    };
    let mut draft = blank_draft();
    draft.salary_taxable = 925_000.0;
    draft.buckets = buckets;
    set_gross(
        &mut draft,
        [
            (Bucket::Stcg111a, 50_000.0),
            (Bucket::StcgSlab, 0.0),
            (Bucket::Ltcg112a, balance),
            (Bucket::LtcgOther, 0.0),
        ],
    );
    draft.tax = new_tax(&buckets, TaxOptions::default());
    draft.schedule_112a = schedule;
    let inp = return_input(json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
        "pan": PAN, "name": "Test Person", "dob": "1990-01-01",
        "salary": [{
            "employer_name": "Acme", "gross_salary": 1_000_000.0,
            "standard_deduction": 0.0, "total_taxable_income": 1_000_000.0,
        }],
        "other_income": {"savings_interest": 10_000.0, "dividends": 5_000.0},
    }));
    get_builder("ITR-2", "2026-27")
        .unwrap()
        .build(&draft, &inp, GENERATED_ON)
        .unwrap()
}

fn body(doc: &mut Value) -> &mut Value {
    &mut doc["ITR"]["ITR2"]
}

// Ports test_valid_builder_document_passes.
#[test]
fn valid_builder_document_passes() {
    let report = validate(&valid_doc(), "ITR-2");
    assert!(report.ok(), "{}", report.render());
}

// Ports test_report_exposes_ok_and_renders_issues.
#[test]
fn report_exposes_ok_and_renders_issues() {
    let report = validate(&valid_doc(), "ITR-2");
    assert!(report.ok());
    assert_eq!(report.render(), "");
}

// Ports test_camel_case_hp_block_fails_schema.
#[test]
fn camel_case_hp_block_fails_schema() {
    let mut doc = valid_doc();
    body(&mut doc)["ScheduleHP"] = json!({"rentalIncome": 1});
    let report = validate(&doc, "ITR-2");
    assert!(!report.ok());
    assert!(report.issues.iter().any(|i| i.rule == "schema"));
}

// Ports test_totals_only_schedule_fails_semantic_audit.
#[test]
fn totals_only_schedule_fails_semantic_audit() {
    let mut doc = valid_doc();
    // Keep the non-zero salary total.
    body(&mut doc)["ScheduleS"]
        .as_object_mut()
        .unwrap()
        .shift_remove("Salaries")
        .unwrap();
    let report = validate(&doc, "ITR-2");
    assert!(!report.ok());
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule == "semantic" && i.path == "ScheduleS.TotIncUnderHeadSalaries")
    );
}

// Ports test_cg_b3a_tie_break_fails.
#[test]
fn cg_b3a_tie_break_fails() {
    let mut doc = valid_doc();
    let b3a =
        &mut body(&mut doc)["ScheduleCGFor23"]["LongTermCapGain23"]["SaleOfEquityShareUs112A"];
    b3a["BalanceCG"] = json!(b3a["BalanceCG"].as_i64().unwrap() + 1);
    let report = validate(&doc, "ITR-2");
    assert!(!report.ok());
    assert!(report.issues.iter().any(|i| i.message.contains("rule 134")));
}

// Ports test_cfl_bfla_tie_break_fails.
#[test]
fn cfl_bfla_tie_break_fails() {
    let mut doc = valid_doc();
    let detail = &mut body(&mut doc)["ScheduleCFL"]["AdjTotBFLossInBFLA"]["LossSummaryDetail"];
    detail["TotalSTCGPTILossCF"] = json!(5_000); // Schedule BFLA still zero
    let report = validate(&doc, "ITR-2");
    assert!(!report.ok());
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.message.contains("rules 234/235"))
    );
}

// Ports test_schedule_fa_required_when_assets_outside_india.
#[test]
fn schedule_fa_required_when_assets_outside_india() {
    let mut doc = valid_doc();
    body(&mut doc)["PartB_TTI"]["AssetOutIndiaFlag"] = json!("YES");
    let report = validate(&doc, "ITR-2");
    assert!(!report.ok());
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.message.contains("ScheduleFA"))
    );
}
