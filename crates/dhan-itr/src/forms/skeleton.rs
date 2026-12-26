//! The skeleton of a form, read from its bundled schema, and the field conventions both forms
//! share. Ported from `app/engine/itr/builders/common.py`.
//!
//! The builders never keep a list of required fields: they start from a skeleton in which
//! every required branch holds a zero of its type, and overlay the real values. A new schema
//! can then only change what the skeleton holds, and a newly required field shows up as a
//! zero to fill in, not as a failed check.

use dhan_pytext as pytext;
use serde_json::{Map, Value};

use crate::error::ItrError;
use crate::input::Dict;
use crate::rounding::rupees;

/// Sample values for the literal patterns in the official schemas. Any other pattern gets
/// `X`, which fails the check on purpose, so a change of schema shows rather than being
/// filed wrong.
const PATTERN_SAMPLES: [(&str, &str); 12] = [
    ("[S][W][0-9]{8}", "SW00000000"),
    ("Y|N", "N"),
    ("-|.{44}", "-"),
    ("2026", "2026"),
    ("ITR-1", "ITR-1"),
    ("ITR-2", "ITR-2"),
    ("Ver1.0", "Ver1.0"),
    ("2026-07-31", "2026-07-31"),
    (
        r"([12]\d{3}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01]))",
        "2026-06-15",
    ),
    ("[A-Z]{5}[0-9]{4}[A-Z]", "AAAAA0000A"),
    ("[A-Z]{3}[P][A-Z][0-9]{4}[A-Z]", "AAAPA0000A"),
    (
        r"([\.a-zA-Z0-9_\-])+@([a-zA-Z0-9_\-])+(([a-zA-Z0-9_\-])*\.([a-zA-Z0-9_\-])+)+",
        "a@b.co",
    ),
];

/// How deep `$ref` and `allOf` are followed before a node is taken as it is.
const MAX_DEPTH: usize = 40;

/// A node with `$ref` resolved and the branches of `allOf` merged into one, the node's own
/// keys last.
pub fn deref(schema: &Value, node: &Value) -> Value {
    deref_at(schema, node, 0)
}

fn deref_at(schema: &Value, node: &Value, depth: usize) -> Value {
    let Some(map) = node.as_object() else {
        return node.clone();
    };
    if depth > MAX_DEPTH {
        return node.clone();
    }
    if let Some(target) = map.get("$ref") {
        let name = target
            .as_str()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("");
        return match schema["definitions"].get(name) {
            Some(found) => deref_at(schema, found, depth + 1),
            None => Value::Null,
        };
    }
    if let Some(Value::Array(parts)) = map.get("allOf") {
        let mut merged = Map::new();
        for part in parts {
            if let Value::Object(resolved) = deref_at(schema, part, depth + 1) {
                merged.extend(resolved);
            }
        }
        for (k, v) in map {
            if k != "allOf" {
                merged.insert(k.clone(), v.clone());
            }
        }
        return Value::Object(merged);
    }
    node.clone()
}

/// The least value the schema allows at `node`: zeros, empty lists, sample text, and only
/// the required keys of an object.
pub fn zero(schema: &Value, node: &Value) -> Value {
    zero_at(schema, node, 0)
}

fn zero_at(schema: &Value, node: &Value, depth: usize) -> Value {
    let node = deref(schema, node);
    let Some(map) = node.as_object() else {
        return Value::Null;
    };
    if depth > MAX_DEPTH {
        return Value::Null;
    }
    if let Some(first) = map.get("enum").and_then(|e| e.get(0)) {
        return first.clone();
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(first) = map.get(key).and_then(|e| e.get(0)) {
            return zero_at(schema, first, depth + 1);
        }
    }
    let kind = match map.get("type") {
        Some(Value::Array(kinds)) => kinds.first().and_then(Value::as_str),
        Some(kind) => kind.as_str(),
        None => None,
    };
    if kind == Some("object") || map.contains_key("properties") {
        let empty = Map::new();
        let props = map
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let mut out = Map::new();
        for name in map
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Some(prop) = props.get(name) {
                out.insert(name.to_owned(), zero_at(schema, prop, depth + 1));
            }
        }
        return Value::Object(out);
    }
    match kind {
        Some("array") => Value::Array(Vec::new()),
        Some(number @ ("integer" | "number")) => match map.get("minimum") {
            Some(Value::Number(min)) if min.as_f64().is_some_and(|m| m > 0.0) => {
                if number == "number" || min.is_i64() || min.is_u64() {
                    Value::Number(min.clone())
                } else {
                    #[allow(clippy::cast_possible_truncation)] // a schema's own small minimum
                    Value::from(min.as_f64().unwrap_or(0.0).trunc() as i64)
                }
            }
            _ => Value::from(0),
        },
        Some("boolean") => Value::Bool(false),
        Some("string") => {
            let pattern = map.get("pattern").and_then(Value::as_str);
            let sample = PATTERN_SAMPLES
                .iter()
                .find(|(p, _)| Some(*p) == pattern)
                .map_or("X", |(_, s)| s);
            Value::from(sample)
        }
        _ => Value::Null,
    }
}

