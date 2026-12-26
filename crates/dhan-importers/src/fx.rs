//! Checks the USD to INR rates a user gave for a US share file
//! (`ExchangeRateValidationHelper`).

use std::collections::BTreeSet;

use serde_json::Value;

use crate::result::{ImportResult, MonthHints, Validation};

/// The rates typed as JSON, such as `{"2025-03": 86.5}`; `None` when it is not JSON or is
/// `null`, as Python's `json.loads` gives `None` for it. (Python also reads `NaN`,
/// `Infinity`, numbers too large for a float and lone surrogates; such input is refused
/// here as not JSON.)
pub fn parse_exchange_rates_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .ok()
        .filter(|v: &Value| !v.is_null())
}

/// Whether the rates are an object of numbers with one for every month a transaction falls
/// in.
pub fn validate_exchange_rates(result: &ImportResult, rates: Option<&Value>) -> Validation {
    let Some(rates) = rates.filter(|v| !v.is_null()) else {
        return Validation::failed(
            r#"exchange_rates must be valid JSON, e.g. {"2025-03": 86.5}"#,
            None,
        );
    };
    let Some(rates) = rates.as_object() else {
        return Validation::failed(
            r#"exchange_rates must be a dictionary, e.g. {"2025-03": 86.5}"#,
            None,
        );
    };
    // Python's `isinstance(v, (int, float))`, which a bool passes too.
    if !rates.values().all(|v| v.is_number() || v.is_boolean()) {
        return Validation::failed(
            r#"exchange_rates values must be numbers, e.g. {"2025-03": 86.5}"#,
            None,
        );
    }
    let required = required_months(result);
    let missing: Vec<&String> = required
        .iter()
        .filter(|m| !rates.contains_key(*m))
        .collect();
    if missing.is_empty() {
        return Validation::ok();
    }
    let mut provided: Vec<String> = rates.keys().cloned().collect();
    provided.sort();
    let names: Vec<&str> = missing.iter().map(|m| m.as_str()).collect();
    Validation::failed(
        format!("Missing exchange_rates for months: {}", names.join(", ")),
        Some(MonthHints {
            required_months: required,
            provided_months: provided,
        }),
    )
}

/// Every month (`YYYY-MM`, as Python's `strftime("%Y-%m")` on Linux writes it) a
/// transaction falls in, sorted.
pub fn required_months(result: &ImportResult) -> Vec<String> {
    let months: BTreeSet<String> = result
        .transactions
        .iter()
        .map(|t| month_of(t.date))
        .collect();
    months.into_iter().collect()
}

/// Python's truth value of a JSON value: `null`, `false`, zero, `""`, `[]` and `{}` are false.
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python's type name of a JSON value, as `json.loads` makes it.
fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// A rate as a number, where it is one (a bool counts as 0 or 1, as in Python).
pub(crate) fn rate_number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// Python's `x * rate` for a float `x`, with the `TypeError` Python gives for a rate that
/// is not a number.
pub(crate) fn times(x: f64, rate: &Value) -> Result<f64, String> {
    match (rate_number(rate), rate) {
        (Some(r), _) => Ok(x * r),
        (None, Value::String(_) | Value::Array(_)) => {
            Err("can't multiply sequence by non-int of type 'float'".into())
        }
        (None, other) => Err(format!(
            "unsupported operand type(s) for *: 'float' and '{}'",
            type_name(other)
        )),
    }
}

/// Python's `rates.get(month) if rates else None` for rates read from JSON: `None` where
/// the rates are empty or the month is not there; the `AttributeError` where the rates are
/// not an object.
pub(crate) fn rate_for<'a>(
    rates: Option<&'a Value>,
    month: &str,
) -> Result<Option<&'a Value>, String> {
    match rates {
        Some(r) if truthy(r) => match r.as_object() {
            Some(map) => Ok(map.get(month).filter(|v| !v.is_null())),
            None => Err(format!("'{}' object has no attribute 'get'", type_name(r))),
        },
        _ => Ok(None),
    }
}

/// The `YYYY-MM` of a date, as Python's `strftime("%Y-%m")` writes it on Linux.
pub(crate) fn month_of(day: jiff::civil::Date) -> String {
    format!("{}-{:02}", day.year(), day.month())
}
