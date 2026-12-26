//! The mutual fund statements read as the Python app reads them: CAS texts, and CDSL and MF
//! Central pages (text and tables), with thousands of variations, recorded by
//! `tools/parity/python/record_mf_cases.py`; and the made-up PDFs themselves, read whole.

mod common;

use common::{Tally, f, folder, pages_of, recording, text_of, txn};
use dhan_importers::{
    CAS_LOCKED, ImportOptions, ImportResult, Registry, parse_cas_text, parse_cdsl_pages,
    parse_mfcentral_pages,
};
use serde_json::{Value, json};

const FOLDER: &str = "mf";

fn outcome(r: &ImportResult) -> Value {
    json!({
        "source": r.source.as_str(),
        "transactions": r.transactions.iter().map(txn).collect::<Vec<_>>(),
        "snapshots": r.snapshots.iter().map(|s| json!({
            "isin": s.isin, "asset_name": s.asset_name, "date": s.date.to_string(),
            "closing_units": f(s.closing_units), "nav_price_inr": f(s.nav_price_inr),
            "market_value_inr": f(s.market_value_inr), "total_cost_inr": f(s.total_cost_inr),
            "holder_pan": s.holder_pan,
        })).collect::<Vec<_>>(),
        "demat": r.demat.iter().map(|d| json!({
            "isin": d.isin, "name": d.name, "day": d.day.to_string(), "units": f(d.units),
        })).collect::<Vec<_>>(),
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
        "statement_start": r.statement_start.map(|d| d.to_string()),
    })
}

#[test]
fn mutual_fund_statements_read_as_python_reads_them() {
    let (bases, cases) = recording(&folder(FOLDER));
    let registry = Registry::standard();
    let mut tally = Tally::default();
    for (n, case) in cases.iter().enumerate() {
        let kind = case["importer"].as_str().expect("importer");
        let result = if let Some(file) = case["pdf"].as_str() {
            let data = std::fs::read(folder(FOLDER).join(file)).expect("pdf");
            let importer = registry
                .get(kind, "pdf", &ImportOptions::default())
                .expect("registered");
            let result = importer.parse(&data);
            if file == "bad_cas2.pdf" {
                // The owner asked for this message for a locked CAS (Python showed none).
                assert_eq!(result.errors, [CAS_LOCKED]);
                continue;
            }
            result
        } else {
            let base = &bases[case["base"].as_str().expect("base")];
            let edits = case["edits"].as_array().expect("edits");
            match kind {
                "cas" => parse_cas_text(&text_of(base, edits)).unwrap_or_else(|e| {
                    let mut r = ImportResult::new(dhan_importers::Source::Cas);
                    r.errors.push(e);
                    r
                }),
                "cdsl" => parse_cdsl_pages(&pages_of(base, edits)),
                _ => parse_mfcentral_pages(&pages_of(base, edits)),
            }
        };
        tally.check(n, case, !result.errors.is_empty(), || outcome(&result));
    }
    tally.finish(2801);
}
