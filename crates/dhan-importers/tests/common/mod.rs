//! What the parity tests share: the recorded cases' layout (see
//! `tools/parity/python/record_mf_cases.py`), the JSON the Python recorders hash, and the
//! tally of cases that differ.

#![allow(dead_code)] // each test uses its own part

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use dhan_domain::{py_float_str, sha256_hex};
use dhan_importers::{ImportResult, ParsedTransaction, Validation};
use dhan_pdf::Page;
use serde_json::{Value, json};

/// A folder of `tools/parity/reference`.
pub(crate) fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference")
        .join(name)
}

/// A float as the recorders write it: Python's `repr`.
pub(crate) fn f(x: f64) -> Value {
    Value::String(py_float_str(x))
}

pub(crate) fn of(x: Option<f64>) -> Value {
    x.map_or(Value::Null, f)
}

pub(crate) fn day(d: Option<jiff::civil::Date>) -> Value {
    d.map_or(Value::Null, |d| Value::String(d.to_string()))
}

/// `dataclasses.asdict` of a `ParsedTransaction`.
pub(crate) fn txn(t: &ParsedTransaction) -> Value {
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

pub(crate) fn txns(r: &ImportResult) -> Value {
    Value::Array(r.transactions.iter().map(txn).collect())
}

/// What `validate` said, with Python's `{}` for no hints.
pub(crate) fn validation(v: &Validation) -> Value {
    let hints = v.required_inputs.as_ref().map_or_else(
        || json!({}),
        |h| json!({"required_months": h.required_months, "provided_months": h.provided_months}),
    );
    json!({"is_valid": v.is_valid, "errors": v.errors, "required_inputs": hints})
}

/// `json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))`.
pub(crate) fn canonical(v: &Value) -> String {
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

pub(crate) fn index(v: &Value) -> usize {
    usize::try_from(v.as_u64().expect("recorded index")).expect("index")
}

/// A recorded text with its line edits: `set`, `del` and `ins`.
pub(crate) fn text_of(base: &Value, edits: &[Value]) -> String {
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

/// Recorded pages with their edits: a page's text, or a table's cell or row.
pub(crate) fn pages_of(base: &Value, edits: &[Value]) -> Vec<Page> {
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

/// The recording of a folder: its `bases.json` and its cases, one per line.
pub(crate) fn recording(folder: &Path) -> (Value, Vec<Value>) {
    let bases = std::fs::read_to_string(folder.join("bases.json")).map_or(Value::Null, |text| {
        serde_json::from_str(&text).expect("bases")
    });
    let cases = std::fs::read_to_string(folder.join("cases.jsonl"))
        .expect("recording")
        .lines()
        .map(|line| serde_json::from_str(line).expect("recorded case"))
        .collect();
    (bases, cases)
}

/// The cases checked, those that differ, and the first few differences.
#[derive(Default)]
pub(crate) struct Tally {
    checked: usize,
    bad: usize,
    report: String,
}

impl Tally {
    /// Compares one case: where Python stopped, Rust must say there is an error; otherwise
    /// the outcome must hash as Python's did.
    pub(crate) fn check(
        &mut self,
        n: usize,
        case: &Value,
        failed: bool,
        got: impl FnOnce() -> Value,
    ) {
        self.checked += 1;
        let same = if case.get("crash").is_some() {
            failed
        } else {
            let got = canonical(&got());
            let ok = sha256_hex(&got) == case["sha"].as_str().expect("sha");
            if !ok && self.bad < 3 {
                let _ = writeln!(self.report, "case {n} ({}): got {got}", case["importer"]);
                if let Some(want) = case.get("out") {
                    let _ = writeln!(self.report, "  want {}", canonical(want));
                }
            }
            ok
        };
        if !same {
            self.bad += 1;
        }
    }

    /// Fails unless at least `least` cases were checked and none differ.
    pub(crate) fn finish(&self, least: usize) {
        assert!(self.checked >= least, "only {} cases", self.checked);
        assert!(
            self.bad == 0,
            "{} of {} differ:\n{}",
            self.bad,
            self.checked,
            self.report
        );
    }
}
