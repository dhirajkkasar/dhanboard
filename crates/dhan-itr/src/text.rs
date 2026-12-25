//! Python's formatting of figures in messages.

use std::fmt::Write as _;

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

/// Python's `f"{v:,.0f}"`: whole number, ties to even, commas between thousands.
pub(crate) fn thousands(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let plain = format!("{v:.0}");
    let (sign, digits) = plain
        .strip_prefix('-')
        .map_or(("", plain.as_str()), |d| ("-", d));
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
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

/// Python's `repr()` of a string, for messages that quote what was typed: single quotes
/// unless the text holds one and no double quote; backslash escapes for quotes, backslash,
/// tab, newline and return; `\xhh`, `\uhhhh` or `\Uhhhhhhhh` for characters Python does not
/// print (control and format characters, and separators other than the space).
pub(crate) fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if !printable(c) => {
                let n = u32::from(c);
                if n < 0x100 {
                    let _ = write!(out, "\\x{n:02x}");
                } else if n < 0x10000 {
                    let _ = write!(out, "\\u{n:04x}");
                } else {
                    let _ = write!(out, "\\U{n:08x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Close to Python's `str.isprintable` for one character: not a control or format
/// character, and not a separator other than the space.
fn printable(c: char) -> bool {
    dhan_engine::pytext::is_printable(c)
}

/// Python's `format(x, "g")`: six significant digits, trailing zeros dropped, exponent form
/// below 1e-4 and from 1e6.
pub(crate) fn py_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s.to_owned()
        }
    };
    if (-4..6).contains(&exp) {
        let places = usize::try_from(5 - exp).unwrap_or(0);
        trim(&format!("{x:.places$}"))
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exp.abs())
    }
}

/// Python's `float(text)`: surrounding whitespace, digits of any script, single underscores
/// between digits, `inf` and `nan` in any case. `None` where Python raises.
pub(crate) fn py_float(text: &str) -> Option<f64> {
    let t = text.trim_matches(char::is_whitespace);
    let mut ascii = String::with_capacity(t.len());
    let mut prev_digit = false;
    let chars: Vec<char> = t.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            let next_digit = chars
                .get(i + 1)
                .is_some_and(|n| dhan_engine::pytext::decimal(*n).is_some());
            if !(prev_digit && next_digit) {
                return None;
            }
            prev_digit = false;
            continue;
        }
        match dhan_engine::pytext::decimal(c) {
            Some(d) => ascii.push(char::from_digit(d, 10)?),
            None if c.is_ascii() => ascii.push(c),
            None => return None,
        }
        prev_digit = dhan_engine::pytext::decimal(c).is_some();
    }
    let lower = ascii.to_ascii_lowercase();
    let body = lower.trim_start_matches(['+', '-']);
    if matches!(body, "inf" | "infinity" | "nan")
        || body
            .bytes()
            .all(|b| b.is_ascii_digit() || b"eE.+-".contains(&b))
    {
        ascii.parse().ok()
    } else {
        None
    }
}

/// Python's `str.zfill(width)`: zeros after any sign, up to `width` characters.
pub(crate) fn py_zfill(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        return s.to_owned();
    }
    let zeros = "0".repeat(width - n);
    match s.chars().next() {
        Some(sign @ ('+' | '-')) => format!("{sign}{zeros}{}", &s[1..]),
        _ => format!("{zeros}{s}"),
    }
}

#[cfg(test)]
mod py_tests {
    use super::*;

    #[test]
    fn as_python() {
        assert_eq!(
            py_repr("a\u{a0}b\u{200b}\tc\u{7f}\u{ad}\u{2028}é"),
            r"'a\xa0b\u200b\tc\x7f\xad\u2028é'"
        );
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("a\"b'c"), r#"'a"b\'c'"#);
        for (x, want) in [
            (50.0, "50"),
            (33.333333, "33.3333"),
            (1e-5, "1e-05"),
            (123456789.0, "1.23457e+08"),
            (0.0001, "0.0001"),
            (1234567.0, "1.23457e+06"),
            (-0.0, "-0"),
            (12.5, "12.5"),
            (999999.5, "1e+06"),
        ] {
            assert_eq!(py_g(x), want, "{x}");
        }
        assert_eq!(py_float(" 83.5 "), Some(83.5));
        assert_eq!(py_float("1_000"), Some(1000.0));
        assert_eq!(py_float("٣.٥"), Some(3.5));
        assert_eq!(py_float("1__0"), None);
        assert_eq!(py_float("abc"), None);
        assert!(py_float("-Infinity").is_some_and(f64::is_infinite));
        assert_eq!(py_zfill("5", 2), "05");
        assert_eq!(py_zfill("-1", 3), "-01");
        assert_eq!(py_zfill("29", 2), "29");
    }
}
