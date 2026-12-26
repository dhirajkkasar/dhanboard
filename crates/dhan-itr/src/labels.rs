//! Year labels as Python's `app/engine/itr/ay.py` reads and writes them.

use dhan_pytext as pytext;

use crate::error::ItrError;

fn bad(label: &str, why: &str) -> ItrError {
    ItrError::Refused(format!(
        "Invalid year label {}. {why}",
        crate::text::quoted(label)
    ))
}

/// `2025` to `2025-26`.
pub(crate) fn year_label(start: i128) -> String {
    // `i128::MAX + 1` still has a last two digits.
    let next = start
        .checked_add(1)
        .map_or_else(|| (start.unsigned_abs() + 1).to_string(), |n| n.to_string());
    let tail: String = next
        .chars()
        .skip(next.chars().count().saturating_sub(2))
        .collect();
    format!("{start}-{tail}")
}

/// Python's `ay_to_fy`: `2025-26` (or `2025-2026`) to `2024-25`. Years beyond `i128` are
/// refused as not a year label.
pub fn ay_to_fy(label: &str) -> Result<String, ItrError> {
    Ok(year_label(split(label)? - 1))
}

/// Python's `fy_to_ay`: `2024-25` to `2025-26`.
pub fn fy_to_ay(label: &str) -> Result<String, ItrError> {
    let start = split(label)?;
    start
        .checked_add(1)
        .map(year_label)
        .ok_or_else(|| bad(label, "Expected format 'YYYY-YY'."))
}

/// Python's `_split`: the first year of a `YYYY-YY` or `YYYY-YYYY` label.
fn split(label: &str) -> Result<i128, ItrError> {
    let bad = |why: &str| bad(label, why);
    let parts: Vec<&str> = label.split('-').collect();
    let [start, suffix] = parts[..] else {
        return Err(bad("Expected format 'YYYY-YY'."));
    };
    if [start, suffix]
        .iter()
        .any(|p| p.is_empty() || !p.chars().all(pytext::is_digit))
    {
        return Err(bad("Expected format 'YYYY-YY'."));
    }
    // `str.isdigit()` takes superscripts, which `int()` then refuses.
    let number = |s: &str| {
        pytext::py_int(s).ok_or_else(|| {
            ItrError::Refused(format!(
                "invalid literal for int() with base 10: {}",
                crate::text::quoted(s)
            ))
        })
    };
    let (start, suffix) = (number(start)?, number(suffix)?);
    // The year before the end year, which cannot overflow where the end year itself would.
    let before_end = if suffix < 100 {
        start
            .checked_div(100)
            .and_then(|h| h.checked_mul(100))
            .and_then(|h| h.checked_add(suffix - 1))
    } else {
        Some(suffix - 1)
    };
    match before_end {
        Some(year) if year == start => Ok(start),
        Some(_) => Err(bad("End year must be start year + 1.")),
        None => Err(bad("Expected format 'YYYY-YY'.")),
    }
}
