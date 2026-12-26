//! Python `str` patterns in Rust's regex dialect.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;

use crate::{digit_class, unassigned_ranges};

/// Python's `\w`: a letter, a number or `_` that Python 3.13 (Unicode 15.1) knows.
static WORD: LazyLock<String> = LazyLock::new(|| {
    let mut out = String::from(r"[\p{L}\p{N}_]--[");
    for (start, end) in unassigned_ranges() {
        let _ = write!(out, r"\x{{{start:X}}}-\x{{{end:X}}}");
    }
    out.push(']');
    out
});

const SPACE: &str = r"\s\x1C-\x1F";

/// A Python `str` pattern in Rust's dialect: `\d`, `\s` and `\w` (and `\D`, `\S`, `\W`) as
/// Python 3.13 reads them (Unicode 15.1, and `\s` takes 0x1C to 0x1F), `$` also before a
/// final newline unless the pattern starts with a flag group that sets `m`, and `&&`, `~~`
/// and `--` in a class as plain characters. Lookaround and backreferences, which Rust lacks,
/// are not translated: a pattern with them fails to compile.
pub fn translate(pattern: &str) -> String {
    let multiline = pattern
        .strip_prefix("(?")
        .and_then(|rest| rest.split_once(')'))
        .is_some_and(|(flags, _)| flags.chars().all(char::is_alphabetic) && flags.contains('m'));
    let mut out = String::with_capacity(pattern.len() * 2);
    let mut in_class = false;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('d') => out.push_str(&digit_class()),
                Some('D') => {
                    let _ = write!(out, "[^{}]", digit_class());
                }
                Some('s') => {
                    let _ = write!(out, "[{SPACE}]");
                }
                Some('S') => {
                    let _ = write!(out, "[^{SPACE}]");
                }
                Some('w') => {
                    let _ = write!(out, "[{}]", *WORD);
                }
                Some('W') => {
                    let _ = write!(out, "[^{}]", *WORD);
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '[' if !in_class => {
                in_class = true;
                out.push('[');
                // A `]` right after `[` or `[^` is a literal one.
                if chars.peek() == Some(&'^') {
                    out.push('^');
                    chars.next();
                }
                if chars.peek() == Some(&']') {
                    out.push_str(r"\]");
                    chars.next();
                }
            }
            '[' => out.push_str(r"\["),
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            '$' if !in_class && !multiline => out.push_str(r"(?:\n?\z)"),
            '&' | '~' | '-' if in_class && chars.peek() == Some(&c) => {
                // Rust reads `&&`, `~~` and `--` in a class as set operations.
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// A regex from a fixed Python pattern for a `str`, read as [`translate`] says.
///
/// # Panics
/// When the pattern is not valid; the patterns passed here are fixed in the code.
pub fn py_regex(pattern: &str) -> Regex {
    Regex::new(&translate(pattern)).expect("fixed pattern")
}

/// [`py_regex`], compiled once per pattern for the life of the program. For patterns the
/// code builds from a fixed list (a label and what follows it), never from input.
///
/// # Panics
/// When the pattern is not valid.
pub fn py_regex_cached(pattern: &str) -> Regex {
    static CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache
        .entry(pattern.to_owned())
        .or_insert_with(|| py_regex(pattern))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_and_anchors_as_python() {
        let r = py_regex(r"^\d+\s\w+$");
        assert!(r.is_match("٣٤\u{1c}ab\n"));
        assert!(!r.is_match("34 a\u{93f}"));
        let m = py_regex(r"(?m)^a$");
        assert_eq!(m.find_iter("a\nb\na").count(), 2);
        assert!(py_regex(r"\A[\d,]+\z").is_match("1,٢"));
        assert!(py_regex(r"\A\D\S\W\z").is_match("a!-"));
        assert!(py_regex(r"\A[a--b]+\z").is_match("a--b"));
    }
}
