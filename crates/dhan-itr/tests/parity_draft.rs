//! Return drafts against the Python app's, recorded by
//! `tools/parity/python/record_itr_draft.py` from made-up returns and portfolios.
#![allow(clippy::unwrap_used)]

mod common;

use common::{check, finish};
use dhan_itr::draft::{PortfolioFacts, TaxSummary, assemble_draft};
use dhan_itr::foreign::ForeignHolding;
use dhan_itr::input::ReturnInput;
use dhan_rules::FxRates;
use serde_json::{Value, json};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/itr_draft.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn drafts() {
    let r = reference();
    let mut bad = Vec::new();
    for (i, case) in r["drafts"].as_array().unwrap().iter().enumerate() {
        let inp: ReturnInput = serde_json::from_value(case["in"].clone()).unwrap();
        let summary: TaxSummary = serde_json::from_value(case["summary"].clone()).unwrap();
        let holdings: Vec<ForeignHolding> =
            serde_json::from_value(case["holdings"].clone()).unwrap();
        let portfolio: PortfolioFacts = serde_json::from_value(case["portfolio"].clone()).unwrap();
        let got = match assemble_draft(&inp, &summary, &holdings, &portfolio, FxRates::bundled()) {
            Ok(d) => json!({"ok": d}),
            Err(e) => json!({"error": e.to_string()}),
        };
        check("draft", i, &got, &case["out"], &mut bad);
    }
    finish(&bad);
}
