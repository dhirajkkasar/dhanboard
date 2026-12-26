//! Python's formatting of figures in messages.

pub(crate) use dhan_pytext::{py_float, py_g, py_repr, py_str, py_zfill, thousands};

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
