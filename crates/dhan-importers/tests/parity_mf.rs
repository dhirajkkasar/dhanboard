//! The mutual fund statements read as the Python app reads them: CAS texts, and CDSL and MF
//! Central pages (text and tables), with thousands of variations, recorded by
//! `tools/parity/python/record_mf_cases.py`; and the made-up PDFs themselves, read whole.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use dhan_domain::{py_float_str, sha256_hex};
use dhan_importers::{
    CAS_LOCKED, ImportOptions, ImportResult, ParsedTransaction, Registry, parse_cas_text,
    parse_cdsl_pages, parse_mfcentral_pages,
};
use dhan_pdf::Page;
use serde_json::{Value, json};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/mf")
}

fn f(x: f64) -> Value {
    Value::String(py_float_str(x))
}

fn of(x: Option<f64>) -> Value {
    x.map_or(Value::Null, f)
}

fn txn(t: &ParsedTransaction) -> Value {
    json!({
        "source": t.source.as_str(), "asset_name": t.asset_name,
        "asset_identifier": t.asset_identifier, "asset_type": t.asset_type.as_str(),
        "txn_type": t.txn_type.as_str(), "date": t.date.to_string(), "units": of(t.units),
        "price_per_unit": of(t.price_per_unit), "amount_inr": f(t.amount_inr),
        "charges_inr": f(t.charges_inr), "txn_id": t.txn_id,
        "former_txn_id": t.former_txn_id, "lot_id": t.lot_id, "notes": t.notes, "isin": t.isin,
        "exchange": t.exchange, "mfapi_scheme_code": t.mfapi_scheme_code,
        "scheme_category": t.scheme_category,
        "asset_class": t.asset_class.map(dhan_domain::AssetClass::as_str),
        "forex_rate": of(t.forex_rate), "stated_amount_inr": of(t.stated_amount_inr),
        "stated_units": of(t.stated_units), "holder_pan": t.holder_pan,
        "split_ratio": of(t.split_ratio),
    })
}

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

/// `json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))`.
fn canonical(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(map) => {
                let ordered: BTreeMap<&String, Value> =
                    map.iter().map(|(k, v)| (k, sorted(v))).collect();
                Value::Object(ordered.into_iter().map(|(k, v)| (k.clone(), v)).collect())
            }
            Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sorted(v)).expect("serialisable")
}

fn index(v: &Value) -> usize {
    usize::try_from(v.as_u64().expect("recorded index")).expect("index")
}

fn text_of(base: &Value, edits: &[Value]) -> String {
    let mut lines: Vec<String> = base
        .as_str()
        .expect("text")
        .split('\n')
        .map(str::to_owned)
        .collect();
    for e in edits {
        let at = index(&e[1]);
        match e[0].as_str().expect("edit") {
            "set" => e[2].as_str().expect("line").clone_into(&mut lines[at]),
            "del" => {
                lines.remove(at);
            }
            "ins" => lines.insert(at.min(lines.len()), e[2].as_str().expect("line").to_owned()),
            other => panic!("unknown edit {other}"),
        }
    }
    lines.join("\n")
}

fn pages_of(base: &Value, edits: &[Value]) -> Vec<Page> {
    let mut pages: Vec<Page> = base
        .as_array()
        .expect("pages")
        .iter()
        .map(|p| Page {
            text: p["text"].as_str().expect("text").to_owned(),
            tables: serde_json::from_value(p["tables"].clone()).expect("tables"),
        })
        .collect();
    for e in edits {
        let page = index(&e[1]);
        match e[0].as_str().expect("edit") {
            "text" => e[2]
                .as_str()
                .expect("text")
                .clone_into(&mut pages[page].text),
            op => {
                let (table, row) = (index(&e[2]), index(&e[3]));
                let rows = &mut pages[page].tables[table];
                match op {
                    "cell" => rows[row][index(&e[4])] = e[5].as_str().map(str::to_owned),
                    "droprow" => {
                        rows.remove(row);
                    }
                    "duprow" => {
                        let copy = rows[row].clone();
                        rows.insert(row, copy);
                    }
                    "dropcell" => {
                        rows[row].remove(index(&e[4]));
                    }
                    other => panic!("unknown edit {other}"),
                }
            }
        }
    }
    pages
}

#[test]
fn mutual_fund_statements_read_as_python_reads_them() {
    let bases: Value =
        serde_json::from_str(&std::fs::read_to_string(folder().join("bases.json")).expect("bases"))
            .expect("bases");
    let recording = std::fs::read_to_string(folder().join("cases.jsonl")).expect("recording");
    let registry = Registry::standard();
    let (mut checked, mut bad, mut report) = (0, 0, String::new());
    for (n, line) in recording.lines().enumerate() {
        let case: Value = serde_json::from_str(line).expect("recorded case");
        let kind = case["importer"].as_str().expect("importer");
        let result = if let Some(file) = case["pdf"].as_str() {
            let data = std::fs::read(folder().join(file)).expect("pdf");
            let importer = registry
                .get(kind, "pdf", &ImportOptions::default())
                .expect("registered");
            let result = importer.parse(&data);
            if file == "bad_cas2.pdf" {
                // The owner asked for this message for a locked CAS (Python showed none).
                assert_eq!(result.errors, [CAS_LOCKED]);
                checked += 1;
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
        checked += 1;
        let same = if case.get("crash").is_some() {
            !result.errors.is_empty()
        } else {
            let got = canonical(&outcome(&result));
            let ok = sha256_hex(&got) == case["sha"].as_str().expect("sha");
            if !ok && bad < 3 {
                let _ = writeln!(report, "case {n} ({kind}): got {got}");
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
    assert!(checked > 2800, "only {checked} cases");
    assert!(bad == 0, "{bad} of {checked} differ:\n{report}");
}
