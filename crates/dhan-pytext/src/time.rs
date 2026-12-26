//! Python's `datetime.strptime` in the C locale, for the directives the statements use:
//! `%Y %y %m %b %B %d %H %I %M %S %p %%`. Whitespace in the format matches any run of
//! whitespace, letters match in any case, and the errors are Python's, word for word.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;

use crate::{lower, py_int, py_regex, py_repr};

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A date and time as `strptime` read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PyDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl PyDateTime {
    /// `date.isoformat()`.
    pub fn iso_date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// The regex `_strptime` builds for a format, and its directives in the order they appear.
type Compiled = (Regex, Vec<char>);

fn compile(format: &str) -> Result<Compiled, String> {
    let mut pattern = String::from(r"(?i)\A");
    let mut fields = Vec::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let Some(d) = chars.next() else {
                return Err("stray % in format '%'".into());
            };
            let part = match d {
                'Y' => r"(\d\d\d\d)",
                'y' => r"(\d\d)",
                'm' | 'I' => r"(1[0-2]|0[1-9]|[1-9])",
                'd' => r"(3[01]|[12]\d|0[1-9]|[1-9]| [1-9])",
                'H' => r"(2[0-3]|[0-1]\d|\d)",
                'M' => r"([0-5]\d|\d)",
                'S' => r"(6[0-1]|[0-5]\d|\d)",
                'p' => r"(am|pm)",
                // Longest names first, as `_strptime` orders them.
                'b' => r"(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)",
                'B' => {
                    r"(september|february|november|december|january|october|august|april|march|july|june|may)"
                }
                '%' => {
                    pattern.push('%');
                    continue;
                }
                other => return Err(format!("'{other}' is a bad directive in format '%{other}'")),
            };
            pattern.push_str(part);
            fields.push(d);
        } else if crate::is_space(c) {
            while chars.peek().is_some_and(|n| crate::is_space(*n)) {
                chars.next();
            }
            pattern.push_str(r"\s+");
        } else {
            pattern.push_str(&regex::escape(&c.to_string()));
        }
    }
    Ok((py_regex(&pattern), fields))
}

/// Python's `datetime.strptime(text, format)`.
///
/// # Errors
/// The message of Python's `ValueError`, word for word.
///
/// # Panics
/// Never for the formats this crate's users pass; a bad directive is an error.
pub fn strptime(text: &str, format: &str) -> Result<PyDateTime, String> {
    static CACHE: LazyLock<Mutex<HashMap<String, Compiled>>> = LazyLock::new(Mutex::default);
    let (re, fields) = {
        let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if !cache.contains_key(format) {
            let compiled = compile(format)?;
            cache.insert(format.to_owned(), compiled);
        }
        cache[format].clone()
    };
    let Some(m) = re.captures(text) else {
        return Err(format!(
            "time data {} does not match format {}",
            py_repr(text),
            py_repr(format)
        ));
    };
    let end = m.get(0).map_or(0, |g| g.end());
    if end != text.len() {
        return Err(format!("unconverted data remains: {}", &text[end..]));
    }
    let mut out = PyDateTime {
        year: 1900,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };
    // `%I` reads `%p` wherever it stands; a later `%H` or `%I` wins, as in `_strptime`.
    let pm = fields
        .iter()
        .position(|d| *d == 'p')
        .is_some_and(|i| lower(&m[i + 1]) == "pm");
    let number = |s: &str| py_int(s.trim_start()).unwrap_or(0);
    for (i, d) in fields.iter().enumerate() {
        let value = &m[i + 1];
        match d {
            'Y' => out.year = i32::try_from(number(value)).unwrap_or(0),
            'y' => {
                let y = i32::try_from(number(value)).unwrap_or(0);
                out.year = if y <= 68 { 2000 + y } else { 1900 + y };
            }
            'm' => out.month = small(number(value)),
            'd' => out.day = small(number(value)),
            'H' => out.hour = small(number(value)),
            'I' => {
                out.hour = match (pm, small(number(value))) {
                    (false, 12) => 0,
                    (true, h) if h != 12 => h + 12,
                    (_, h) => h,
                };
            }
            'M' => out.minute = small(number(value)),
            'S' => out.second = small(number(value)),
            'b' | 'B' => {
                // `IGNORECASE` lets `ſ` stand for `s`; its lower case is still `ſ`, no month.
                let word = lower(value);
                let found = MONTHS.iter().position(|name| {
                    if *d == 'b' {
                        name[..3] == word
                    } else {
                        *name == word
                    }
                });
                let Some(at) = found else {
                    return Err(format!("{} is not in list", py_repr(&word)));
                };
                out.month = small(i128::try_from(at + 1).unwrap_or(1));
            }
            _ => {}
        }
    }
    if out.year == 0 {
        return Err("year 0 is out of range".into());
    }
    if out.day > days_in_month(out.year, out.month) {
        return Err("day is out of range for month".into());
    }
    if out.second > 59 {
        return Err("second must be in 0..59".into());
    }
    Ok(out)
}

fn small(n: i128) -> u8 {
    u8::try_from(n).unwrap_or(u8::MAX)
}

/// Python's `datetime.strptime(text, "%d-%b-%Y")` as (year, month, day).
///
/// # Errors
/// The message of Python's `ValueError`, word for word.
pub fn strptime_d_b_y(text: &str) -> Result<(i32, u8, u8), String> {
    strptime(text, "%d-%b-%Y").map(|t| (t.year, t.month, t.day))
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
    fn hours_in_format_order_as_python() {
        // `datetime.strptime(text, format).hour` in Python 3.13.
        for (text, format, hour) in [
            ("12 13", "%I %H", 13),
            ("13 12", "%H %I", 0),
            ("pm 12 3", "%p %H %I", 15),
            ("3 pm", "%I %p", 15),
            ("12 am", "%I %p", 0),
        ] {
            assert_eq!(
                strptime(text, format).map(|t| t.hour),
                Ok(hour),
                "{text} {format}"
            );
        }
    }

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
        let t = strptime("2024-1-5   7:08:09", "%Y-%m-%d %H:%M:%S").expect("valid");
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute, t.second),
            (2024, 1, 5, 7, 8, 9)
        );
        assert_eq!(
            strptime("2024-01-05 10:00:61", "%Y-%m-%d %H:%M:%S").unwrap_err(),
            "second must be in 0..59"
        );
        assert_eq!(strptime("05-Jan-69", "%d-%b-%y").expect("valid").year, 1969);
        assert_eq!(strptime("05-Jan-68", "%d-%b-%y").expect("valid").year, 2068);
        assert_eq!(strptime("MARCH", "%B").expect("valid").month, 3);
        assert_eq!(
            strptime("11 JUN 2026 12:23 AM", "%d %b %Y %I:%M %p")
                .expect("valid")
                .hour,
            0
        );
        assert_eq!(
            strptime("11 JUN 2026 12:23 PM", "%d %b %Y %I:%M %p")
                .expect("valid")
                .hour,
            12
        );
        assert_eq!(
            strptime("11 JUN 2026 01:23 PM", "%d %b %Y %I:%M %p")
                .expect("valid")
                .hour,
            13
        );
    }
}
