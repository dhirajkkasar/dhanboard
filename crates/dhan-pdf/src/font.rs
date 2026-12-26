//! Fonts as pdfminer.six's `pdffont` builds them: what each code says and how wide it is.

use std::collections::HashMap;
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::budget::Budget;

use crate::cmap::{CodeMap, UnicodeMap, identity_unicode};
use crate::encoding::{self, DiffItem, name2unicode};
use crate::fontdata::METRICS;
use crate::pdfobj::{self, get, int_or_zero, num, num_or_zero, resolve, stream_data};
use crate::ps::{Lexer, Obj};

/// How a font's codes become text.
enum Text {
    /// A simple font: its `ToUnicode` map first, then its encoding.
    Simple {
        unicode: Option<Rc<UnicodeMap>>,
        encoding: encoding::CodeMap,
    },
    /// A CID font: its `ToUnicode` map, a named identity map, or nothing.
    Cid { unicode: CidUnicode },
}

enum CidUnicode {
    None,
    Map(Rc<UnicodeMap>),
    Identity,
}

/// What a document's pages share: fonts and `ToUnicode` maps already built, and the
/// document's budget.
#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) budget: Budget,
    pub(crate) fonts: HashMap<FontKey, Rc<Font>>,
    maps: HashMap<ObjectId, Rc<UnicodeMap>>,
}

/// A font's identity: its object, or, for a font written inline in a resource dictionary,
/// where that dictionary sits in the loaded document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FontKey {
    Object(ObjectId),
    Inline(usize),
    /// pdfminer's `get_font(None, {})`, for a `Tf` naming no font.
    Default,
}

impl Shared {
    /// A `ToUnicode` stream's map, read once per stream object.
    fn unicode_map(&mut self, doc: &Document, entry: &Object) -> Option<Rc<UnicodeMap>> {
        let id = match entry {
            Object::Reference(id) => Some(*id),
            _ => None,
        };
        if let Some(map) = id.and_then(|id| self.maps.get(&id)) {
            return Some(map.clone());
        }
        let Object::Stream(s) = resolve(doc, entry) else {
            return None;
        };
        let map = Rc::new(UnicodeMap::parse(
            &stream_data(s, &mut self.budget).unwrap_or_default(),
        ));
        if let Some(id) = id {
            self.maps.insert(id, map.clone());
        }
        Some(map)
    }
}

/// One font, ready to measure and read character codes.
pub(crate) struct Font {
    text: Text,
    /// Widths by code.
    widths: HashMap<i64, Option<f64>>,
    /// Widths by the character a code stands for (the standard fonts).
    named_widths: HashMap<&'static str, f64>,
    default_width: f64,
    descent: f64,
    hscale: f64,
    vscale: f64,
    codes: Option<CodeMap>,
    vertical: bool,
    /// Vertical displacements by code, and the default one, for vertical writing.
    disps: HashMap<i64, (Option<f64>, f64)>,
    default_disp: (Option<f64>, f64),
}

impl Font {
    /// `get_font`: builds a font from its dictionary.
    pub(crate) fn new(
        doc: &Document,
        spec: &Dictionary,
        depth: usize,
        shared: &mut Shared,
    ) -> Font {
        let subtype = get(doc, spec, b"Subtype").and_then(pdfobj::name);
        match subtype.as_deref() {
            Some("Type3") => Font::type3(doc, spec, shared),
            Some("CIDFontType0" | "CIDFontType2") => Font::cid(doc, spec, shared),
            Some("Type0") if depth < 4 => {
                let first = get(doc, spec, b"DescendantFonts")
                    .map(|a| pdfobj::array(doc, a))
                    .and_then(|a| a.first().copied().and_then(pdfobj::dict).cloned());
                let mut sub = first.unwrap_or_default();
                for key in [b"Encoding".as_slice(), b"ToUnicode"] {
                    if let Ok(v) = spec.get(key) {
                        // The entry as written: a reference keeps the map's cache key.
                        sub.set(key.to_vec(), v.clone());
                    }
                }
                Font::new(doc, &sub, depth + 1, shared)
            }
            // Type1, MMType1, TrueType, and anything else, read as Type1.
            _ => Font::type1(doc, spec, shared),
        }
    }

    fn blank(text: Text) -> Font {
        Font {
            text,
            widths: HashMap::new(),
            named_widths: HashMap::new(),
            default_width: 0.0,
            descent: 0.0,
            hscale: 0.001,
            vscale: 0.001,
            codes: None,
            vertical: false,
            disps: HashMap::new(),
            default_disp: (None, 0.0),
        }
    }

