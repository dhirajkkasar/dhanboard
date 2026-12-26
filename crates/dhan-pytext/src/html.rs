//! The text `BeautifulSoup(page, "html.parser").get_text()` gives, read in one pass, so a
//! hostile page costs linear time.

#[path = "html_table.rs"]
mod table;

use table::{NAMED, WINDOWS_1252};

fn named(name: &str) -> Option<&'static str> {
    NAMED
        .binary_search_by(|(k, _)| (*k).cmp(name))
        .ok()
        .map(|i| NAMED[i].1)
}

/// A numeric reference's text, as bs4's `UnicodeDammit.numeric_character_reference` gives it.
fn numeric(num: u64) -> String {
    let Ok(n) = u32::try_from(num) else {
        return "\u{FFFD}".into();
    };
    if let Some((_, s)) = WINDOWS_1252.iter().find(|(k, _)| *k == n) {
        return (*s).to_owned();
    }
    char::from_u32(n)
        .filter(|_| n != 0)
        .map_or_else(|| "\u{FFFD}".into(), String::from)
}

fn number(digits: &str, radix: u32) -> u64 {
    digits.chars().fold(0u64, |n, c| {
        n.saturating_mul(u64::from(radix))
            .saturating_add(u64::from(c.to_digit(radix).unwrap_or(0)))
    })
}

/// The reference at the start of `s` (which starts just after `&`), as `html.parser` and
/// bs4 read it: what it reads as and how many bytes it took, or `None` for a plain `&`.
/// A run of text ends at a `<` or at the page's end, and either ends a reference.
fn reference(s: &str) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if bytes.first() == Some(&b'#') {
        let hex = matches!(bytes.get(1), Some(b'x' | b'X'));
        let start = if hex { 2 } else { 1 };
        let radix = if hex { 16 } else { 10 };
        let digits = bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit() || (hex && b.is_ascii_hexdigit()))
            .count();
        if digits == 0 {
            return None;
        }
        let end = start + digits;
        // The digits run to a character that is not a hex digit, a `<` or the page's end.
        if bytes.get(end).is_some_and(u8::is_ascii_hexdigit) {
            return None;
        }
        let used = if bytes.get(end) == Some(&b';') {
            end + 1
        } else {
            end
        };
        return Some((numeric(number(&s[start..end], radix)), used));
    }
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    let end = bytes
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        .count();
    // The name runs to the first character that is not part of one; a `;` is taken with it.
    let name = &s[..end];
    let used = if bytes.get(end) == Some(&b';') {
        end + 1
    } else {
        end
    };
    Some((
        named(name).map_or_else(|| format!("&{name}"), str::to_owned),
        used,
    ))
}

