//! ITR-1 and ITR-2 files, and their checks, against the Python app's, recorded by
//! `tools/parity/python/record_itr_files.py` from made-up returns. Each good file is also
//! changed in a few places to try every rule of the schema check.
#![allow(clippy::unwrap_used)]

mod common;

use common::{check, day, finish};
use dhan_itr::draft::{PortfolioFacts, TaxSummary, assemble_draft};
use dhan_itr::foreign::ForeignHolding;
use dhan_itr::forms::get_builder;
use dhan_itr::input::ReturnInput;
use dhan_itr::validation::{ValidationReport, validate_itr_json};
use dhan_rules::FxRates;
use serde_json::{Value, json};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_files.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn issues(report: &ValidationReport) -> Value {
    report
        .issues
        .iter()
        .map(|i| json!([i.rule, i.path, i.message]))
        .collect()
}

/// Applies a recorded change: `[path, "set" | "del", value]`.
fn change(doc: &mut Value, c: &Value) {
    let path = c[0].as_array().unwrap();
    let (last, steps) = path.split_last().unwrap();
    let mut node = doc;
    for step in steps {
        node = match step {
            Value::String(k) => node.get_mut(k.as_str()).unwrap(),
            _ => node
                .get_mut(usize::try_from(step.as_u64().unwrap()).unwrap())
                .unwrap(),
        };
    }
    match (node, last, c[1].as_str().unwrap()) {
        (Value::Object(m), Value::String(k), "del") => {
            m.shift_remove(k);
        }
        (Value::Object(m), Value::String(k), _) => {
            m.insert(k.clone(), c[2].clone());
        }
        (Value::Array(a), Value::Number(i), _) => {
            a[usize::try_from(i.as_u64().unwrap()).unwrap()] = c[2].clone();
        }
        other => panic!("cannot apply {c} at {other:?}"),
    }
}

#[test]
fn files() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["files"].as_array().unwrap().iter().enumerate() {
        let inp: ReturnInput = serde_json::from_value(case["in"].clone()).unwrap();
        let summary: TaxSummary = serde_json::from_value(case["summary"].clone()).unwrap();
        let holdings: Vec<ForeignHolding> =
            serde_json::from_value(case["holdings"].clone()).unwrap();
        let portfolio: PortfolioFacts = serde_json::from_value(case["portfolio"].clone()).unwrap();
        let draft =
            assemble_draft(&inp, &summary, &holdings, &portfolio, FxRates::bundled()).unwrap();
        let generated_on = day(&case["generated_on"]);
        for built in case["built"].as_array().unwrap() {
            let form = built["form"].as_str().unwrap();
            let want = &built["out"];
            let got = get_builder(form, &draft.ay_label)
                .and_then(|b| b.build(&draft, &inp, generated_on));
            let doc = match (got, want.get("crash")) {
                // Python names the folder it looked in; the bundled schemas have no folder.
                (Err(e), Some(crash)) => {
                    let crash = crash.as_str().unwrap();
                    assert!(crash.starts_with("MissingItrSchemaError"), "{crash}");
                    assert_eq!(
                        e.to_string(),
                        format!("No bundled {form} schema for AY {}", draft.ay_label)
                    );
                    continue;
                }
                (Err(e), None) => {
                    check(form, i, &json!({"error": e.to_string()}), want, &mut bad);
                    continue;
                }
                (Ok(doc), _) => doc,
            };
            let ay = draft.ay_label.parse().unwrap();
            let report = validate_itr_json(&doc, ay, form).unwrap();
            check(
                form,
                i,
                &json!({"ok": doc, "issues": issues(&report)}),
                want,
                &mut bad,
            );
            for (m, changed) in built["mutated"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let mut copy = doc.clone();
                for c in changed["changes"].as_array().unwrap() {
                    change(&mut copy, c);
                }
                let report = validate_itr_json(&copy, ay, form).unwrap();
                // Python fails on some odd values; here the check must simply finish.
                if changed.get("crash").is_none() {
                    check(
                        &format!("{form} changed {m}"),
                        i,
                        &issues(&report),
                        &changed["issues"],
                        &mut bad,
                    );
                }
            }
        }
    }
    finish(&bad);
}