    /// Reads a font descriptor's numbers, as `PDFFont.__init__` does.
    fn describe(&mut self, doc: &Document, descriptor: &Dictionary, default_width: Option<f64>) {
        self.descent = num_or_zero(doc, descriptor, b"Descent");
        self.default_width =
            default_width.unwrap_or_else(|| num_or_zero(doc, descriptor, b"MissingWidth"));
        if self.descent > 0.0 {
            self.descent = -self.descent;
        }
    }

    fn simple_text(doc: &Document, spec: &Dictionary, shared: &mut Shared) -> Text {
        let truetype =
            get(doc, spec, b"Subtype").and_then(pdfobj::name).as_deref() == Some("TrueType");
        let default = if truetype {
            "WinAnsiEncoding"
        } else {
            "StandardEncoding"
        };
        let encoding = match get(doc, spec, b"Encoding") {
            Some(Object::Dictionary(d)) => {
                let base = get(doc, d, b"BaseEncoding")
                    .and_then(pdfobj::name)
                    .unwrap_or_else(|| default.to_owned());
                let diff: Vec<DiffItem> = get(doc, d, b"Differences")
                    .map_or_else(Vec::new, |a| pdfobj::array(doc, a))
                    .into_iter()
                    .filter_map(|o| match o {
                        Object::Integer(i) => Some(DiffItem::Code(*i)),
                        Object::Name(n) => {
                            Some(DiffItem::Name(String::from_utf8_lossy(n).into_owned()))
                        }
                        _ => None,
                    })
                    .collect();
                encoding::encoding(&base, &diff)
            }
            Some(other) => encoding::encoding(&pdfobj::name(other).unwrap_or_default(), &[]),
            None => encoding::encoding(default, &[]),
        };
        let unicode = spec
            .get(b"ToUnicode")
            .ok()
            .and_then(|o| shared.unicode_map(doc, o));
        Text::Simple { unicode, encoding }
    }

    fn type1(doc: &Document, spec: &Dictionary, shared: &mut Shared) -> Font {
        let base = get(doc, spec, b"BaseFont")
            .and_then(pdfobj::name)
            .unwrap_or_else(|| "unknown".into());
        let mut font = Font::blank(Font::simple_text(doc, spec, shared));
        if let Some(m) = METRICS.iter().find(|m| m.name == base) {
            font.named_widths = m.widths.iter().copied().collect();
            font.descent = m.descent;
            if font.descent > 0.0 {
                font.descent = -font.descent;
            }
            return font;
        }
        let descriptor = get(doc, spec, b"FontDescriptor")
            .and_then(pdfobj::dict)
            .cloned()
            .unwrap_or_default();
        font.widths = Font::simple_widths(doc, spec);
        font.describe(doc, &descriptor, None);
        if spec.get(b"Encoding").is_err()
            && let Some(Object::Stream(file)) = get(doc, &descriptor, b"FontFile")
            && let Text::Simple { encoding, .. } = &mut font.text
        {
            let length = usize::try_from(int_or_zero(doc, &file.dict, b"Length1")).unwrap_or(0);
            let data = stream_data(file, &mut shared.budget).unwrap_or_default();
            *encoding = type1_encoding(&data[..length.min(data.len())]);
        }
        font
    }

    /// A simple font's widths. Its codes are single bytes, so only the entries for codes 0
    /// to 255 can ever be read; the rest of a long array is skipped.
    fn simple_widths(doc: &Document, spec: &Dictionary) -> HashMap<i64, Option<f64>> {
        let first = int_or_zero(doc, spec, b"FirstChar");
        let byte = |code: i64| (0..=255).contains(&code);
        match get(doc, spec, b"Widths") {
            Some(Object::Array(list)) => {
                let skip = usize::try_from(first.saturating_neg().max(0)).unwrap_or(usize::MAX);
                (0..)
                    .zip(list.iter())
                    .skip(skip)
                    .take(256)
                    .map(|(i, w)| (first.saturating_add(i), num(resolve(doc, w))))
                    .filter(|(code, _)| byte(*code))
                    .collect()
            }
            Some(_) => HashMap::new(),
            None => (0..256)
                .map(|i| (first.saturating_add(i), Some(0.0)))
                .filter(|(code, _)| byte(*code))
                .collect(),
        }
    }