/// Reads the references in a run of a page's text, as bs4's `html.parser` builder does.
fn read_references(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        match reference(rest) {
            Some((text, used)) => {
                out.push_str(&text);
                rest = &rest[used..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// Where the tag that opens at `s[0] == '<'` ends (just past its `>`), stepping over quoted
/// attribute values; the end of the page if it never closes.
fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, b) in s.bytes().enumerate().skip(1) {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

/// Where an element whose content html.parser does not parse ends: where its content
/// stops, and where its closing tag ends. Without a closing tag it runs to the page's end.
fn raw_element(s: &str, name: &str) -> (usize, usize) {
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(i) = s[from..].find("</") {
        let at = from + i;
        let after = at + 2 + name.len();
        let closes = bytes
            .get(at + 2..after)
            .is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
            && matches!(
                bytes.get(after),
                Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
            );
        if closes {
            return (at, at + tag_end(&s[at..]));
        }
        from = at + 2;
    }
    (s.len(), s.len())
}

/// How html.parser and bs4 treat an element's content.
enum Content {
    Parsed,
    /// Script and style: not text. A template's strings are left out too.
    Hidden,
    /// Read as it stands.
    Raw,
    /// Text with references read, but no tags.
    Escapable,
}

fn content_of(name: &str) -> Content {
    match name {
        "script" | "style" | "template" => Content::Hidden,
        "xmp" | "iframe" | "noembed" | "noframes" | "plaintext" => Content::Raw,
        "textarea" | "title" => Content::Escapable,
        _ => Content::Parsed,
    }
}

/// The text of a page as `BeautifulSoup(page, "html.parser").get_text()` gives it: tags,
/// comments, declarations and the content of scripts, styles and templates left out,
/// references read. A `<` that starts no tag is text.
pub fn page_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut text = String::new();
    // Inside `pre` or `textarea`, whose whitespace bs4 keeps as it is.
    let mut keep_space = 0usize;
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        text.push_str(&rest[..i]);
        rest = &rest[i..];
        let b = rest.as_bytes();
        let next = b.get(1).copied();
        let is_tag = rest.starts_with("<!--")
            || matches!(next, Some(b'!' | b'?'))
            || (next == Some(b'/') && b.len() > 2)
            || next.is_some_and(|c| c.is_ascii_alphabetic());
        if !is_tag {
            text.push('<');
            rest = &rest[1..];
            continue;
        }
        flush(&mut out, &text, keep_space > 0);
        text.clear();
        if rest.starts_with("<!--") {
            rest = rest[4..].find("-->").map_or("", |j| &rest[4 + j + 3..]);
            continue;
        }
        // A CDATA section is text, read as it stands.
        if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let (data, after) = body
                .find("]]>")
                .map_or((body, ""), |j| (&body[..j], &body[j + 3..]));
            push_text(&mut out, data, keep_space > 0);
            rest = after;
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[..end];
        rest = &rest[end..];
        // A declaration, or `</` and no name: a bogus comment to html.parser.
        if matches!(next, Some(b'!' | b'?')) || (next == Some(b'/') && !b[2].is_ascii_alphabetic())
        {
            continue;
        }
        let closing = next == Some(b'/');
        let from = if closing { 2 } else { 1 };
        let name: String = tag[from..]
            .bytes()
            .take_while(|c| !matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>'))
            .map(|c| char::from(c.to_ascii_lowercase()))
            .collect();
        let self_closing = tag.ends_with("/>");
        if matches!(name.as_str(), "pre" | "textarea") && !self_closing {
            keep_space = if closing {
                keep_space.saturating_sub(1)
            } else {
                keep_space + 1
            };
        }
        if closing || self_closing {
            continue;
        }
        let kind = content_of(&name);
        if matches!(kind, Content::Parsed) {
            continue;
        }
        let (stop, after) = if name == "plaintext" {
            (rest.len(), rest.len())
        } else {
            raw_element(rest, &name)
        };
        let content = &rest[..stop];
        rest = &rest[after..];
        match kind {
            Content::Raw => push_text(&mut out, content, keep_space > 0),
            Content::Escapable => push_text(&mut out, &read_references(content), keep_space > 0),
            Content::Hidden | Content::Parsed => {}
        }
        if name == "textarea" {
            keep_space = keep_space.saturating_sub(1);
        }
    }
    text.push_str(rest);
    flush(&mut out, &text, keep_space > 0);
    out
}

/// Adds a run of text as bs4 keeps it: one made only of ASCII spaces becomes a single
/// space, or a newline if it holds one, outside `pre` and `textarea`.
fn flush(out: &mut String, text: &str, keep_space: bool) {
    if text.is_empty() {
        return;
    }
    push_text(out, &read_references(text), keep_space);
}

fn push_text(out: &mut String, read: &str, keep_space: bool) {
    if read.is_empty() {
        return;
    }
    if !keep_space
        && read
            .chars()
            .all(|c| matches!(c, ' ' | '\n' | '\t' | '\x0c' | '\r'))
    {
        out.push(if read.contains('\n') { '\n' } else { ' ' });
    } else {
        out.push_str(read);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_text_keeps_only_text() {
        for (raw, want) in [
            (
                "<p>a&amp;b</p><style>x{}</style><!-- c -->d&#x20b9;",
                "a&bd₹",
            ),
            ("<script>var x=\"</style>\"; 1</script>2", "2"),
            ("<script>x 3", ""),
            ("<template><b>1</b></template>2", "2"),
            ("<td>1g<22K</td>", "1g<22K"),
            ("<a title=\"a>b\">c</a>", "c"),
            ("<SCRIPT>1</SCRIPT >2<br/>3", "23"),
            ("<!doctype html>a<?x?>b", "ab"),
        ] {
            assert_eq!(page_text(raw), want, "{raw}");
        }
        // Linear in a hostile page.
        let page = "<script><!---->".repeat(50_000);
        let start = std::time::Instant::now();
        assert_eq!(page_text(&page), "");
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn matches_recorded_python() {
        let text = include_str!("../../../tools/parity/reference/html/cases.jsonl");
        let mut checked = 0;
        for line in text.lines() {
            let v: serde_json::Value = serde_json::from_str(line).expect("case");
            let page = v["html"].as_str().expect("html");
            assert_eq!(
                page_text(page),
                v["text"].as_str().expect("text"),
                "{page:?}"
            );
            checked += 1;
        }
        assert_eq!(checked, 1500);
    }
}
