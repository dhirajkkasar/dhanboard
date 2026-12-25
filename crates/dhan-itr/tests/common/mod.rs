//! What the parity tests share: the recorded reference and the bit-exact comparison.
#![allow(dead_code, clippy::unwrap_used)]

use dhan_domain::Fy;
use dhan_rules::{IncomeTax, TaxRules};
use jiff::civil::Date;
use serde_json::Value;

pub(crate) fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_schedules.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub(crate) fn rules() -> &'static IncomeTax {
    TaxRules::bundled()
        .year("2025-26".parse::<Fy>().unwrap())
        .unwrap()
        .income_tax()
        .unwrap()
}

pub(crate) fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

pub(crate) fn s(v: &Value) -> String {
    v.as_str().unwrap().to_owned()
}

pub(crate) fn day(v: &Value) -> Date {
    v.as_str().unwrap().parse().unwrap()
}

/// The same JSON: numbers by value to the bit, integer and float alike when equal, objects
/// with their keys in the same order.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => f(a).to_bits() == f(b).to_bits(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((k1, v1), (k2, v2))| k1 == k2 && same(v1, v2))
        }
        _ => a == b,
    }
}

pub(crate) fn check(what: &str, i: usize, rust: &Value, python: &Value, bad: &mut Vec<String>) {
    if !same(rust, python) {
        bad.push(format!("{what} #{i}:\n  rust   {rust}\n  python {python}"));
    }
}

pub(crate) fn finish(bad: &[String]) {
    assert!(
        bad.is_empty(),
        "{} differences, first ones:\n{}",
        bad.len(),
        bad.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}