    fn type3(doc: &Document, spec: &Dictionary, shared: &mut Shared) -> Font {
        let mut font = Font::blank(Font::simple_text(doc, spec, shared));
        font.widths = Font::simple_widths(doc, spec);
        let bbox = match get(doc, spec, b"FontDescriptor").and_then(pdfobj::dict) {
            Some(d) => get(doc, d, b"FontBBox").and_then(|b| pdfobj::rect(doc, b)),
            None => get(doc, spec, b"FontBBox").and_then(|b| pdfobj::rect(doc, b)),
        }
        .unwrap_or([0.0; 4]);
        if let Some(d) = get(doc, spec, b"FontDescriptor").and_then(pdfobj::dict) {
            font.default_width = num_or_zero(doc, d, b"MissingWidth");
        }
        let m: Vec<f64> = get(doc, spec, b"FontMatrix").map_or_else(Vec::new, |a| {
            pdfobj::array(doc, a).into_iter().filter_map(num).collect()
        });
        if let [a, b, c, d, ..] = m.as_slice() {
            font.hscale = a + c;
            font.vscale = b + d;
        }
        font.descent = bbox[1];
        font
    }

    fn cid(doc: &Document, spec: &Dictionary, shared: &mut Shared) -> Font {
        let info = get(doc, spec, b"CIDSystemInfo").and_then(pdfobj::dict);
        let text_of = |key: &[u8]| match info.and_then(|i| get(doc, i, key)) {
            Some(Object::String(s, _)) => s.iter().map(|b| char::from(*b)).collect::<String>(),
            _ => "unknown".to_owned(),
        };
        let ordering = text_of(b"Ordering");
        let cmap_name = match get(doc, spec, b"Encoding") {
            Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
            Some(other) => pdfobj::dict(other)
                .and_then(|d| get(doc, d, b"CMapName"))
                .and_then(pdfobj::name)
                .unwrap_or_else(|| "unknown".into()),
            None => "unknown".into(),
        };
        let (codes, vertical) = CodeMap::by_name(&cmap_name);
        let entry = spec.get(b"ToUnicode").ok();
        let unicode = match entry.map(|o| resolve(doc, o)) {
            Some(Object::Stream(_)) => match entry.and_then(|o| shared.unicode_map(doc, o)) {
                Some(map) => CidUnicode::Map(map),
                None => CidUnicode::None,
            },
            Some(other) => {
                let name = pdfobj::name(other).unwrap_or_default();
                if ordering.contains("Identity")
                    || name.contains("Identity")
                    || cmap_name.contains("Identity")
                {
                    CidUnicode::Identity
                } else {
                    CidUnicode::None
                }
            }
            // A font program's own cmap, and Adobe's bundled maps, are not read here.
            None => CidUnicode::None,
        };
        let mut font = Font::blank(Text::Cid { unicode });
        font.codes = Some(codes);
        font.vertical = vertical;
        let descriptor = get(doc, spec, b"FontDescriptor")
            .and_then(pdfobj::dict)
            .cloned()
            .unwrap_or_default();
        let default_width = if vertical {
            let w2 = get(doc, spec, b"W2").map_or_else(Vec::new, |a| pdfobj::array(doc, a));
            for (cid, (w, vx, vy)) in widths2(doc, &w2) {
                font.widths.insert(cid, Some(w));
                font.disps.insert(cid, (Some(vx), vy));
            }
            let dw2: Vec<f64> = get(doc, spec, b"DW2").map_or_else(
                || vec![880.0, -1000.0],
                |a| pdfobj::array(doc, a).into_iter().filter_map(num).collect(),
            );
            let (vy, w) = match dw2.as_slice() {
                [vy, w, ..] => (*vy, *w),
                _ => (880.0, -1000.0),
            };
            font.default_disp = (None, vy);
            w
        } else {
            let w = get(doc, spec, b"W").map_or_else(Vec::new, |a| pdfobj::array(doc, a));
            font.widths = widths(doc, &w);
            get(doc, spec, b"DW").and_then(num).unwrap_or(1000.0)
        };
        font.describe(doc, &descriptor, Some(default_width));
        font
    }

    pub(crate) fn is_multibyte(&self) -> bool {
        self.codes.is_some()
    }

    pub(crate) fn is_vertical(&self) -> bool {
        self.vertical
    }

    /// The codes in a string.
    pub(crate) fn decode(&self, bytes: &[u8]) -> Vec<u32> {
        match self.codes {
            Some(codes) => codes.decode(bytes),
            None => bytes.iter().map(|b| u32::from(*b)).collect(),
        }
    }

    /// The text a code stands for, if the font says.
    pub(crate) fn to_unichr(&self, cid: u32) -> Option<Rc<str>> {
        match &self.text {
            Text::Simple { unicode, encoding } => unicode
                .as_ref()
                .and_then(|u| u.get(cid))
                .or_else(|| encoding.get(&cid))
                .cloned(),
            Text::Cid { unicode } => match unicode {
                CidUnicode::Map(m) => m.get(cid).cloned(),
                CidUnicode::Identity => identity_unicode(cid),
                CidUnicode::None => None,
            },
        }
    }

