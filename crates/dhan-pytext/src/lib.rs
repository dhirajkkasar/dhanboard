//! Python's text rules where results depend on them: what counts as whitespace (`str.split`,
//! `str.strip`, `\s`), as a word character (`\w`), how `re.IGNORECASE` compares letters,
//! what `int()` and `float()` accept, and how `repr` and number formats print.
//! Searches here are linear in the text, unlike a regex restarted after every near-match.
//!
//! The importers read statements and the ITR reads its inputs by these rules, so both give
//! the same answers as the Python app did.

use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::Regex;

mod difflib;
mod format;
mod html;
mod json;
mod pattern;
mod text;
mod time;
#[rustfmt::skip]
mod tables;

pub use difflib::sequence_ratio;
pub use format::{
    float_or_error, py_float, py_float_str, py_g, py_repr, py_zfill, round_to_int, thousands,
    thousands_2,
};
pub use html::page_text;
pub use json::{py_json_dumps, py_json_dumps_indent, py_str, py_value_repr};
pub use pattern::{
    py_regex, py_regex_cached, py_sub_words, py_sub_words_expand, py_word_view, translate,
};
pub use text::{decode_utf8_sig, decode_utf8_sig_lossy, title};
pub use time::{PyDateTime, strptime, strptime_d_b_y};

use crate::tables::{DIGIT, NOT_PRINTABLE, UNASSIGNED};

fn in_table(table: &[(u32, u32)], c: char) -> bool {
    let cp = u32::from(c);
    table
        .partition_point(|r| r.0 <= cp)
        .checked_sub(1)
        .is_some_and(|i| cp <= table[i].1)
}

/// Whether Python 3.13 (Unicode 15.1) knows the character. Rust follows a newer Unicode,
/// where some of the rest are letters, digits or cased; Python treats them as none of these.
pub fn py_knows(c: char) -> bool {
    !in_table(&UNASSIGNED, c)
}

/// The code points Python 3.13 (Unicode 15.1) does not know, as inclusive ranges in order.
pub fn unassigned_ranges() -> &'static [(u32, u32)] {
    &UNASSIGNED
}

/// Python's `str.isdigit()` for one character: decimal digits, and superscripts and the like
/// that `int()` still refuses.
pub fn is_digit(c: char) -> bool {
    in_table(&DIGIT, c)
}

/// Python's `str.isprintable()` for one character: what `repr` leaves unescaped.
pub fn is_printable(c: char) -> bool {
    !in_table(&NOT_PRINTABLE, c)
}

/// Python's `str.lower()`: Rust's, except that characters Python does not know stay as
/// they are.
pub fn lower(s: &str) -> String {
    if s.chars().all(py_knows) {
        return s.to_lowercase();
    }
    let mut out = String::with_capacity(s.len());
    let mut start = 0;
    for (at, c) in s.char_indices().filter(|(_, c)| !py_knows(*c)) {
        out.push_str(&s[start..at].to_lowercase());
        out.push(c);
        start = at + c.len_utf8();
    }
    out.push_str(&s[start..].to_lowercase());
    out
}

/// Python's `str.upper()`: Rust's, except where Rust's newer Unicode maps a character, or
/// to a character, that Python does not know; it then stays as it is.
pub fn upper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let up = c.to_uppercase();
        if py_knows(c) && up.clone().all(py_knows) {
            out.extend(up);
        } else {
            out.push(c);
        }
    }
    out
}

/// Python's `str.isspace()`: Unicode whitespace plus the four ASCII separators 0x1C to 0x1F.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `str.strip()`.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// Python's `str.splitlines()`: lines end at `\n`, `\r`, `\r\n`, `\v`, `\f`, 0x1C to
/// 0x1E, 0x85 and the line and paragraph separators; a final line break ends no extra line.
pub fn splitlines(s: &str) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let Some((at, c)) = rest.char_indices().find(|(_, c)| {
            matches!(
                c,
                '\n' | '\r'
                    | '\x0b'
                    | '\x0c'
                    | '\x1c'
                    | '\x1d'
                    | '\x1e'
                    | '\u{85}'
                    | '\u{2028}'
                    | '\u{2029}'
            )
        }) else {
            return Some(std::mem::take(&mut rest));
        };
        let line = &rest[..at];
        let mut end = at + c.len_utf8();
        if c == '\r' && rest[end..].starts_with('\n') {
            end += 1;
        }
        rest = &rest[end..];
        Some(line)
    })
}