/// `{"ITR": {form_key: skeleton}}`: every required branch, and a required-only skeleton of
/// each optional schedule in `extra` that the builder means to fill.
pub fn build_skeleton(schema: &Value, form_key: &str, extra: &[&str]) -> Value {
    let mut doc = Map::new();
    doc.insert("ITR".into(), zero(schema, &schema["properties"]["ITR"]));
    let mut doc = Value::Object(doc);
    if let Some(body) = doc["ITR"].get_mut(form_key).and_then(Value::as_object_mut) {
        for name in extra {
            if !body.contains_key(*name)
                && let Some(def) = schema["definitions"].get(*name)
            {
                body.insert((*name).to_owned(), zero(schema, def));
            }
        }
    }
    doc
}

/// The object at `key` of `map`, made an empty one first if it is missing or not an object.
/// Every key the builders reach this way is required by the bundled schemas, so the skeleton
/// already holds it.
pub fn node<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let slot = map
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !slot.is_object() {
        *slot = Value::Object(Map::new());
    }
    match slot {
        Value::Object(m) => m,
        _ => unreachable!("made an object just above"),
    }
}

/// Python's `dict.update`: keys already there keep their place.
pub fn update(map: &mut Map<String, Value>, from: Map<String, Value>) {
    for (k, v) in from {
        map.insert(k, v);
    }
}

// ── field conventions both forms share ──────────────────────────────────────

/// The PAN, or a valid placeholder when it is not ten characters: a bad PAN is never written.
pub fn safe_pan(pan: &str) -> String {
    let pan = pytext::upper(pytext::strip(pan));
    if pan.chars().count() == 10 {
        pan
    } else {
        "AAAAA0000A".into()
    }
}

/// Python's `int()` of text that `str.isdigit()` accepted: superscripts pass that test and
/// fail this one, with Python's message.
fn digits_value(text: &str) -> Result<Option<i128>, ItrError> {
    // Python's limit on converting long text to a number.
    let n = text.chars().count();
    if n > 4300 {
        return Err(ItrError::Refused(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {n} \
             digits; use sys.set_int_max_str_digits() to increase the limit"
        )));
    }
    if text.chars().all(|c| pytext::decimal(c).is_some()) {
        // Every character a decimal digit: only the size can stop it.
        return Ok(pytext::py_int(text));
    }
    Err(ItrError::Refused(format!(
        "invalid literal for int() with base 10: {}",
        crate::text::quoted(text)
    )))
}

/// The state code as two digits, or `99` (foreign) when it is not one of 1 to 37.
pub fn state_code(code: &str) -> Result<String, ItrError> {
    let code = pytext::strip(code);
    if !code.is_empty() && code.chars().all(pytext::is_digit) {
        // More digits than an `i128` holds is still a number, and not a state.
        if let Some(n) = digits_value(code)?
            && (1..=37).contains(&n)
        {
            return Ok(format!("{n:02}"));
        }
    }
    Ok("99".into())
}

/// The last ten digits of a mobile number, or `9999999999` with fewer than five digits.
pub fn mobile(number: Option<&str>) -> Result<i64, ItrError> {
    let digits: Vec<char> = number
        .unwrap_or("")
        .chars()
        .filter(|c| pytext::is_digit(*c))
        .collect();
    if digits.len() < 5 {
        return Ok(9_999_999_999);
    }
    let last: String = digits[digits.len().saturating_sub(10)..].iter().collect();
    let value = digits_value(&last)?.unwrap_or(0);
    // Ten digits at most, so it always fits.
    Ok(i64::try_from(value).unwrap_or(9_999_999_999))
}

/// A Chapter VI-A block from `{schema property name: amount}`, and the names the schema does
/// not define, sorted. `TotalChapVIADeductions` is the sum of the sections placed.
pub fn chapter_via_block(
    schema: &Value,
    node_schema: &Value,
    declared: &Dict<f64>,
) -> (Map<String, Value>, Vec<String>) {
    let mut block = match zero(schema, node_schema) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    let resolved = deref(schema, node_schema);
    let known = resolved.get("properties").and_then(Value::as_object);
    let has = |k: &str| known.is_some_and(|p| p.contains_key(k));
    let mut unknown: Vec<String> = declared.keys().filter(|k| !has(k)).cloned().collect();
    unknown.sort();
    let mut total = 0_i64;
    for (key, amount) in declared {
        if has(key) && key != "TotalChapVIADeductions" {
            let value = rupees(*amount);
            block.insert(key.clone(), value.into());
            total += value;
        }
    }
    if has("TotalChapVIADeductions") {
        block.insert("TotalChapVIADeductions".into(), total.into());
    }
    (block, unknown)
}
