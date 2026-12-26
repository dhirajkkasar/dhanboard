//! Ported from `tests/unit/test_itr_acceptance.py`: a made-up ITR-2 rebuilt from its own
//! facts, and tampered with. All details are made up.
#![allow(clippy::unwrap_used)]

mod filed_return_support;
mod itr_support;

use dhan_itr::forms::get_builder;
use filed_return_support::{differences, rebuild};
use itr_support::{
    GENERATED_ON, PAN, TAN, assemble, identity, merged, num, return_input, summary, validate,
};
use serde_json::{Value, json};

/// The module-wide fixture `doc`.
fn doc() -> Value {
    let inp = return_input(merged(
        identity(),
        &[json!({
            "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": PAN,
            "salary": [{"employer_name": "Acme", "employer_tan": TAN, "gross_salary": 11_000_000,
                        "perquisites": 2_000_000, "tds": 3_000_000,
                        "chapter_via": {"Section80CCDEmployer": 90_000}}],
            "other_income": {"savings_interest": 9_000, "term_deposit_interest_override": 41_000,
                             "dividends": 3_000,
                             "dividend_quarters": {"Upto15Of6": 1_000, "Up16Of9To15Of12": 2_000}},
            "challans": [{"bsr_code": "0510002", "date": "2026-07-01", "serial": "00012", "amount": 250_000}],
        })],
    ));
    let lot = json!({"buy_date": "2022-01-01", "sell_date": "2025-06-01", "units": 100.0,
                     "buy_price_per_unit": 2_000.0, "sell_price_per_unit": 6_000.0,
                     "jan31_2018_price": null});
    let base = json!({"asset_name": "X", "asset_type": "MF", "is_slab": false,
                      "ltcg_exempt_eligible": false, "ltcg_lots": []});
    let draft = assemble(
        &inp,
        &summary(json!({
            "stcg": {"assets": [merged(base.clone(), &[json!({"gain": -60_000.0, "sale_value": 100_000.0})])]},
            "ltcg": {"assets": [merged(base, &[json!({"gain": 400_000.0, "sale_value": 600_000.0,
                                                      "ltcg_exempt_eligible": true, "ltcg_lots": [lot]})])]},
            "interest": {"assets": []},
            "carryforward_opening": {"stcl": [], "ltcl": [
                {"fy_label": "2022-23", "remaining_inr": 50_000.0, "date_of_filing": "2023-07-01"}]},
        })),
    );
    get_builder("ITR-2", "2026-27")
        .unwrap()
        .build(&draft, &inp, GENERATED_ON)
        .unwrap()
}

// Ports test_a_return_is_reproduced_from_its_own_facts.
#[test]
fn a_return_is_reproduced_from_its_own_facts() {
    let doc = doc();
    let report = validate(&doc, "ITR-2");
    assert!(report.ok(), "{}", report.render());
    let body = &doc["ITR"]["ITR2"];
    // Hand-worked: salary 10,925,000 + other 53,000 + gain 400,000 - 60,000 - 50,000, less
    // 90,000 NPS.
    assert_eq!(num(&body["PartB-TI"]["TotalIncome"]), 11_178_000.0);
    let own = &body["ScheduleOS"]["IncOthThanOwnRaceHorse"];
    assert_eq!(
        (
            num(&own["DividendOthThan22e"]),
            num(&own["GrossIncChrgblTaxAtAppRate"])
        ),
        (3_000.0, 53_000.0)
    );
    assert_eq!(differences(body, &rebuild(body)), Vec::<String>::new());
}

// Ports test_a_figure_that_does_not_tie_is_caught (each of its nine parameters).
#[test]
fn a_figure_that_does_not_tie_is_caught() {
    let doc = doc();
    let cases: [(&str, i64); 9] = [
        ("ScheduleS.TotalGrossSalary", 1_000),
        ("ScheduleS.TotIncUnderHeadSalaries", 1_000),
        ("PartB-TI.Salaries", 1_000),
        ("ScheduleCYLA.Salary.IncCYLA.IncOfCurYrUnderThatHead", 1_000),
        ("PartB-TI.TotalIncome", 1_000),
        ("ScheduleBFLA.IncomeOfCurrYrAftCYLABFLA", 1_000),
        ("PartB-TI.IncFromOS.TotIncFromOS", 1_000),
        ("ScheduleOS.DividendIncUs115BBDA.DateRange.Upto15Of6", 1_000),
        ("PartB_TTI.TaxPaid.TaxesPaid.TotalTaxesPaid", 1_000),
    ];
    for (path, by) in cases {
        let mut bad = doc.clone();
        let mut node = &mut bad["ITR"]["ITR2"];
        for step in path.split('.') {
            node = node
                .get_mut(step)
                .unwrap_or_else(|| panic!("{path}: no {step}"));
        }
        *node = json!(node.as_i64().unwrap() + by);
        assert!(
            !validate(&bad, "ITR-2").ok(),
            "{path} + {by} was not caught"
        );
    }
}
