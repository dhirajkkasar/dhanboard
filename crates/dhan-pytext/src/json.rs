//! Python's `str()` and `repr()` of values read from JSON.

use crate::py_repr;

/// Python's `str()` of a value read from JSON: text as it is, anything else as `repr`.
pub fn py_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => py_value_repr(other),
    }
}

/// Python's `repr` of a value read from JSON.
pub fn py_value_repr(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::String(s) => py_repr(s),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        Value::Number(n) => n
            .as_i64()
            .map(|i| i.to_string())
            .or_else(|| n.as_u64().map(|u| u.to_string()))
            .unwrap_or_else(|| crate::py_float_str(n.as_f64().unwrap_or(0.0))),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(py_value_repr)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), py_value_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Python's `json.dumps(value)` with its defaults: `", "` and `": "` between items, and
/// every character outside ASCII written as `\uXXXX` (a surrogate pair above U+FFFF).
pub fn py_json_dumps(v: &serde_json::Value) -> String {
    let mut out = String::new();
    dump(v, &mut out);
    out
}

fn dump(v: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(
            &n.as_i64()
                .map(|i| i.to_string())
                .or_else(|| n.as_u64().map(|u| u.to_string()))
                .unwrap_or_else(|| crate::py_float_str(n.as_f64().unwrap_or(0.0))),
        ),
        Value::String(s) => quote(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                quote(k, out);
                out.push_str(": ");
                dump(item, out);
            }
            out.push('}');
        }
    }
}

fn quote(s: &str, out: &mut String) {
    use std::fmt::Write as _;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0_u16; 2];
                for u in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{u:04x}");
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::py_json_dumps;

    #[test]
    fn values_are_written_as_python_writes_them() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"a": [1, 2.5, 1e16, true, null], "é😀": "x\"\n\u0001"}"#)
                .expect("json");
        assert_eq!(
            py_json_dumps(&v),
            r#"{"a": [1, 2.5, 1e+16, true, null], "\u00e9\ud83d\ude00": "x\"\n\u0001"}"#
        );
    }

    #[test]
    fn del_is_escaped_as_python_escapes_it() {
        assert_eq!(
            py_json_dumps(&serde_json::Value::from("a\u{7f}\u{1f}")),
            "\"a\\u007f\\u001f\""
        );
    }
}