/// Python's `str.split()` with no argument.
pub fn split(s: &str) -> impl Iterator<Item = &str> {
    s.split(is_space).filter(|w| !w.is_empty())
}

static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_]$").expect("fixed pattern"));

/// Python's `\w` in a `str` pattern: a letter, a number or `_`. (Rust's `is_alphanumeric`
/// also counts vowel signs and other marks, which Python does not.)
pub fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    if !py_knows(c) {
        return false;
    }
    let mut buf = [0; 4];
    WORD.is_match(c.encode_utf8(&mut buf))
}

/// Letters `re.IGNORECASE` treats as one beyond plain lower case (Python's
/// `sre_compile._equivalences`).
const EQUIVALENT: &[&[char]] = &[
    &['i', 'ı'],
    &['s', 'ſ'],
    &['µ', 'μ'],
    &['\u{345}', 'ι', 'ι'],
    &['ΐ', 'ΐ'],
    &['ΰ', 'ΰ'],
    &['β', 'ϐ'],
    &['ε', 'ϵ'],
    &['θ', 'ϑ'],
    &['κ', 'ϰ'],
    &['π', 'ϖ'],
    &['ρ', 'ϱ'],
    &['ς', 'σ'],
    &['φ', 'ϕ'],
    &['ṡ', 'ẛ'],
    &['ﬅ', 'ﬆ'],
];

/// One letter as `re.IGNORECASE` compares it: its simple lower case (one letter, so `İ` is
/// `i`), then the first of its equivalents.
pub fn fold(c: char) -> char {
    if !py_knows(c) {
        return c;
    }
    let lower = if c == 'İ' {
        'i'
    } else {
        let mut l = c.to_lowercase();
        match (l.next(), l.next()) {
            (Some(one), None) => one,
            _ => c,
        }
    };
    EQUIVALENT
        .iter()
        .find(|set| set.contains(&lower))
        .map_or(lower, |set| set[0])
}

/// Every start (in chars) where `needle` occurs in `hay`, overlapping ones included, by the
/// Knuth-Morris-Pratt method: linear in both lengths.
pub fn occurrences(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() {
        return (0..=hay.len()).collect();
    }
    let mut fail = vec![0usize; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[i] != needle[k] {
            k = fail[k - 1];
        }
        if needle[i] == needle[k] {
            k += 1;
        }
        fail[i] = k;
    }
    let mut out = Vec::new();
    k = 0;
    for (i, c) in hay.iter().enumerate() {
        while k > 0 && *c != needle[k] {
            k = fail[k - 1];
        }
        if *c == needle[k] {
            k += 1;
        }
        if k == needle.len() {
            out.push(i + 1 - k);
            k = fail[k - 1];
        }
    }
    out
}

/// Text prepared once for case-insensitive word searches.
#[derive(Clone, Debug)]
pub struct Folded {
    original: Vec<char>,
    folded: Vec<char>,
}

impl Folded {
    pub fn new(text: &str) -> Folded {
        let original: Vec<char> = text.chars().collect();
        let folded = original.iter().map(|&c| fold(c)).collect();
        Folded { original, folded }
    }

