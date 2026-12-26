//! Character codes to text for simple fonts: the four built-in encodings, a font's
//! `Differences`, and Adobe glyph names, as pdfminer.six's `encodingdb` reads them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::fontdata::{GLYPHS, MAC_ROMAN, PDF_DOC, STANDARD, WIN_ANSI};

/// A simple font's code to text.
pub(crate) type CodeMap = HashMap<u32, Rc<str>>;

/// The text an Adobe glyph name stands for: `name2unicode`.
pub(crate) fn name2unicode(name: &str) -> Option<String> {
    let name = name.split('.').next().unwrap_or("");
    let parts: Vec<&str> = name.split('_').collect();
    if parts.len() > 1 {
        return parts.into_iter().map(name2unicode).collect();
    }
    if let Ok(i) = GLYPHS.binary_search_by(|(k, _)| (*k).cmp(name)) {
        return Some(GLYPHS[i].1.to_owned());
    }
    if name.starts_with("uni") {
        // Python's `strip("uni")` takes any of u, n and i from both ends.
        let hex = name.trim_matches(|c| matches!(c, 'u' | 'n' | 'i'));
        if starts_hex(hex) && hex.len() % 4 == 0 {
            return hex
                .as_bytes()
                .chunks(4)
                .map(|c| {
                    let v = u32::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()?;
                    char::from_u32(v)
                })
                .collect();
        }
        return None;
    }
    if name.starts_with('u') {
        let hex = name.trim_matches('u');
        if starts_hex(hex) && (4..=6).contains(&hex.len()) {
            return u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .map(String::from);
        }
    }
    None
}

/// Python's `HEXADECIMAL.match(s)`: the text starts with a hex digit (and `int(_, 16)`
/// then needs all of it to be hex).
fn starts_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// A named encoding (`StandardEncoding` when the name is unknown) with `Differences` applied.
pub(crate) fn encoding(name: &str, differences: &[DiffItem]) -> CodeMap {
    let base: &[(u8, &str)] = match name {
        "MacRomanEncoding" => MAC_ROMAN,
        "WinAnsiEncoding" => WIN_ANSI,
        "PDFDocEncoding" => PDF_DOC,
        _ => STANDARD,
    };
    let mut out: CodeMap = base
        .iter()
        .map(|(k, v)| (u32::from(*k), Rc::from(*v)))
        .collect();
    let mut code: i64 = 0;
    for item in differences {
        match item {
            DiffItem::Code(c) => code = *c,
            DiffItem::Name(n) => {
                if let (Some(text), Ok(c)) = (name2unicode(n), u32::try_from(code)) {
                    out.insert(c, Rc::from(text));
                }
                code = code.saturating_add(1);
            }
        }
    }
    out
}

/// One entry of a `Differences` array.
pub(crate) enum DiffItem {
    Code(i64),
    Name(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_names_as_pdfminer() {
        assert_eq!(name2unicode("A").as_deref(), Some("A"));
        assert_eq!(name2unicode("uni20AC").as_deref(), Some("€"));
        assert_eq!(name2unicode("u1F600").as_deref(), Some("😀"));
        assert_eq!(name2unicode("f_f").as_deref(), Some("ff"));
        assert_eq!(name2unicode("a.sc").as_deref(), Some("a"));
        assert_eq!(name2unicode("nosuchglyph"), None);
        let win = encoding(
            "WinAnsiEncoding",
            &[DiffItem::Code(65), DiffItem::Name("B".into())],
        );
        assert_eq!(&*win[&65], "B");
        assert_eq!(&*win[&0x80], "€");
    }
}
