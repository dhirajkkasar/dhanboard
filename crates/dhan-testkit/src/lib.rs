//! Test support: builders, fakes for every port, made-up statements. Never a normal dependency.

pub mod fakes;

use serde_json::Value;

/// Differences between two JSON documents, numbers compared as floats (Python writes 0 for
/// an empty sum where Rust writes 0.0).
pub fn json_differences(path: &str, rust: &Value, python: &Value, out: &mut Vec<String>) {
    match (rust, python) {
        #[allow(clippy::float_cmp)] // the port must give Python's figures exactly
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().expect("f64"), b.as_f64().expect("f64"));
            if a != b {
                out.push(format!("{path}: rust {a:?}, python {b:?}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                let missing = Value::String("<missing>".into());
                json_differences(
                    &format!("{path}.{key}"),
                    a.get(key).unwrap_or(&missing),
                    b.get(key).unwrap_or(&missing),
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                json_differences(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if rust == python => {}
        _ => out.push(format!("{path}: rust {rust}, python {python}")),
    }
}
