//! Reading filed returns, against the Python app, recorded by
//! `tools/parity/python/record_itr_filed.py` from the files `record_itr_files.py` built,
//! made to look filed and changed in odd ways.
#![allow(clippy::unwrap_used)]

mod common;

use common::{check, finish};
use dhan_itr::filed::parse_filed_return;
use serde_json::{Value, json};

fn load(name: &str) -> Value {
    let path = format!(
        "{}/../../tools/parity/reference/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Python's `apply`: a change whose place is not there is skipped.
fn apply(doc: &mut Value, changes: &Value) {
    for c in changes.as_array().unwrap() {
        let path = c[0].as_array().unwrap();
        let (last, steps) = path.split_last().unwrap();
        let mut node = Some(&mut *doc);
        for step in steps {
            node = node.and_then(|n| match step {
                Value::String(k) => n.get_mut(k.as_str()),
                _ => n.get_mut(usize::try_from(step.as_u64().unwrap()).unwrap()),
            });
        }
        let Some(node) = node else { continue };
        match (node, last, c[1].as_str().unwrap()) {
            (Value::Object(m), Value::String(k), "del") => {
                m.shift_remove(k);
            }
            (Value::Object(m), Value::String(k), _) => {
                m.insert(k.clone(), c[2].clone());
            }
            (Value::Array(a), Value::Number(i), "set") => {
                if let Some(slot) = a.get_mut(usize::try_from(i.as_u64().unwrap()).unwrap()) {
                    *slot = c[2].clone();
                }
            }
            _ => {}
        }
    }
}

/// The bytes Python sent: JSON as Python writes it (no ASCII escapes), in an encoding.
fn encode(doc: &Value, how: &str) -> Vec<u8> {
    let text = py_dumps(doc);
    match how {
        "bom" => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        "utf16" => {
            let mut out = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                out.extend(unit.to_le_bytes());
            }
            out
        }
        "broken" => text.as_bytes()[..text.len() - 3].to_vec(),
        _ => text.into_bytes(),
    }
}

/// `json.dumps(doc, ensure_ascii=False)`: the same values; spacing does not matter to a
/// reader, but cutting three bytes off must cut the same characters, so the separators match.
fn py_dumps(v: &Value) -> String {
    match v {
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(py_dumps).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| format!("{}: {}", Value::from(k.as_str()), py_dumps(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

/// Whether a change puts a date or the PAN that is not text, or an absurd year, where Python
/// takes it as it is (and stores a number as a date); this app refuses the file as malformed.
fn odd_text(changes: &Value) -> bool {
    let not_text = |v: &Value| !(v.is_null() || v.is_string());
    changes.as_array().unwrap().iter().any(|c| {
        let key = c[0].as_array().unwrap().last().unwrap();
        let v = &c[2];
        match key.as_str() {
            Some("Date") => not_text(v),
            Some("PAN") => !v.is_string(),
            // A year beyond any real one is refused too.
            Some("AssessmentYear") => v.as_f64().is_some_and(|y| y.abs() > 1e12),
            Some("ScheduleCFL") => {
                v.as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                    .any(|block| {
                        block
                            .as_object()
                            .into_iter()
                            .flat_map(|m| m.values())
                            .any(|detail| detail.get("DateOfFiling").is_some_and(not_text))
                    })
            }
            _ => false,
        }
    })
}

#[test]
fn filed_returns() {
    let files = load("itr_files.json");
    let cases = load("itr_filed.json");
    let mut bad = Vec::new();
    for (n, case) in cases["filed"].as_array().unwrap().iter().enumerate() {
        let (i, j) = (
            usize::try_from(case["base"][0].as_u64().unwrap()).unwrap(),
            usize::try_from(case["base"][1].as_u64().unwrap()).unwrap(),
        );
        let mut doc = files["files"][i]["built"][j]["out"]["ok"].clone();
        apply(&mut doc, &case["changes"]);
        let raw = encode(&doc, case["encoding"].as_str().unwrap());
        let got = match parse_filed_return(&raw) {
            Ok(f) => {
                assert_eq!(f.document, doc);
                json!({"ok": {
                    "form": f.form, "ay_label": f.ay_label, "fy_label": f.fy_label, "pan": f.pan,
                    "identity": f.identity, "losses": f.losses, "filed_on": f.filed_on,
                    "revised": f.revised, "warnings": f.warnings,
                }})
            }
            Err(e) => json!({"error": e.to_string()}),
        };
        let want = if case["out"].get("ok").is_some() && odd_text(&case["changes"]) {
            json!({"error": "Could not read this return: parts of it are missing or malformed"})
        } else {
            case["out"].clone()
        };
        if want.get("crash").is_none() {
            check("filed", n, &got, &want, &mut bad);
        }
    }
    finish(&bad);
}
