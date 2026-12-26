//! Ported from `tests/unit/test_itr_utility_checks.py`: what the department's utility
//! insists on, though the schema does not.
//!
//! Found by importing a generated return: it was valid by the schema, yet the utility
//! dropped the employer's NPS and refused to confirm Part A. All details are made up.
#![allow(clippy::unwrap_used)]

mod itr_support;

use dhan_itr::deductions::allowed_for;
use dhan_itr::form_selector::{FormSelectionInput, select_form};
use dhan_itr::forms::get_builder;
use dhan_itr::identity::missing_facts;
use dhan_itr::input::{Dict, ReturnInput};
use dhan_rules::Regime;
use itr_support::{
    GENERATED_ON, HUF_PAN, PAN, TAN, TAN2, assemble, assert_py_eq, assert_schema_valid, identity,
    merged, no_gains, return_input, rules,
};
use serde_json::{Map, Value, json};

/// `_inp(pan=..., **kw)`.
fn inp_as(pan: &str, extra: Value) -> ReturnInput {
    let base = json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": pan,
                      "name": "Test Person"});
    return_input(merged(base, &[identity(), extra]))
}

fn inp(extra: Value) -> ReturnInput {
    inp_as(PAN, extra)
}

/// `_job(**kw)`: one employer's Form 16, which claims the employer's NPS.
fn job(extra: Value) -> Value {
    merged(
        json!({"employer_name": "Acme", "employer_tan": TAN, "gross_salary": 6_000_000.0,
               "perquisites": 1_000_000.0, "chapter_via": {"Section80CCDEmployer": 100_000.0}}),
        &[extra],
    )
}

/// The ITR-2 body, checked against the schema.
fn itr2(inp: &ReturnInput) -> Value {
    let doc = get_builder("ITR-2", "2026-27")
        .unwrap()
        .build(&assemble(inp, &no_gains()), inp, GENERATED_ON)
        .unwrap();
    assert_schema_valid(&doc, "ITR-2");
    doc["ITR"]["ITR2"].clone()
}

/// The natures of the first employer's pay.
fn pay(body: &Value) -> Value {
    let rows = body["ScheduleS"]["Salaries"][0]["Salarys"]["NatureOfSalary"]["OthersIncDtls"]
        .as_array()
        .unwrap();
    let out: Map<String, Value> = rows
        .iter()
        .map(|r| {
            (
                r["NatureDesc"].as_str().unwrap().to_owned(),
                r["OthAmount"].clone(),
            )
        })
        .collect();
    Value::Object(out)
}

fn limits(pairs: &[(&str, i64)]) -> Dict<i64> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
}

// ── employer's NPS: 14% of basic pay and dearness allowance (validation rule 598) ──

// Ports test_salary_is_split_into_basic_pay_employer_nps_and_the_rest.
#[test]
fn salary_is_split_into_basic_pay_employer_nps_and_the_rest() {
    let body = itr2(&inp(
        json!({"salary": [job(json!({"basic_salary": 2_000_000.0}))]}),
    ));
    assert_py_eq(
        &pay(&body),
        &json!({"1": 2_000_000, "8": 100_000, "OTH": 2_900_000}),
    );
}

// Ports test_a_claim_typed_on_the_return_is_part_of_the_salary_too.
#[test]
fn a_claim_typed_on_the_return_is_part_of_the_salary_too() {
    let i = inp(json!({
        "salary": [job(json!({"basic_salary": 2_000_000.0, "chapter_via": {}}))],
        "deductions": {"other": {"Section80CCDEmployer": 80_000}},
    }));
    assert_py_eq(
        &pay(&itr2(&i)),
        &json!({"1": 2_000_000, "8": 80_000, "OTH": 2_920_000}),
    );
}

// Ports test_the_parts_never_exceed_the_salary.
#[test]
fn the_parts_never_exceed_the_salary() {
    let body = itr2(&inp(
        json!({"salary": [job(json!({"basic_salary": 5_000_000.0}))]}),
    ));
    assert_py_eq(&pay(&body), &json!({"1": 5_000_000}));
}

