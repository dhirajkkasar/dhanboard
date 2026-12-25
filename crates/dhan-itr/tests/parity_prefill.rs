//! The pre-filled file and the comparison of figures against the Python app's answers,
//! recorded by `tools/parity/python/record_itr_prefill.py` from made-up files.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::too_many_lines)]

mod common;

use common::{check, f, finish, s};
use dhan_itr::comparison::{ComparisonRow, OwnLosses, Use, compare, settle};
use dhan_itr::error::ItrError;
use dhan_itr::input::ReturnInput;
use dhan_itr::prefill::{merge_prefill, parse_prefill, usable_losses, wrong_year};
use serde_json::{Map, Value, json};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_prefill.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn outcome<T: serde::Serialize>(r: Result<T, ItrError>) -> Value {
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn raw(case: &Value) -> Vec<u8> {
    if let Some(text) = case.get("text") {
        return text.as_str().unwrap().as_bytes().to_vec();
    }
    let hex = s(&case["hex"]);
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

const KEPT: [&str; 16] = [
    "name",
    "first_name",
    "middle_name",
    "last_name",
    "dob",
    "aadhaar",
    "address",
    "bank_accounts",
    "salary",
    "other_income",
    "settled",
    "own_losses",
    "filing",
    "tds_credits",
    "challans",
    "verification",
];

fn kept(inp: &ReturnInput) -> Value {
    let all = serde_json::to_value(inp).unwrap();
    KEPT.iter()
        .map(|k| ((*k).to_owned(), all[*k].clone()))
        .collect::<Map<_, _>>()
        .into()
}

/// A figure beyond ±1e15 anywhere in it: Rust refuses such a file as malformed on purpose.
fn beyond_limit(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_f64().is_some_and(|x| x.abs() > 1e15),
        Value::Array(items) => items.iter().any(beyond_limit),
        Value::Object(m) => m.values().any(beyond_limit),
        _ => false,
    }
}

#[test]
fn prefilled_files_and_the_comparison() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["files"].as_array().unwrap().iter().enumerate() {
        let parsed = parse_prefill(&raw(case));
        if parsed.is_err() && beyond_limit(&case["parsed"]["ok"]["figures"]) {
            continue;
        }
        check(
            "parse",
            i,
            &match &parsed {
                Ok(v) => json!({"ok": v}),
                Err(e) => json!({"error": e.to_string()}),
            },
            &case["parsed"],
            &mut bad,
        );
        let Ok(file) = parsed else { continue };
        let mut inp: ReturnInput = serde_json::from_value(case["before"].clone()).unwrap();
        let notes = merge_prefill(&mut inp, &file);
        check("notes", i, &json!(notes), &case["notes"], &mut bad);
        check("merged", i, &kept(&inp), &case["merged"], &mut bad);
        check(
            "prefill kept",
            i,
            &json!(inp.prefill),
            &json!(file.figures),
            &mut bad,
        );
        let ay = s(&case["ay"]);
        check(
            "usable",
            i,
            &outcome(usable_losses(&file.figures, &ay)),
            &case["usable"],
            &mut bad,
        );
        check(
            "wrong_year",
            i,
            &outcome(wrong_year(&file, &ay)),
            &case["wrong_year"],
            &mut bad,
        );
        let given = &case["compare_in"];
        let (deposits, bonds) = (f(&given["deposits"]), f(&given["bonds"]));
        let losses = OwnLosses {
            stcl: f(&given["losses"]["stcl"]),
            ltcl: f(&given["losses"]["ltcl"]),
        };
        check(
            "compare",
            i,
            &outcome(compare(&inp, deposits, bonds, losses)),
            &case["rows"],
            &mut bad,
        );
        let Some(asked) = case.get("settle_in") else {
            continue;
        };
        let row: ComparisonRow = serde_json::from_value(asked["row"].clone()).unwrap();
        let using = match asked["use"].as_str().unwrap() {
            "ours" => Use::Ours,
            "theirs" => Use::Theirs,
            _ => Use::Typed,
        };
        let done = settle(
            &mut inp,
            &row,
            using,
            asked["amount"].as_f64(),
            &s(&asked["reason"]),
            bonds,
        );
        check(
            "settle",
            i,
            &outcome(done.map(|()| Value::Null)),
            &case["settled"],
            &mut bad,
        );
        check("after", i, &kept(&inp), &case["after"], &mut bad);
        check(
            "rows after",
            i,
            &outcome(compare(&inp, deposits, bonds, losses)),
            &case["rows_after"],
            &mut bad,
        );
    }
    finish(&bad);
}
