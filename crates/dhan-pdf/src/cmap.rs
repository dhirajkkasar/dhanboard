//! `CMap`s: a CID font's codes to character IDs, and a `ToUnicode` map's IDs to text, as
//! pdfminer.six's `cmapdb` reads them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::encoding::name2unicode;
use crate::ps::{Lexer, Obj};

/// How a CID font's bytes become character IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeMap {
    /// `Identity-H` or `Identity-V`: two bytes per character.
    Identity,
    /// `OneByteIdentityH` or `V`: one byte per character.
    IdentityByte,
    /// A `CMap` that is not bundled: pdfminer reads nothing through it.
    Empty,
}

impl CodeMap {
    pub(crate) fn by_name(name: &str) -> (CodeMap, bool) {
        match name {
            "Identity-H" | "DLIdent-H" => (CodeMap::Identity, false),
            "Identity-V" | "DLIdent-V" => (CodeMap::Identity, true),
            "OneByteIdentityH" => (CodeMap::IdentityByte, false),
            "OneByteIdentityV" => (CodeMap::IdentityByte, true),
            _ => (CodeMap::Empty, false),
        }
    }

    pub(crate) fn decode(self, bytes: &[u8]) -> Vec<u32> {
        match self {
            CodeMap::Identity => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u32::from(u16::from_be_bytes(*p)))
                .collect(),
            CodeMap::IdentityByte => bytes.iter().map(|b| u32::from(*b)).collect(),
            CodeMap::Empty => Vec::new(),
        }
    }
}

/// Python's `nunpack`: a big-endian number of up to eight bytes.
fn nunpack(bytes: &[u8]) -> Option<u64> {
    if bytes.len() > 8 {
        return None;
    }
    Some(bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)))
}

/// Python's `bytes.decode("UTF-16BE", "ignore")`, of at most [`MAX_CODE_TEXT`] bytes.
fn utf16be(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(MAX_CODE_TEXT)];
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_be_bytes(*p))
        .collect();
    char::decode_utf16(units).filter_map(Result::ok).collect()
}

/// The most entries one `ToUnicode` map may hold: a font has at most 65,536 glyphs.
const MAX_ENTRIES: usize = 1 << 17;

/// The most entries one map may write, counting each write.
const MAX_WRITES: usize = 1 << 22;

/// The most bytes of text one map may hold in all.
const MAX_BYTES: usize = 4 << 20;

/// The most UTF-16 bytes one code's text is read from: a ligature or a short word is a few
/// characters, and a font that maps one code to a page of text is hostile.
const MAX_CODE_TEXT: usize = 512;

/// A font's `ToUnicode` map.
#[derive(Clone, Debug, Default)]
pub(crate) struct UnicodeMap {
    map: HashMap<u32, Rc<str>>,
    writes: usize,
    bytes: usize,
}

impl UnicodeMap {
    pub(crate) fn get(&self, cid: u32) -> Option<&Rc<str>> {
        self.map.get(&cid)
    }

    fn full(&self) -> bool {
        self.writes >= MAX_WRITES || self.bytes > MAX_BYTES
    }

    fn add(&mut self, cid: u64, text: String) {
        self.writes += 1;
        if self.full() {
            return;
        }
        let Ok(cid) = u32::try_from(cid) else { return };
        if self.map.len() >= MAX_ENTRIES && !self.map.contains_key(&cid) {
            return;
        }
        // A no-break space does not replace a space already there.
        if text == "\u{a0}" && self.map.get(&cid).is_some_and(|t| &**t == " ") {
            return;
        }
        self.bytes += text.len();
        self.map.insert(cid, Rc::from(text));
    }

    fn add_obj(&mut self, cid: u64, code: &Obj) {
        let text = match code {
            Obj::Str(b) => utf16be(b),
            Obj::Name(n) => match name2unicode(&String::from_utf8_lossy(n)) {
                Some(t) => t,
                None => return,
            },
            Obj::Int(i) => match u32::try_from(*i).ok().and_then(char::from_u32) {
                Some(c) => c.to_string(),
                None => return,
            },
            _ => return,
        };
        self.add(cid, text);
    }