// Ports test_without_basic_pay_the_salary_stays_one_line.
#[test]
fn without_basic_pay_the_salary_stays_one_line() {
    let body = itr2(&inp(json!({"salary": [job(json!({"chapter_via": {}}))]})));
    assert_py_eq(&pay(&body), &json!({"OTH": 5_000_000}));
}

// Ports test_the_limit_is_a_share_of_basic_pay.
#[test]
fn the_limit_is_a_share_of_basic_pay() {
    let i = inp(json!({"salary": [job(json!({"basic_salary": 500_000.0}))]}));
    let r = rules("2025-26");
    assert_eq!(
        allowed_for(&i, Regime::New, r),
        limits(&[("Section80CCDEmployer", 70_000)])
    );
    assert_eq!(
        allowed_for(&i, Regime::Old, r)["Section80CCDEmployer"],
        50_000
    );
}

// Ports test_an_employer_without_nps_does_not_raise_the_limit_while_its_basic_pay_is_unknown.
#[test]
fn an_employer_without_nps_does_not_raise_the_limit_while_its_basic_pay_is_unknown() {
    let i = inp(json!({"salary": [
        job(json!({"basic_salary": 500_000.0})),
        job(json!({"employer_tan": TAN2, "chapter_via": {}})),
    ]}));
    assert_eq!(
        allowed_for(&i, Regime::New, rules("2025-26")),
        limits(&[("Section80CCDEmployer", 70_000)])
    );
}

fn mentions_basic_pay(texts: &[String]) -> bool {
    texts.iter().any(|b| b.contains("basic pay"))
}

// Ports test_the_return_waits_for_basic_pay_when_nps_is_claimed.
#[test]
fn the_return_waits_for_basic_pay_when_nps_is_claimed() {
    let draft = assemble(&inp(json!({"salary": [job(json!({}))]})), &no_gains());
    assert!(
        draft
            .blockers
            .iter()
            .any(|b| b.contains("basic pay") && b.contains("Acme")),
        "{:?}",
        draft.blockers
    );
    let with_basic = inp(json!({"salary": [job(json!({"basic_salary": 2_000_000.0}))]}));
    assert!(!mentions_basic_pay(
        &assemble(&with_basic, &no_gains()).blockers
    ));
    let no_claim = inp(json!({"salary": [job(json!({"chapter_via": {}}))]}));
    assert!(!mentions_basic_pay(
        &assemble(&no_claim, &no_gains()).blockers
    ));
}

// Ports test_basic_pay_above_the_salary_is_refused.
#[test]
fn basic_pay_above_the_salary_is_refused() {
    let draft = assemble(
        &inp(json!({"salary": [job(json!({"basic_salary": 5_500_000.0}))]})),
        &no_gains(),
    );
    assert!(
        draft
            .blockers
            .iter()
            .any(|b| b.contains("basic pay") && b.contains("more than")),
        "{:?}",
        draft.blockers
    );
}

// Ports test_itr1_has_no_cell_for_basic_pay_so_it_is_only_a_warning.
#[test]
fn itr1_has_no_cell_for_basic_pay_so_it_is_only_a_warning() {
    let draft = assemble(
        &inp(json!({"salary": [job(json!({"gross_salary": 2_000_000.0, "perquisites": 0.0}))]})),
        &no_gains(),
    );
    assert_eq!(draft.form, "ITR1");
    assert_eq!(draft.blockers, Vec::<String>::new());
    assert!(mentions_basic_pay(&draft.warnings), "{:?}", draft.warnings);
}

// ── Part A ────────────────────────────────────────────────────────────────────

// Ports test_part_a_answers_every_question.
#[test]
fn part_a_answers_every_question() {
    let body = itr2(&inp(json!({"salary": [job(json!({"chapter_via": {}}))]})));
    let status = &body["PartA_GEN1"]["FilingStatus"];
    assert_eq!(status["ConditionsResStatus"], "1");
    let answers: Vec<&Value> = [
        "CompDirectorPrvYrFlg",
        "HeldUnlistedEqShrPrYrFlg",
        "AsseseeRepFlg",
        "PortugeseCC5A",
        "BenefitUs115HFlg",
    ]
    .iter()
    .map(|k| &status[*k])
    .collect();
    assert_eq!(answers, [&json!("N"); 5]);
    let person = &body["PartA_GEN1"]["PersonalInfo"];
    assert_eq!(person["SecondaryAdd"], "Y"); // the same as the first one
    assert_eq!(
        person["AlternateAddress"]["PinCode"],
        person["Address"]["PinCode"]
    );
}

