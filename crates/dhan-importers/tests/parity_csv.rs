//! The CSV importers read files as the Python app reads them: 1,820 variations of made-up
//! samples, recorded by `tools/parity/python/record_csv_cases.py` as the SHA-256 of what
//! `parse()` and `validate()` returned.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use dhan_domain::{py_float_str, sha256_hex};
use dhan_importers::{ImportOptions, ImportResult, ParsedTransaction, Registry, Validation};
use serde_json::{Value, json};

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/csv")
}

/// The case's file: its sample with the recorded line edits and raw bytes.
fn file_of(case: &Value) -> Vec<u8> {
    let base = case["base"].as_str().expect("recorded case");
    let text = std::fs::read_to_string(folder().join(format!("{base}.csv"))).expect("sample");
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

fn f(x: Option<f64>) -> Value {
    x.map_or(Value::Null, |x| Value::String(py_float_str(x)))
}

fn txn(t: &ParsedTransaction) -> Value {
    json!({
        "source": t.source.as_str(), "asset_name": t.asset_name,
        "asset_identifier": t.asset_identifier, "asset_type": t.asset_type.as_str(),
        "txn_type": t.txn_type.as_str(), "date": t.date.to_string(), "units": f(t.units),
        "price_per_unit": f(t.price_per_unit), "amount_inr": f(Some(t.amount_inr)),
        "charges_inr": f(Some(t.charges_inr)), "txn_id": t.txn_id,
        "former_txn_id": t.former_txn_id, "lot_id": t.lot_id, "notes": t.notes, "isin": t.isin,
        "exchange": t.exchange, "mfapi_scheme_code": t.mfapi_scheme_code,
        "scheme_category": t.scheme_category,
        "asset_class": t.asset_class.map(dhan_domain::AssetClass::as_str), "forex_rate": f(t.forex_rate),
        "stated_amount_inr": f(t.stated_amount_inr), "stated_units": f(t.stated_units),
        "holder_pan": t.holder_pan, "split_ratio": f(t.split_ratio),
    })
}

fn outcome(r: &ImportResult, v: &Validation) -> Value {
    let hints = v.required_inputs.as_ref().map_or_else(
        || json!({}),
        |h| json!({"required_months": h.required_months, "provided_months": h.provided_months}),
    );
    json!({
        "source": r.source.as_str(),
        "transactions": r.transactions.iter().map(txn).collect::<Vec<_>>(),
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
        "closing_units": r.closing_units.iter()
            .map(|c| json!({"name": c.name, "day": c.day.to_string(), "units": f(Some(c.units))}))
            .collect::<Vec<_>>(),
        "closing_valuation_inr": f(r.closing_valuation_inr),
        "closing_valuation_date": r.closing_valuation_date.map(|d| d.to_string()),
        "closing_valuation_source": r.closing_valuation_source,
        "closing_valuation_notes": r.closing_valuation_notes,
        "validate": {"is_valid": v.is_valid, "errors": v.errors, "required_inputs": hints},
    })
}

/// `json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))`.
fn canonical(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(map) => {
                let ordered: BTreeMap<&String, Value> =
                    map.iter().map(|(k, v)| (k, sorted(v))).collect();
                let mut out = serde_json::Map::new();
                for (k, v) in ordered {
                    out.insert(k.clone(), v);
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sorted(v)).expect("serialisable")
}

#[test]
fn csv_files_read_as_python_reads_them() {
    let registry = Registry::standard();
    let recording = std::fs::read_to_string(folder().join("cases.jsonl")).expect("recording");
    let (mut checked, mut bad, mut report) = (0, 0, String::new());
    for (n, line) in recording.lines().enumerate() {
        let case: Value = serde_json::from_str(line).expect("recorded case");
        let key = case["importer"].as_str().expect("recorded case");
        let source = if key == "nps2" { "nps" } else { key };
        let options = ImportOptions {
            filename: String::new(),
            user_inputs: case["user_inputs"].as_str().map(str::to_owned),
        };
        let importer = registry.get(source, "csv", &options).expect("registered");
        let result = importer.parse(&file_of(&case));
        let checked_result = importer.validate(&result);
        checked += 1;
        let same = if case.get("crash").is_some() {
            // Python crashed here; Rust must report an error.
            !result.errors.is_empty()
        } else {
            let got = canonical(&outcome(&result, &checked_result));
            let ok = sha256_hex(&got) == case["sha"].as_str().expect("recorded case");
            if !ok && bad < 3 {
                let _ = writeln!(report, "case {n} ({key}): got {got}");
                if let Some(want) = case.get("out") {
                    let _ = writeln!(report, "  want {}", canonical(want));
                }
            }
            ok
        };
        if !same {
            bad += 1;
        }
    }
    assert!(checked > 1800, "only {checked} cases");
    assert!(bad == 0, "{bad} of {checked} differ:\n{report}");
}
