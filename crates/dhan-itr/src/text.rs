//! Python's formatting of figures in messages.

pub(crate) use dhan_pytext::{py_float, py_g, py_repr, py_zfill, thousands};

/// Python's `str()` of a value read from JSON: text as it is, anything else as `repr`.
pub(crate) fn py_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => py_value_repr(other),
    }
}

/// Python's `repr` of a value read from JSON.
pub(crate) fn py_value_repr(v: &serde_json::Value) -> String {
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
            .unwrap_or_else(|| dhan_domain::py_float_str(n.as_f64().unwrap_or(0.0))),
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

/// Python's `repr` of the start of a user's text, at most 32 characters, for a message:
/// the same as Python's for short text, never a long echo of whatever was sent.
pub(crate) fn quoted(text: &str) -> String {
    py_repr(&dhan_domain::echo(text))
}

/// The first `n` characters (code points), as Python's `s[:n]`.
pub(crate) fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_python() {
        assert_eq!(thousands(1_234_567.5), "1,234,568");
        assert_eq!(thousands(2.5), "2");
        assert_eq!(thousands(-1000.0), "-1,000");
        assert_eq!(thousands(-0.4), "-0");
        assert_eq!(thousands(999.0), "999");
        assert_eq!(thousands(f64::NAN), "nan");
        assert_eq!(head("abcdé", 4), "abcd");
    }
}
