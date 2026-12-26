//! Python behaviours the owner chose to fix in Dhanboard (docs/migration-log.md, "Python
//! behaviour to confirm with the owner"). Each test shows the corrected figure.
#![allow(clippy::unwrap_used)]

use dhan_itr::deductions::employer_nps;
use dhan_itr::input::ReturnInput;
use dhan_itr::taxes_paid::problems;
use serde_json::json;

fn inp(extra: serde_json::Value) -> ReturnInput {
    let mut doc =
        json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "pan": "ZZZPZ9999Z"});
    let serde_json::Value::Object(extra) = extra else {
        panic!("an object")
    };
    doc.as_object_mut().unwrap().extend(extra);
    serde_json::from_value(doc).unwrap()
}

fn form16(nps: f64) -> serde_json::Value {
    json!({"employer_name": "Test Employer", "gross_salary": 1_200_000.0, "chapter_via": {"Section80CCDEmployer": nps}})
}

// Item 4: two employers' NPS shares are capped at what is left of the claim, not at all of it.
#[test]
fn employer_nps_shares_never_add_up_to_more_than_the_claim() {
    let typed = json!({"other": {"Section80CCDEmployer": 30_000.0}});
    let both = inp(json!({"salary": [form16(60_000.0), form16(40_000.0)], "deductions": typed}));
    assert_eq!(employer_nps(&both), vec![30_000, 0]);

    let room = inp(json!({"salary": [form16(20_000.0), form16(5_000.0)],
                          "deductions": {"other": {"Section80CCDEmployer": 30_000.0}}}));
    assert_eq!(employer_nps(&room), vec![25_000, 5_000]);

    let from_forms = inp(json!({"salary": [form16(20_000.0), form16(5_000.0)]}));
    assert_eq!(employer_nps(&from_forms), vec![20_000, 5_000]);
}

// Item 5: a challan date the form would refuse is refused before a file is made.
#[test]
fn challan_dates_must_be_written_as_the_form_writes_them() {
    for (date, ok) in [
        ("2026-03-15", true),
        ("20260315", false),
        ("2026-W11-7", false),
    ] {
        let doc = inp(
            json!({"challans": [{"bsr_code": "0000001", "date": date, "serial": "1", "amount": 1000.0}]}),
        );
        let found = problems(&doc);
        assert_eq!(
            found.contains(&"Challan 1: enter the date as YYYY-MM-DD".to_owned()),
            !ok,
            "{date}: {found:?}"
        );
    }
}
