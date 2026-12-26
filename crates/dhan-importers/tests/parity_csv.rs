//! The CSV importers read files as the Python app reads them: 1,820 variations of made-up
//! samples, recorded by `tools/parity/python/record_csv_cases.py` as the SHA-256 of what
//! `parse()` and `validate()` returned.

mod common;

use common::{Tally, day, f, of, txns, validation};
use dhan_importers::{ImportOptions, ImportResult, Registry, Validation};
use serde_json::{Value, json};

/// The case's file: its sample with the recorded line edits and raw bytes.
fn file_of(case: &Value) -> Vec<u8> {
    let base = case["base"].as_str().expect("recorded case");
    let text =
        std::fs::read_to_string(common::folder("csv").join(format!("{base}.csv"))).expect("sample");
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    for edit in case["edits"].as_array().expect("recorded case") {
        let at = usize::try_from(edit[1].as_u64().expect("recorded case")).expect("index");
        let line = || edit[2].as_str().expect("recorded case").to_owned();
        match edit[0].as_str().expect("recorded case") {
            "set" => lines[at] = line(),
            "del" => {
                lines.remove(at);
            }
            "ins" => lines.insert(at.min(lines.len()), line()),
            other => panic!("unknown edit {other}"),
        }
    }
    let mut data = lines.join("\n").into_bytes();
    if let Some([at, junk]) = case["raw"].as_array().map(Vec::as_slice) {
        let at = usize::try_from(at.as_u64().expect("offset")).expect("offset");
        let junk = hex::decode(junk.as_str().expect("hex")).expect("hex");
        data.splice(at..at, junk);
    }
    data
}

fn outcome(r: &ImportResult, v: &Validation) -> Value {
    json!({
        "source": r.source.as_str(), "transactions": txns(r),
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
        "closing_units": r.closing_units.iter()
            .map(|c| json!({"name": c.name, "day": c.day.to_string(), "units": f(c.units)}))
            .collect::<Vec<_>>(),
        "closing_valuation_inr": of(r.closing_valuation_inr),
        "closing_valuation_date": day(r.closing_valuation_date),
        "closing_valuation_source": r.closing_valuation_source,
        "closing_valuation_notes": r.closing_valuation_notes,
        "validate": validation(v),
    })
}

#[test]
fn csv_files_read_as_python_reads_them() {
    let registry = Registry::standard();
    let (_, cases) = common::recording(&common::folder("csv"));
    let mut tally = Tally::default();
    for (n, case) in cases.iter().enumerate() {
        let key = case["importer"].as_str().expect("recorded case");
        let source = if key == "nps2" { "nps" } else { key };
        let options = ImportOptions {
            filename: String::new(),
            user_inputs: case["user_inputs"].as_str().map(str::to_owned),
        };
        let importer = registry.get(source, "csv", &options).expect("registered");
        let result = importer.parse(&file_of(case));
        let checked = importer.validate(&result);
        // Where Python crashed, Rust must report an error.
        tally.check(n, case, !result.errors.is_empty(), || {
            outcome(&result, &checked)
        });
    }
    tally.finish(1801);
}
