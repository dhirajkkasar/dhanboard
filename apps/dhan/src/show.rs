//! Numbers as the Python command line printed them.

pub(crate) use dhan_pytext::{py_float_str, py_g, thousands, thousands_2};

/// Python's `f"{x:.2f}"`.
pub(crate) fn two(x: f64) -> String {
    format!("{x:.2}")
}

/// Python's `f"{text:<width}"` (and `:>` with `right`), counting characters.
pub(crate) fn pad(text: &str, width: usize) -> String {
    format!("{text:<width$}")
}

pub(crate) fn pad_right(text: &str, width: usize) -> String {
    format!("{text:>width$}")
}

/// The first `n` characters, as Python's `text[:n]`.
pub(crate) fn cut(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}
