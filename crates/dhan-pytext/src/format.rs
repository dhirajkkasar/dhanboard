//! Python's number parsing and formats, and `repr` of a string.

use std::fmt::Write as _;

/// A float as Python's `str()`/`repr()` writes it, for IDs and messages that must match the
/// Python app character for character: `10.0`, `1e+16`, `1e-05`, `0.30000000000000004`,
/// `nan`, `inf`.
///
/// Python prints the shortest digits that read back to the same float, in fixed notation
/// when the decimal exponent is from -4 to 15, and in scientific notation otherwise, with at
/// least two exponent digits. Rust's `{:e}` gives the same shortest digits.
pub fn py_float_str(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    // Rust's shortest digits; where two are as short and as near, Python takes the even
    // one, which exact rounding to the same number of digits gives.
    let shortest = format!("{:e}", x.abs()); // e.g. "1.5e-7", "1e16"
    let places = shortest.split_once('e').map_or(0, |(m, _)| {
        m.chars()
            .filter(char::is_ascii_digit)
            .count()
            .saturating_sub(1)
    });
    let even = format!("{:.*e}", places, x.abs());
    let sci = if even.parse::<f64>().ok() == Some(x.abs()) {
        even
    } else {
        shortest
    };
    let (mantissa, exp) = sci.split_once('e').expect("{:e} always has an exponent");
    let exp: i32 = exp.parse().expect("{:e} exponent is an integer");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if x < 0.0 { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let point = exp + 1; // digits before the decimal point
        let body = if point <= 0 {
            format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
        } else {
            let point = point.unsigned_abs() as usize;
            if digits.len() > point {
                format!("{}.{}", &digits[..point], &digits[point..])
            } else {
                format!("{digits}{}.0", "0".repeat(point - digits.len()))
            }
        };
        format!("{sign}{body}")
    } else {
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{mantissa}e{exp_sign}{:02}", exp.unsigned_abs())
    }
}

/// Python's `str(round(x))`: the nearest whole number, ties to even, written out in full.
///
/// # Errors
/// Python's message for an infinity or a NaN.
pub fn round_to_int(x: f64) -> Result<String, String> {
    if x.is_nan() {
        return Err("cannot convert float NaN to integer".into());
    }
    if x.is_infinite() {
        return Err("cannot convert float infinity to integer".into());
    }
    let r = x.round_ties_even();
    if r.abs() < 1e38 {
        #[allow(clippy::cast_possible_truncation)] // below 2^127 and whole
        let n = r as i128;
        return Ok(n.to_string());
    }
    // A float this large is a whole number: its 53-bit mantissa times a power of two.
    let bits = r.abs().to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0) - 1075;
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    // Base 1e9 digits, least significant first.
    let mut limbs: Vec<u64> = vec![
        mantissa % 1_000_000_000,
        mantissa / 1_000_000_000 % 1_000_000_000,
        mantissa / 1_000_000_000_000_000_000,
    ];
    for _ in 0..exponent {
        let mut carry = 0;
        for limb in &mut limbs {
            let v = *limb * 2 + carry;
            *limb = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        if carry > 0 {
            limbs.push(carry);
        }
    }
    while limbs.len() > 1 && limbs.last() == Some(&0) {
        limbs.pop();
    }
    let mut out = String::from(if r < 0.0 { "-" } else { "" });
    let mut iter = limbs.iter().rev();
    if let Some(top) = iter.next() {
        let _ = write!(out, "{top}");
    }
    for limb in iter {
        let _ = write!(out, "{limb:09}");
    }
    Ok(out)
}

/// Python's `f"{v:,.2f}"`: two decimals, commas between thousands.
pub fn thousands_2(v: f64) -> String {
    if !v.is_finite() {
        return thousands(v);
    }
    let plain = format!("{v:.2}");
    let (whole, cents) = plain.split_once('.').unwrap_or((&plain, "00"));
    let whole: f64 = whole.parse().unwrap_or(0.0);
    let sign = if plain.starts_with('-') && !thousands(whole).starts_with('-') {
        "-"
    } else {
        ""
    };
    format!("{sign}{}.{cents}", thousands(whole))
}

/// Python's `f"{v:,.0f}"`: whole number, ties to even, commas between thousands.
pub fn thousands(v: f64) -> String {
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

/// Python's `repr()` of a string, for messages that quote what was typed: single quotes
/// unless the text holds one and no double quote; backslash escapes for quotes, backslash,
/// tab, newline and return; `\xhh`, `\uhhhh` or `\Uhhhhhhhh` for characters Python does not
/// print (control and format characters, and separators other than the space).
pub fn py_repr(s: &str) -> String {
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
    crate::is_printable(c)
}

/// Python's `format(x, "g")`: six significant digits, trailing zeros dropped, exponent form
/// below 1e-4 and from 1e6.
pub fn py_g(x: f64) -> String {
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
pub fn py_float(text: &str) -> Option<f64> {
    let t = text.trim_matches(char::is_whitespace);
    let mut ascii = String::with_capacity(t.len());
    let mut prev_digit = false;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            let next_digit = chars.peek().is_some_and(|n| crate::decimal(*n).is_some());
            if !(prev_digit && next_digit) {
                return None;
            }
            prev_digit = false;
            continue;
        }
        let digit = crate::decimal(c);
        match digit {
            Some(d) => ascii.push(char::from_digit(d, 10)?),
            None if c.is_ascii() => ascii.push(c),
            None => return None,
        }
        prev_digit = digit.is_some();
    }
    let body = ascii.trim_start_matches(['+', '-']);
    let named = ["inf", "infinity", "nan"]
        .iter()
        .any(|n| body.eq_ignore_ascii_case(n));
    if named
        || body
            .bytes()
            .all(|b| b.is_ascii_digit() || b"eE.+-".contains(&b))
    {
        ascii.parse().ok()
    } else {
        None
    }
}

/// Python's `float(text)`, with the message of its `ValueError` where it raises.
///
/// # Errors
/// `could not convert string to float: '...'`, as Python words it.
pub fn float_or_error(text: &str) -> Result<f64, String> {
    py_float(text).ok_or_else(|| format!("could not convert string to float: {}", py_repr(text)))
}

/// Python's `str.zfill(width)`: zeros after any sign, up to `width` characters.
pub fn py_zfill(s: &str, width: usize) -> String {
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

    #[test]
    fn round_to_int_as_python() {
        assert_eq!(round_to_int(2.5).as_deref(), Ok("2"));
        assert_eq!(round_to_int(-3.5).as_deref(), Ok("-4"));
        assert_eq!(round_to_int(1e22).as_deref(), Ok("10000000000000000000000"));
        assert_eq!(
            round_to_int(1e300).expect("finite"),
            "1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447864043704443832883878176942523235360430575644792184786706982848387200926575803737830233794788090059368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459400540160"
        );
        assert_eq!(
            round_to_int(f64::INFINITY).unwrap_err(),
            "cannot convert float infinity to integer"
        );
        assert_eq!(
            round_to_int(f64::NAN).unwrap_err(),
            "cannot convert float NaN to integer"
        );
    }
}