    /// Reads a `ToUnicode` stream.
    pub(crate) fn parse(data: &[u8]) -> UnicodeMap {
        let mut out = UnicodeMap::default();
        let mut lexer = Lexer::new(data);
        let mut stack: Vec<Obj> = Vec::new();
        let mut in_cmap = true;
        while let Some((_, obj)) = lexer.next_object() {
            let Obj::Keyword(word) = &obj else {
                stack.push(obj);
                continue;
            };
            match word.as_slice() {
                b"begincmap" => {
                    in_cmap = true;
                    stack.clear();
                }
                b"endcmap" => in_cmap = false,
                _ if !in_cmap => {}
                b"def" | b"usecmap" => {
                    let n = if word.as_slice() == b"def" { 2 } else { 1 };
                    stack.truncate(stack.len().saturating_sub(n));
                }
                b"begincodespacerange"
                | b"endcodespacerange"
                | b"begincidrange"
                | b"begincidchar"
                | b"beginbfrange"
                | b"beginbfchar"
                | b"beginnotdefrange"
                | b"endnotdefrange" => stack.clear(),
                b"endcidrange" => {
                    for triple in std::mem::take(&mut stack).as_chunks::<3>().0 {
                        out.cid_range(triple);
                    }
                }
                b"endcidchar" => {
                    for pair in std::mem::take(&mut stack).as_chunks::<2>().0 {
                        if let (Obj::Int(cid), Obj::Str(_)) = (&pair[0], &pair[1])
                            && let Ok(cid) = u64::try_from(*cid)
                        {
                            out.add_obj(cid, &pair[1]);
                        }
                    }
                }
                b"endbfrange" => {
                    for triple in std::mem::take(&mut stack).as_chunks::<3>().0 {
                        out.bf_range(triple);
                    }
                }
                b"endbfchar" => {
                    for pair in std::mem::take(&mut stack).as_chunks::<2>().0 {
                        if let (Obj::Str(cid), Obj::Str(_)) = (&pair[0], &pair[1])
                            && let Some(cid) = nunpack(cid)
                        {
                            out.add_obj(cid, &pair[1]);
                        }
                    }
                }
                _ => stack.push(obj),
            }
            if stack.len() > MAX_ENTRIES {
                stack.clear();
            }
        }
        out
    }

    fn cid_range(&mut self, triple: &[Obj]) {
        let (Obj::Str(start), Obj::Str(end), Obj::Int(cid)) = (&triple[0], &triple[1], &triple[2])
        else {
            return;
        };
        if start.len() != end.len() || start.is_empty() {
            return;
        }
        let cut = start.len().saturating_sub(4);
        if start[..cut] != end[..cut] {
            return;
        }
        let (Some(s), Some(e), Ok(cid)) = (
            nunpack(&start[cut..]),
            nunpack(&end[cut..]),
            u64::try_from(*cid),
        ) else {
            return;
        };
        if e < s {
            return;
        }
        let width = start.len() - cut;
        for i in 0..=(e - s).min(MAX_ENTRIES as u64) {
            let (Some(code_point), Some(cid)) = (s.checked_add(i), cid.checked_add(i)) else {
                return;
            };
            if self.full() {
                return;
            }
            let mut code = start[..cut].to_vec();
            code.extend_from_slice(&code_point.to_be_bytes()[8 - width..]);
            self.add_obj(cid, &Obj::Str(code));
        }
    }

    fn bf_range(&mut self, triple: &[Obj]) {
        let (Obj::Str(start), Obj::Str(end)) = (&triple[0], &triple[1]) else {
            return;
        };
        if start.len() != end.len() {
            return;
        }
        let (Some(s), Some(e)) = (nunpack(start), nunpack(end)) else {
            return;
        };
        match &triple[2] {
            Obj::Array(codes) => {
                for (i, code) in (0u64..).zip(codes.iter().take(MAX_ENTRIES)) {
                    let Some(cid) = s.checked_add(i) else { break };
                    if cid > e {
                        break;
                    }
                    self.add_obj(cid, code);
                }
            }
            Obj::Str(code) => {
                let cut = code.len().saturating_sub(4);
                let Some(base) = nunpack(&code[cut..]) else {
                    return;
                };
                if e < s {
                    return;
                }
                let width = code.len() - cut;
                for i in 0..=(e - s).min(MAX_ENTRIES as u64) {
                    let (Some(cid), Some(value)) = (s.checked_add(i), base.checked_add(i)) else {
                        return;
                    };
                    if self.full() {
                        return;
                    }
                    let mut text = code[..cut].to_vec();
                    // Python packs into four bytes and keeps the last `width`.
                    let packed = value & 0xFFFF_FFFF;
                    text.extend_from_slice(&packed.to_be_bytes()[8 - width..]);
                    self.add(cid, utf16be(&text));
                }
            }
            _ => {}
        }
    }
}

/// A `ToUnicode` given by name that maps each ID to the same code point.
pub(crate) fn identity_unicode(cid: u32) -> Option<Rc<str>> {
    char::from_u32(cid).map(|c| Rc::from(c.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_bfchar_and_bfrange() {
        let map = UnicodeMap::parse(
            b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
              1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
              2 beginbfchar <0003> <0020> <0024> <0041> endbfchar\n\
              2 beginbfrange <0010> <0012> <0030> <0020> <0021> [<0061> <0062>] endbfrange\n\
              endcmap end end",
        );
        assert_eq!(map.get(3).map(|t| &**t), Some(" "));
        assert_eq!(map.get(0x24).map(|t| &**t), Some("A"));
        assert_eq!(map.get(0x11).map(|t| &**t), Some("1"));
        assert_eq!(map.get(0x21).map(|t| &**t), Some("b"));
        assert_eq!(CodeMap::Identity.decode(&[0, 3, 0, 0x24, 7]), vec![3, 0x24]);
    }
}
