//! XIRR against every call the Python test suite made to pyxirr, recorded in
//! `tools/parity/reference/xirr.jsonl`.

#![allow(clippy::unwrap_used)] // a test file

use dhan_domain::py_round;
use dhan_engine::xirr;
use jiff::civil::Date;
use serde_json::Value;

#[test]
fn every_recorded_xirr_matches_pyxirr() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/xirr.jsonl"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut checked = 0;
    let mut exact = 0;
    for line in text.lines().filter(|l| !l.is_empty()) {
        let case: Value = serde_json::from_str(line).unwrap();
        let dates: Vec<Date> = case["dates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d.as_str().unwrap().parse().unwrap())
            .collect();
        let amounts: Vec<f64> = case["amounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_f64().unwrap())
            .collect();
        let flows: Vec<(Date, f64)> = dates.into_iter().zip(amounts).collect();
        let got = xirr(&flows);
        match case.get("result").and_then(Value::as_f64) {
            Some(want) => {
                let got = got.unwrap_or_else(|| panic!("{line}: no rate"));
                assert!(
                    (got - want).abs() <= 1e-9 * want.abs().max(1.0),
                    "{line}: got {got}"
                );
                exact += usize::from(got.to_bits() == want.to_bits());
                // What the app shows is rounded to 6 decimals: that must match exactly.
                assert_eq!(py_round(got, 6), py_round(want, 6), "{line}");
            }
            None => assert!(
                got.is_none(),
                "{line}: Python gave no rate, Rust gave {got:?}"
            ),
        }
        checked += 1;
    }
    assert!(checked > 100, "{checked}");
    // Same operations in the same order as pyxirr: the very same floats. (macOS's maths
    // library may differ in the last bit; the rounded check above is what the app shows.)
    if cfg!(target_os = "linux") {
        assert_eq!(
            exact, checked,
            "only {exact} of {checked} identical to the bit"
        );
    }
}
