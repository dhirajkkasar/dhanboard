//! Python's formatting of figures in messages.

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
