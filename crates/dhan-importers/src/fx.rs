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
        .map(|t| format!("{}-{:02}", t.date.year(), t.date.month()))
        .collect();
    months.into_iter().collect()
}
