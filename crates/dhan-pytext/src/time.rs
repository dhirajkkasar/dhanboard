//! Python's `datetime.strptime` for the one format the statements print.

use std::sync::LazyLock;

use regex::Regex;

use crate::{lower, py_int, py_regex, py_repr};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// The regex `_strptime` builds for `%d-%b-%Y`, matched from the start as `re.match` does.
static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
    py_regex(
        r"(?i)\A(3[01]|[12]\d|0[1-9]|[1-9]| [1-9])-(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)-(\d\d\d\d)",
    )
});

/// Python's `datetime.strptime(text, "%d-%b-%Y")` as (year, month, day), in the C locale.
///
/// # Errors
/// The message of Python's `ValueError`, word for word.
pub fn strptime_d_b_y(text: &str) -> Result<(i32, u8, u8), String> {
    let Some(m) = FORMAT.captures(text) else {
        return Err(format!(
            "time data {} does not match format '%d-%b-%Y'",
            py_repr(text)
        ));
    };
    let end = m.get(0).map_or(0, |g| g.end());
    if end != text.len() {
        return Err(format!("unconverted data remains: {}", &text[end..]));
    }
    let year = py_int(&m[3])
        .and_then(|y| i32::try_from(y).ok())
        .unwrap_or(0);
    // `IGNORECASE` lets `ſ` stand for `s`; its lower case is still `ſ`, which is no month.
    let word = lower(&m[2]);
    let Some(month) = MONTHS.iter().position(|name| *name == word) else {
        return Err(format!("{} is not in list", py_repr(&word)));
    };
    let day = py_int(m[1].trim_start())
        .and_then(|d| u8::try_from(d).ok())
        .unwrap_or(0);
    if year == 0 {
        return Err("year 0 is out of range".into());
    }
    let month = u8::try_from(month + 1).unwrap_or(1);
    if day > days_in_month(year, month) {
        return Err("day is out of range for month".into());
    }
    Ok((year, month, day))
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_python() {
        assert_eq!(strptime_d_b_y("01-JAN-2025"), Ok((2025, 1, 1)));
        assert_eq!(strptime_d_b_y("1٣-Jan-2025"), Ok((2025, 1, 13)));
        assert_eq!(strptime_d_b_y("01-Jan-２０２５"), Ok((2025, 1, 1)));
        assert_eq!(strptime_d_b_y("29-Feb-2024"), Ok((2024, 2, 29)));
        assert_eq!(
            strptime_d_b_y("30-Feb-2025").unwrap_err(),
            "day is out of range for month"
        );
        assert_eq!(
            strptime_d_b_y("01-Jan-0000").unwrap_err(),
            "year 0 is out of range"
        );
        assert_eq!(
            strptime_d_b_y("01-ſep-2025").unwrap_err(),
            "'ſep' is not in list"
        );
        assert_eq!(
            strptime_d_b_y("00-Jan-2025").unwrap_err(),
            "time data '00-Jan-2025' does not match format '%d-%b-%Y'"
        );
        assert_eq!(
            strptime_d_b_y("01-Jan-20250").unwrap_err(),
            "unconverted data remains: 0"
        );
    }
}