    /// A code's width in text space.
    pub(crate) fn char_width(&self, cid: u32) -> f64 {
        if let Some(Some(w)) = self.widths.get(&i64::from(cid)) {
            return w * self.hscale;
        }
        if let Some(text) = self.to_unichr(cid)
            && let Some(w) = self.named_widths.get(&*text)
        {
            return w * self.hscale;
        }
        self.default_width * self.hscale
    }

    /// The vertical displacement of a code in vertical writing.
    pub(crate) fn char_disp(&self, cid: u32) -> (Option<f64>, f64) {
        self.disps
            .get(&i64::from(cid))
            .copied()
            .unwrap_or(self.default_disp)
    }

    pub(crate) fn descent(&self) -> f64 {
        self.descent * self.vscale
    }
}

/// The most width entries one font's `W` or `W2` array may write.
const MAX_WIDTHS: usize = 1 << 20;

/// `get_widths`: a CID font's `W` array.
fn widths(doc: &Document, seq: &[&Object]) -> HashMap<i64, Option<f64>> {
    let mut out = HashMap::new();
    let mut writes = 0usize;
    let mut r: Vec<&Object> = Vec::new();
    for v in seq {
        match v {
            Object::Array(list) => {
                if let Some(first) = r.last().and_then(|o| whole(o)) {
                    for (i, w) in (0..).zip(list.iter().take(1 << 16)) {
                        writes += 1;
                        if writes > MAX_WIDTHS {
                            return out;
                        }
                        out.insert(first.saturating_add(i), num(resolve(doc, w)));
                    }
                }
                r.clear();
            }
            Object::Integer(_) | Object::Real(_) => {
                r.push(v);
                if r.len() == 3 {
                    if let (Object::Integer(a), Object::Integer(b)) = (r[0], r[1]) {
                        for c in *a..=(*b).min(a.saturating_add(1 << 16)) {
                            writes += 1;
                            if writes > MAX_WIDTHS {
                                return out;
                            }
                            out.insert(c, num(r[2]));
                        }
                    }
                    r.clear();
                }
            }
            _ => {}
        }
    }
    out
}

/// A whole number: Python keys `5.0` and `5` alike.
fn whole(o: &Object) -> Option<i64> {
    match o {
        Object::Integer(i) => Some(*i),
        #[allow(clippy::cast_possible_truncation)] // checked whole and in range
        Object::Real(r) if r.fract() == 0.0 && r.abs() < 1e15 => Some(*r as i64),
        _ => None,
    }
}

/// `get_widths2`: a CID font's `W2` array.
fn widths2(doc: &Document, seq: &[&Object]) -> HashMap<i64, (f64, f64, f64)> {
    let mut out = HashMap::new();
    let mut writes = 0usize;
    let mut r: Vec<f64> = Vec::new();
    for v in seq {
        match v {
            Object::Array(list) => {
                #[allow(clippy::cast_possible_truncation)] // a code, as Python's int() reads it
                if let Some(c) = r.last().map(|l| *l as i64) {
                    let vals: Vec<f64> = list.iter().filter_map(|o| num(resolve(doc, o))).collect();
                    for (i, t) in (0..).zip(vals.as_chunks::<3>().0.iter().take(1 << 16)) {
                        writes += 1;
                        if writes > MAX_WIDTHS {
                            return out;
                        }
                        out.insert(c.saturating_add(i), (t[0], t[1], t[2]));
                    }
                }
                r.clear();
            }
            other => {
                if let Some(n) = num(other) {
                    r.push(n);
                    if r.len() == 5 {
                        #[allow(clippy::cast_possible_truncation)] // codes are whole numbers
                        let (a, b) = (r[0] as i64, r[1] as i64);
                        for c in a..=b.min(a.saturating_add(1 << 16)) {
                            writes += 1;
                            if writes > MAX_WIDTHS {
                                return out;
                            }
                            out.insert(c, (r[2], r[3], r[4]));
                        }
                        r.clear();
                    }
                }
            }
        }
    }
    out
}

/// `Type1FontHeaderParser`: the encoding written in a Type 1 font program's clear text.
fn type1_encoding(data: &[u8]) -> encoding::CodeMap {
    let mut out = encoding::CodeMap::new();
    for (key, value) in Lexer::puts(data) {
        if let (Obj::Int(code), Obj::Name(name)) = (key, value)
            && let (Ok(code), Some(text)) = (
                u32::try_from(code),
                name2unicode(&String::from_utf8_lossy(&name)),
            )
        {
            out.insert(code, Rc::from(text));
        }
    }
    out
}