// Ports test_what_the_taxpayer_answers_is_used.
#[test]
fn what_the_taxpayer_answers_is_used() {
    let i = inp(json!({
        "salary": [job(json!({"chapter_via": {}}))],
        "residence_condition": "2", "company_director": true, "unlisted_shares": true,
    }));
    let body = itr2(&i);
    let status = &body["PartA_GEN1"]["FilingStatus"];
    assert_eq!(
        (
            &status["ConditionsResStatus"],
            &status["CompDirectorPrvYrFlg"],
            &status["HeldUnlistedEqShrPrYrFlg"]
        ),
        (&json!("2"), &json!("Y"), &json!("Y"))
    );
    let warnings = assemble(&i, &no_gains()).warnings;
    assert_eq!(
        warnings
            .iter()
            .filter(|w| w.contains("official utility"))
            .count(),
        2,
        "{warnings:?}"
    );
}

// Ports test_an_huf_has_no_residence_condition.
#[test]
fn an_huf_has_no_residence_condition() {
    let mut i = inp_as(HUF_PAN, json!({}));
    i.verification = [
        ("father_name", "Test Father"),
        ("name", "Test Karta"),
        ("pan", PAN),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert!(
        itr2(&i)["PartA_GEN1"]["FilingStatus"]
            .get("ConditionsResStatus")
            .is_none()
    );
}

// Ports test_a_not_ordinary_resident_must_say_which_condition.
#[test]
fn a_not_ordinary_resident_must_say_which_condition() {
    let about_residence = |extra: Value| {
        missing_facts(&inp(extra))
            .iter()
            .any(|m| m.contains("resident"))
    };
    assert!(about_residence(json!({"residential_status": "NOR"})));
    assert!(!about_residence(
        json!({"residential_status": "NOR", "residence_condition": "3"})
    ));
    assert!(!about_residence(json!({"residential_status": "NRI"})));
}

// Ports test_directors_and_holders_of_unlisted_shares_cannot_use_itr1 (both parameters).
#[test]
fn directors_and_holders_of_unlisted_shares_cannot_use_itr1() {
    for fact in ["company_director", "unlisted_shares"] {
        let mut extra = json!({"salary": [job(json!({"gross_salary": 900_000.0, "perquisites": 0, "chapter_via": {}}))]});
        extra[fact] = json!(true);
        let draft = assemble(&inp(extra), &no_gains());
        assert_eq!(draft.form, "ITR2", "{fact}");
    }
}

// Ports test_the_selector_names_the_director.
#[test]
fn the_selector_names_the_director() {
    let selection = select_form(&FormSelectionInput {
        is_director: true,
        ..FormSelectionInput::default()
    });
    assert!(selection.reasons[0].to_lowercase().contains("director"));
}

// Ports test_schedule_al_without_property_says_what_the_utility_will_ask.
#[test]
fn schedule_al_without_property_says_what_the_utility_will_ask() {
    let mut al = json!({"confirmed_fy": "2025-26", "cash": 1000});
    let salary = json!([job(
        json!({"gross_salary": 12_000_000.0, "chapter_via": {}})
    )]);
    let i = inp(json!({"salary": salary, "assets_liabilities": al}));
    let warns_of_property = |i: &ReturnInput| {
        assemble(i, &no_gains())
            .warnings
            .iter()
            .any(|w| w.contains("immovable"))
    };
    assert!(warns_of_property(&i));
    al["immovable"] = json!([{"description": "Flat", "line1": "1", "area": "A", "city": "Test City",
                              "state_code": "27", "pin": 411_001, "amount": 1}]);
    assert!(!warns_of_property(&inp(
        json!({"salary": salary, "assets_liabilities": al})
    )));
}
