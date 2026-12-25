//! Schedules FA, FSI, TR1 and AL and the Family-page figures against the Python app's
//! answers, recorded by `tools/parity/python/record_itr_schedules.py`.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::too_many_lines)]

mod common;

use common::{check, f, finish, reference, rules, s};
use dhan_itr::al::{self, Found, PropertyFound};
use dhan_itr::error::ItrError;
use dhan_itr::family::{FamilyCard, amount, family_assets, owed_on};
use dhan_itr::foreign::{
    ForeignAssetRow, ForeignIncomeRow, build_schedule_fa, build_schedule_fsi, build_schedule_tr1,
    calendar_year_window, parse_sbi_rates,
};
use dhan_itr::input::ReturnInput;
use serde_json::{Map, Value, json};

const AY: &str = "2026-27";

/// Python's `{"ok": …}` or `{"error": message}`.
fn outcome<T: serde::Serialize>(r: Result<T, ItrError>) -> Value {
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn found(v: &Value) -> Found {
    let mut out = Found::default();
    for (k, x) in v.as_object().unwrap() {
        if k == "immovable" {
            out.immovable = Some(serde_json::from_value(x.clone()).unwrap());
        } else {
            out.figures.insert(k.clone(), f(x));
        }
    }
    out
}

fn found_json(found: &Found) -> Value {
    let mut out: Map<String, Value> = found
        .figures
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    if let Some(homes) = &found.immovable {
        out.insert("immovable".into(), serde_json::to_value(homes).unwrap());
    }
    out.into()
}

#[test]
fn foreign_assets_and_income() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["foreign"].as_array().unwrap().iter().enumerate() {
        let fa: Vec<ForeignAssetRow> = serde_json::from_value(case["fa"].clone()).unwrap();
        let fsi: Vec<ForeignIncomeRow> = serde_json::from_value(case["fsi"].clone()).unwrap();
        let window = calendar_year_window(&s(&case["fy"])).map_or_else(
            || json!({"error": "?"}),
            |(a, b)| json!({"ok": [a.to_string(), b.to_string()]}),
        );
        if window.get("ok") != case["window"].get("ok") {
            bad.push(format!("window #{i}: {window} vs {}", case["window"]));
        }
        check(
            "fa",
            i,
            &outcome(build_schedule_fa(&fa, 2025, AY)),
            &case["fa_out"],
            &mut bad,
        );
        check(
            "fsi",
            i,
            &outcome(build_schedule_fsi(&fsi, AY)),
            &case["fsi_out"],
            &mut bad,
        );
        check(
            "tr1",
            i,
            &outcome(build_schedule_tr1(&fsi, AY)),
            &case["tr1_out"],
            &mut bad,
        );
    }
    finish(&bad);
}

#[test]
fn assets_and_liabilities() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["al"].as_array().unwrap().iter().enumerate() {
        let inp: ReturnInput = serde_json::from_value(case["in"].clone()).unwrap();
        let required: Vec<Value> = [0.0, 5_000_000.0, 5_000_001.0]
            .iter()
            .map(|t| json!([t, al::required(rules(), *t)]))
            .collect();
        check("required", i, &json!(required), &case["required"], &mut bad);
        check(
            "problems",
            i,
            &json!(al::problems(&inp)),
            &case["problems"],
            &mut bad,
        );
        let lacking: Vec<String> = serde_json::from_value(case["lacking"].clone()).unwrap();
        let found = found(&case["found"]);
        check(
            "notes",
            i,
            &json!(al::notes(&inp, &found, &lacking)),
            &case["notes"],
            &mut bad,
        );
        check(
            "with_state",
            i,
            &found_json(&al::with_state(&found, &inp.address)),
            &case["with_state"],
            &mut bad,
        );
        let schedule = inp.assets_liabilities.as_ref().map(al::schedule);
        check("schedule", i, &json!(schedule), &case["schedule"], &mut bad);
        check(
            "from_filed",
            i,
            &Value::Object(al::from_filed(&case["filed"], "2025-26")),
            &case["from_filed"],
            &mut bad,
        );
    }
    finish(&bad);
}

#[test]
fn family_page() {
    let r = reference();
    let end = jiff::civil::date(2026, 3, 31);
    let mut bad = Vec::new();
    for (i, case) in r["family"].as_array().unwrap().iter().enumerate() {
        if let Some(pair) = case.get("amount") {
            let text = match &pair[0] {
                Value::String(t) => t.clone(),
                other => other.to_string(),
            };
            check("amount", i, &json!(amount(&text)), &pair[1], &mut bad);
        } else if let Some(rows) = case.get("owed_on") {
            for row in rows.as_array().unwrap() {
                let got = owed_on(
                    f(&row[0]),
                    row[1].as_str().unwrap().parse().unwrap(),
                    f(&row[2]),
                    f(&row[3]),
                    end,
                );
                check("owed_on", i, &json!(got), &row[4], &mut bad);
            }
        } else {
            let cards: Vec<FamilyCard> = case["cards"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| FamilyCard {
                    category: s(&c[0]),
                    label: s(&c[1]),
                    fields: c[2]
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                })
                .collect();
            let tracked: Vec<PropertyFound> =
                serde_json::from_value(case["tracked"].clone()).unwrap();
            let got = family_assets(&cards, end, &tracked);
            let got = json!({"amounts": got.amounts, "immovable": got.immovable, "sources": got.sources, "notes": got.notes});
            check("family", i, &got, &case["out"], &mut bad);
        }
    }
    finish(&bad);
}

#[test]
fn sbi_reference_rates() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["sbi"].as_array().unwrap().iter().enumerate() {
        let got = outcome(parse_sbi_rates(&s(&case["text"])).map(|rows| {
            rows.into_iter()
                .map(|(d, v)| json!([d.to_string(), v]))
                .collect::<Vec<_>>()
        }));
        check("sbi", i, &got, &case["out"], &mut bad);
    }
    finish(&bad);
}