    /// Python's `re.search(rf"(?<!\w){re.escape(word)}(?!\w)", text, re.I) is not None`.
    pub fn has_word(&self, word: &[char]) -> bool {
        occurrences(&self.folded, word).into_iter().any(|start| {
            let before = start.checked_sub(1).map(|i| self.original[i]);
            let after = self.original.get(start + word.len()).copied();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
    }
}

/// A word folded for [`Folded::has_word`].
pub fn fold_word(word: &str) -> Vec<char> {
    word.chars().map(fold).collect()
}

/// Python's `re.sub(pattern, replacement, text, flags=re.I)` for a plain-letter `pattern`:
/// every non-overlapping match, left to right.
pub fn replace_ci(text: &str, pattern: &str, replacement: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<char> = chars.iter().map(|&c| fold(c)).collect();
    let pat = fold_word(pattern);
    let mut out = String::with_capacity(text.len());
    let mut next = 0;
    for start in occurrences(&folded, &pat) {
        if start < next {
            continue;
        }
        out.extend(&chars[next..start]);
        out.push_str(replacement);
        next = start + pat.len();
    }
    out.extend(&chars[next..]);
    out
}

/// The first code point (the zero) of every run of ten decimal digits in Unicode 15.1, as
/// Python 3.13 knows them.
const DIGIT_ZEROS: [u32; 68] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
    0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60, 0x16AC0,
    0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950,
    0x1FBF0,
];

/// Python's `\d` in a `str` pattern, as a regex class: the decimal digits of Unicode 15.1.
pub fn digit_class() -> String {
    let mut out = String::from("[");
    for z in DIGIT_ZEROS {
        let _ = write!(out, "\\x{{{z:X}}}-\\x{{{:X}}}", z + 9);
    }
    out.push(']');
    out
}

/// The value of a decimal digit of any script, as Python's `unicodedata.decimal`.
pub fn decimal(c: char) -> Option<u32> {
    let cp = u32::from(c);
    let at = DIGIT_ZEROS.partition_point(|z| *z <= cp).checked_sub(1)?;
    let value = cp - DIGIT_ZEROS[at];
    (value < 10).then_some(value)
}

/// Python's `int(text)` for a base-10 integer: whitespace around it, an optional sign,
/// decimal digits of any script, single underscores between digits. `None` where Python
/// raises (and for values beyond `i128`).
pub fn py_int(text: &str) -> Option<i128> {
    // `int()` strips Unicode whitespace only; unlike `str.strip`, not 0x1C to 0x1F.
    let t = text.trim_matches(char::is_whitespace);
    let (negative, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let mut value: i128 = 0;
    let mut last_was_digit = false;
    for c in digits.chars() {
        if c == '_' && last_was_digit {
            last_was_digit = false;
            continue;
        }
        let d = decimal(c)?;
        value = value.checked_mul(10)?.checked_add(i128::from(d))?;
        last_was_digit = true;
    }
    if !last_was_digit {
        return None;
    }
    Some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_and_words_as_python() {
        assert_eq!(
            split("Lake\x1cView  flat").collect::<Vec<_>>(),
            ["Lake", "View", "flat"]
        );
        assert_eq!(strip("\x1f a \u{a0}"), "a");
        assert!(
            is_word('_') && is_word('क') && is_word('٣') && !is_word('\u{93f}') && !is_word('Ⓐ')
        );
    }

    #[test]
    fn lines_as_python() {
        let lines = |s| splitlines(s).collect::<Vec<_>>();
        assert_eq!(lines("a\r\nb\x0cc\x1fd\u{2028}"), ["a", "b", "c\x1fd"]);
        assert_eq!(lines("a\n\nb\n"), ["a", "", "b"]);
        assert_eq!(lines(""), Vec::<&str>::new());
        assert_eq!(lines("\r\r\n"), ["", ""]);
        assert_eq!(lines("é\u{2029}x"), ["é", "x"]);
    }

    #[test]
    fn int_as_python() {
        assert_eq!(py_int(" 29 "), Some(29));
        assert_eq!(py_int("٢٩"), Some(29));
        assert_eq!(py_int("２０２６"), Some(2026));
        assert_eq!(py_int("2_026"), Some(2026));
        assert_eq!(py_int("+7"), Some(7));
        assert_eq!(py_int("1\x1c"), None);
        assert_eq!(py_int("-0"), Some(0));
        for bad in ["", "_1", "1_", "1__0", "²", "1.0", "+", " - 1", "abcd"] {
            assert_eq!(py_int(bad), None, "{bad}");
        }
        assert_eq!(decimal('𝟗'), Some(9));
        assert_eq!(decimal('/'), None);
    }

    #[test]
    fn ignorecase_as_python() {
        assert_eq!(fold('İ'), 'i');
        assert_eq!(fold('ı'), 'i');
        assert_eq!(fold('K'), 'k'); // the Kelvin sign
        assert_eq!(fold('Σ'), 'ς');
        assert_eq!(
            replace_ci(
                "State Bank of İndia, state bank of ındia",
                "state bank of india",
                "SBI"
            ),
            "SBI, SBI"
        );
    }

    #[test]
    fn overlapping_occurrences() {
        let hay: Vec<char> = "aaaa".chars().collect();
        assert_eq!(occurrences(&hay, &['a', 'a']), [0, 1, 2]);
        let t = Folded::new("aaa aa");
        assert!(t.has_word(&fold_word("aa")));
        assert!(Folded::new("SBI\u{93f}").has_word(&fold_word("SBI")));
        assert!(Folded::new("किसान").has_word(&fold_word("क"))); // a vowel sign is no \w
    }

    #[test]
    fn long_near_matches_stay_fast() {
        let text = "a".repeat(100_000);
        let word: String = "a".repeat(5_000);
        let start = std::time::Instant::now();
        assert!(!Folded::new(&text).has_word(&fold_word(&word)));
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}
