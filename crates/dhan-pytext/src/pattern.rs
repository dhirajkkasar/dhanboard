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
    let flags = pattern
        .strip_prefix("(?")
        .and_then(|rest| rest.split_once(')'))
        .map(|(flags, _)| flags)
        .filter(|flags| flags.chars().all(char::is_alphabetic))
        .unwrap_or("");
    let multiline = flags.contains('m');
    let ignore_case = flags.contains('i');
    let mut out = String::with_capacity(pattern.len() * 2);
    let mut in_class = false;
    // The class's own text, to see whether it takes an `i` (see `DOTLESS`).
    let mut class = String::new();
    // The flag group is copied as it stands, so that its `i` is not read as a letter.
    let start = if flags.is_empty() { 0 } else { flags.len() + 3 };
    out.push_str(&pattern[..start]);
    let mut chars = pattern[start..].chars().peekable();
    while let Some(c) = chars.next() {
        if in_class {
            class.push(c);
        }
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
                class.clear();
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
                if ignore_case && takes_i(&class) {
                    out.push_str(DOTLESS);
                }
                out.push(']');
            }
            'i' | 'I' | '\u{131}' | '\u{130}' if ignore_case && !in_class => {
                let _ = write!(out, "[{DOTLESS}]");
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

/// What Python's `IGNORECASE` lets an `i` stand for, beyond Rust's own case folding: the
/// dotless `ı` and the dotted `İ` (and the other way round).
const DOTLESS: &str = "iI\u{131}\u{130}";

/// Whether a class's text (without its closing `]`) holds an `i`, an `I`, `ı` or `İ`, or a
/// range that covers `i` or `I`. Escapes count as no letter.
fn takes_i(class: &str) -> bool {
    let body: Vec<char> = class.strip_suffix(']').unwrap_or(class).chars().collect();
    let mut at = 0;
    while at < body.len() {
        if body[at] == '\\' {
            at += 2;
            continue;
        }
        if at + 2 < body.len() && body[at + 1] == '-' && body[at + 2] != '\\' {
            let (from, to) = (body[at], body[at + 2]);
            if (from..=to).contains(&'i') || (from..=to).contains(&'I') {
                return true;
            }
            at += 3;
            continue;
        }
        if matches!(body[at], 'i' | 'I' | '\u{131}' | '\u{130}') {
            return true;
        }
        at += 1;
    }
    false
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

    #[test]
    fn ignore_case_takes_dotless_i_as_python() {
        // `re.fullmatch` with these patterns, from Python 3.13.
        for (pattern, text, matched) in [
            ("(?i)i", "\u{131}", true),
            ("(?i)i", "\u{130}", true),
            ("(?i)I", "\u{131}", true),
            ("(?i)\u{131}", "i", true),
            ("(?i)\u{130}", "i", true),
            ("(?i)\u{131}", "\u{130}", true),
            ("(?i)[a-z]", "\u{131}", true),
            ("(?i)[a-z]", "\u{130}", true),
            ("(?i)[^a-z]", "\u{131}", false),
            ("(?i)[h-j]", "\u{131}", true),
            ("(?i)[A-Z]", "\u{131}", true),
            ("(?i)[\u{130}]", "I", true),
            ("(?i)s", "\u{17f}", true),
            ("(?i)k", "\u{212a}", true),
            ("i", "\u{131}", false),
            ("(?i)[a-h]", "\u{131}", false),
        ] {
            let (flag, rest) = pattern
                .strip_prefix("(?i)")
                .map_or(("", pattern), |rest| ("(?i)", rest));
            let re = py_regex(&format!(r"{flag}\A(?:{rest})\z"));
            assert_eq!(re.is_match(text), matched, "{pattern} {text}");
        }
        assert!(py_regex(r"(?i)^(opening|closing) balance").is_match("Clos\u{131}ng Balance"));
    }
}
