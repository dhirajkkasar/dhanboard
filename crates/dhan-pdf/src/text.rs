//! Opening a file, walking its pages, and pdfplumber's `Page.extract_text()`.

// Positions are compared exactly, as Python compares them.
#![allow(clippy::float_cmp)]

use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId};

use crate::font::Shared;
use crate::interp::{Char, Matrix, Run};
use crate::pdfobj::{self, get, num, resolve};
use crate::tables::PDF_DOC_TEXT;

/// Why a file could not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfError {
    /// Not a PDF, or one too damaged to read (pdfminer's `PDFSyntaxError`).
    NotPdf,
    /// Locked, and the password given (or none) does not open it (`PDFPasswordIncorrect`).
    WrongPassword,
    /// Locked in a way this reader does not support.
    UnsupportedEncryption,
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PdfError::NotPdf => "the file is not a readable PDF",
            PdfError::WrongPassword => "the PDF is locked and the password does not open it",
            PdfError::UnsupportedEncryption => "the PDF is locked in a way that cannot be read",
        })
    }
}

impl std::error::Error for PdfError {}

/// The largest file read. Statements are a few megabytes; loading takes many times a file's
/// size in memory, so imports must also run where memory is capped (see the migration log).
pub const MAX_PDF_BYTES: usize = 16 << 20;

/// The most bytes one object or cross-reference stream may decode to while loading.
const LOAD_STREAM: usize = 4 << 20;

/// The most pages read.
const MAX_PAGES: usize = 10_000;

/// The four attributes a page takes from the page tree above it when it lacks its own.
const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// One page: its object, and for each inheritable attribute the object that holds it, so
/// nothing is copied until the page is read.
#[derive(Clone, Copy)]
struct PageRef {
    id: ObjectId,
    owners: [Option<ObjectId>; 4],
}

/// An open PDF.
pub struct Pdf {
    doc: Document,
    pages: Vec<PageRef>,
}

impl fmt::Debug for Pdf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pdf")
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl Pdf {
    /// Opens a file, with its password when it is locked (pdfplumber passes `""` when none).
    pub fn open(bytes: &[u8], password: Option<&str>) -> Result<Pdf, PdfError> {
        if bytes.len() > MAX_PDF_BYTES {
            return Err(PdfError::NotPdf);
        }
        let options = LoadOptions {
            password: Some(password.unwrap_or("").to_owned()),
            // Object and cross-reference streams are decoded while loading; real ones are small.
            max_decompressed_size: Some(LOAD_STREAM),
            ..LoadOptions::default()
        };
        // pdfminer needs no `%PDF-` header and lopdf does: a file without one is read with
        // one added, lopdf then rebuilding the cross-reference table from the objects.
        let headed;
        let bytes = if bytes.windows(5).any(|w| w == b"%PDF-") {
            bytes
        } else {
            headed = [b"%PDF-1.7\n".as_slice(), bytes].concat();
            &headed
        };
        // A parser panic on a broken file is a broken file, not a crash.
        let loaded = catch_unwind(|| Document::load_mem_with_options(bytes, options))
            .map_err(|_| PdfError::NotPdf)?;
        let doc = loaded.map_err(|e| match e {
            lopdf::Error::InvalidPassword
            | lopdf::Error::Decryption(lopdf::encryption::DecryptionError::IncorrectPassword) => {
                PdfError::WrongPassword
            }
            lopdf::Error::Decryption(_) | lopdf::Error::UnsupportedSecurityHandler(_) => {
                PdfError::UnsupportedEncryption
            }
            _ => PdfError::NotPdf,
        })?;
        if doc.is_encrypted() {
            return Err(PdfError::WrongPassword);
        }
        let pages =
            catch_unwind(AssertUnwindSafe(|| page_tree(&doc))).map_err(|_| PdfError::NotPdf)?;
        Ok(Pdf { doc, pages })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The `CreationDate` of the file's information dictionary, as pdfplumber decodes it,
    /// or `""` when there is none.
    pub fn creation_date(&self) -> String {
        catch_unwind(AssertUnwindSafe(|| {
            let doc = &self.doc;
            let info = doc
                .trailer
                .get(b"Info")
                .ok()
                .map(|o| resolve(doc, o))
                .and_then(pdfobj::dict);
            match info.and_then(|d| get(doc, d, b"CreationDate")) {
                Some(Object::String(s, _)) => decode_text(s),
                Some(Object::Name(n)) => decode_text(n),
                _ => String::new(),
            }
        }))
        .unwrap_or_default()
    }

    /// Every page's text, as `[page.extract_text() for page in pdf.pages]`. Work on one
    /// document is bounded; pages past the bound come back empty.
    pub fn texts(&self) -> Vec<String> {
        let mut shared = Shared::default();
        self.pages
            .iter()
            .map(|p| {
                let run = AssertUnwindSafe(|| extract_text(&self.chars(*p, &mut shared)));
                catch_unwind(run).unwrap_or_default()
            })
            .collect()
    }

    /// An inheritable attribute of a page, from the page or the node above it that holds it.
    fn attr(&self, page: PageRef, key: usize) -> Option<&Object> {
        let owner = page.owners[key]?;
        let node = self.doc.get_object(owner).ok().and_then(pdfobj::dict)?;
        node.get(INHERITABLE[key])
            .ok()
            .map(|o| resolve(&self.doc, o))
    }

    /// The page's characters as pdfplumber lists them, in drawing order.
    fn chars(&self, page: PageRef, shared: &mut Shared) -> Vec<PlumberChar> {
        let doc = &self.doc;
        let empty = Dictionary::new();
        let resources = self.attr(page, 0).and_then(pdfobj::dict).unwrap_or(&empty);
        let media = self.attr(page, 1);
        // pdfminer needs exactly four numbers, else US Letter; pdfplumber reads the first four.
        let mediabox = media
            .filter(|b| pdfobj::array(doc, b).len() == 4)
            .and_then(|b| pdfobj::rect(doc, b))
            .unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let raw_box = media.and_then(|b| pdfobj::rect(doc, b));
        let rotate_attr = self.attr(page, 3);
        let rotate = match rotate_attr {
            Some(Object::Integer(r)) => r.rem_euclid(360),
            _ => 0,
        };
        // pdfplumber's `Rotate % 360`, exact for whole numbers.
        #[allow(clippy::cast_precision_loss)] // under 360
        let rotation = match rotate_attr {
            Some(Object::Integer(r)) => r.rem_euclid(360) as f64,
            other => other.and_then(num).map_or(0.0, |r| r.rem_euclid(360.0)),
        };
        let contents = contents(doc, page.id);

        let [x0, y0, x1, y1] = mediabox;
        let ctm: Matrix = match rotate {
            90 => [0.0, -1.0, 1.0, 0.0, -y0, x1],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            270 => [0.0, 1.0, -1.0, 0.0, y1, -x0],
            _ => [1.0, 0.0, 0.0, 1.0, -x0, -y0],
        };
        let mut run = Run::new(doc, shared);
        run.contents(resources, &contents, ctm, &HashSet::new(), 0);
        let layout = run.finish();
        let (mb_x0, mb_top, height) = plumber_box(raw_box, rotation);
        layout
            .chars
            .into_iter()
            .map(|c: Char| {
                let (x0, x1) = if mb_x0 == 0.0 {
                    (c.x0, c.x1)
                } else {
                    (c.x0 + mb_x0, c.x1 + mb_x0)
                };
                PlumberChar {
                    text: c.text,
                    x0,
                    x1,
                    top: (height - c.y1) + mb_top,
                    bottom: (height - c.y0) + mb_top,
                    upright: c.upright,
                }
            })
            .collect()
    }
}

/// A page's content streams, as `PDFPage._parse_contents` lists them.
fn contents(doc: &Document, page: ObjectId) -> Vec<ObjectId> {
    let Some(node) = doc.get_object(page).ok().and_then(pdfobj::dict) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match node.get(b"Contents") {
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(items)) => out.extend(items.iter().filter_map(reference)),
            Ok(_) => out.push(*id),
            Err(_) => {}
        },
        Ok(Object::Array(items)) => out.extend(items.iter().filter_map(reference)),
        _ => {}
    }
    out
}

/// pdfplumber's page box: the left edge, the top, and the height it measures from.
fn plumber_box(raw: Option<[f64; 4]>, rotation: f64) -> (f64, f64, f64) {
    let raw = raw.unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let (x0, x1) = sorted(raw[0], raw[2]);
    let (y0, y1) = sorted(raw[1], raw[3]);
    let mb = if rotation == 90.0 || rotation == 270.0 {
        [y0, x0, y1, x1]
    } else {
        [x0, y0, x1, y1]
    };
    let mb_height = mb[3] - mb[1];
    let mediabox = [mb[0], mb_height - mb[3], mb[2], mb_height - mb[1]];
    (mediabox[0], mediabox[1], mediabox[3] - mediabox[1])
}

fn sorted(a: f64, b: f64) -> (f64, f64) {
    if b < a { (b, a) } else { (a, b) }
}

/// pdfplumber's `decode_text` for metadata.
fn decode_text(s: &[u8]) -> String {
    if let Some(rest) = s.strip_prefix(b"\xfe\xff") {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes(*p))
            .collect();
        return char::decode_utf16(units).filter_map(Result::ok).collect();
    }
    let table: Vec<char> = PDF_DOC_TEXT.chars().collect();
    s.iter().map(|b| table[usize::from(*b)]).collect()
}

/// Walks the page tree as pdfminer's `PDFPage.create_pages` does, noting where each page's
/// inheritable attributes come from.
fn page_tree(doc: &Document) -> Vec<PageRef> {
    let mut out = Vec::new();
    let root = match doc.trailer.get(b"Root") {
        Ok(Object::Reference(id)) => Some(*id),
        _ => None,
    };
    let catalog = root
        .and_then(|id| doc.get_object(id).ok())
        .and_then(pdfobj::dict);
    if let (Some(root), Some(catalog)) = (root, catalog)
        && let Ok(Object::Reference(pages)) = catalog.get(b"Pages")
    {
        let owners = INHERITABLE.map(|key| catalog.has(key).then_some(root));
        walk(doc, *pages, owners, &mut HashSet::new(), &mut out, 0);
    }
    if out.is_empty() {
        for (id, obj) in &doc.objects {
            if out.len() >= MAX_PAGES {
                break;
            }
            if let Object::Dictionary(d) = obj
                && type_of(doc, d).as_deref() == Some("Page")
            {
                let owners = INHERITABLE.map(|key| d.has(key).then_some(*id));
                out.push(PageRef { id: *id, owners });
            }
        }
    }
    out
}

fn type_of(doc: &Document, d: &Dictionary) -> Option<String> {
    get(doc, d, b"Type")
        .or_else(|| get(doc, d, b"type"))
        .and_then(pdfobj::name)
}

fn walk(
    doc: &Document,
    id: ObjectId,
    parent: [Option<ObjectId>; 4],
    visited: &mut HashSet<ObjectId>,
    out: &mut Vec<PageRef>,
    depth: usize,
) {
    if depth > 64 || out.len() >= MAX_PAGES || !visited.insert(id) {
        return;
    }
    let Some(node) = doc.get_object(id).ok().and_then(pdfobj::dict) else {
        return;
    };
    let mut owners = parent;
    for (owner, key) in owners.iter_mut().zip(INHERITABLE) {
        if node.has(key) {
            *owner = Some(id);
        }
    }
    match type_of(doc, node).as_deref() {
        Some("Pages") => {
            if let Ok(kids) = node.get(b"Kids")
                && let Object::Array(kids) = resolve(doc, kids)
            {
                for kid in kids {
                    if let Object::Reference(kid) = kid {
                        walk(doc, *kid, owners, visited, out, depth + 1);
                    }
                }
            }
        }
        Some("Page") => out.push(PageRef { id, owners }),
        _ => {}
    }
}

fn reference(o: &Object) -> Option<ObjectId> {
    match o {
        Object::Reference(id) => Some(*id),
        _ => None,
    }
}

/// A character as pdfplumber's `page.chars` holds it.
#[derive(Clone, Debug)]
struct PlumberChar {
    text: Rc<str>,
    x0: f64,
    x1: f64,
    top: f64,
    bottom: f64,
    upright: bool,
}

const TOLERANCE: f64 = 3.0;

/// Python's `str.isspace()`.
fn is_space(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn ligature(text: &str) -> &str {
    match text {
        "\u{fb00}" => "ff",
        "\u{fb03}" => "ffi",
        "\u{fb04}" => "ffl",
        "\u{fb01}" => "fi",
        "\u{fb02}" => "fl",
        "\u{fb06}" | "\u{fb05}" => "st",
        other => other,
    }
}

/// `cluster_list` then `make_cluster_dict`: each distinct value's cluster number.
fn cluster_ids(values: &[f64]) -> Vec<usize> {
    let mut unique: Vec<f64> = values.to_vec();
    unique.sort_by(f64::total_cmp);
    unique.dedup_by(|a, b| a.to_bits() == b.to_bits() || a == b);
    let mut ids = Vec::with_capacity(unique.len());
    let mut id = 0;
    let mut last: Option<f64> = None;
    for x in &unique {
        if let Some(l) = last
            // Python's `x <= last + tolerance` keeps the group; anything else starts one.
            && !matches!(x.partial_cmp(&(l + TOLERANCE)), Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal))
        {
            id += 1;
        }
        ids.push(id);
        last = Some(*x);
    }
    values
        .iter()
        .map(|v| {
            let i = unique.partition_point(|u| *u < *v);
            ids.get(i).copied().unwrap_or(0)
        })
        .collect()
}

/// `cluster_objects`: groups by cluster, keeping the order within each group.
fn cluster<T: Clone>(items: &[T], key: impl Fn(&T) -> f64, preserve_order: bool) -> Vec<Vec<T>> {
    let keys: Vec<f64> = items.iter().map(&key).collect();
    let ids = cluster_ids(&keys);
    let mut tagged: Vec<(usize, &T)> = ids.into_iter().zip(items).collect();
    if !preserve_order {
        tagged.sort_by_key(|t| t.0);
    }
    let mut out: Vec<Vec<T>> = Vec::new();
    let mut last = None;
    for (id, item) in tagged {
        if last == Some(id) {
            if let Some(group) = out.last_mut() {
                group.push(item.clone());
            }
        } else {
            out.push(vec![item.clone()]);
            last = Some(id);
        }
    }
    out
}

/// A word: its characters and its top.
#[derive(Clone)]
struct Word {
    chars: Vec<PlumberChar>,
    top: f64,
}

fn begins_new_word(prev: &PlumberChar, curr: &PlumberChar, upright: bool) -> bool {
    let (ax, bx, cx, ay, cy) = if upright {
        (prev.x0, prev.x1, curr.x0, prev.top, curr.top)
    } else {
        (prev.top, prev.bottom, curr.top, prev.x0, curr.x0)
    };
    cx < ax || cx > bx + TOLERANCE || (cy - ay).abs() > TOLERANCE
}

/// `WordExtractor.iter_extract_tuples` with pdfplumber's defaults.
fn words(chars: &[PlumberChar]) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let upright = chars[start].upright;
        let end = start
            + chars[start..]
                .iter()
                .take_while(|c| c.upright == upright)
                .count();
        let group = &chars[start..end];
        let lines = if upright {
            cluster(group, |c| c.top, false)
        } else {
            cluster(group, |c| c.x0, false)
        };
        for mut line in lines {
            if upright {
                line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            } else {
                line.sort_by(|a, b| a.top.total_cmp(&b.top).then(a.bottom.total_cmp(&b.bottom)));
            }
            let mut current: Vec<PlumberChar> = Vec::new();
            let flush = |current: &mut Vec<PlumberChar>, out: &mut Vec<Word>| {
                if !current.is_empty() {
                    let top = current
                        .iter()
                        .map(|c| c.top)
                        .fold(f64::INFINITY, |m, t| if t < m { t } else { m });
                    out.push(Word {
                        chars: std::mem::take(current),
                        top,
                    });
                }
            };
            for c in line {
                if is_space(&c.text) {
                    flush(&mut current, &mut out);
                } else if c.text.is_empty() {
                    // `"" in ""` is true: an empty character is a word of its own.
                    flush(&mut current, &mut out);
                    current.push(c);
                    flush(&mut current, &mut out);
                } else if current
                    .last()
                    .is_some_and(|p| begins_new_word(p, &c, upright))
                {
                    flush(&mut current, &mut out);
                    current.push(c);
                } else {
                    current.push(c);
                }
            }
            flush(&mut current, &mut out);
        }
        start = end;
    }
    out
}

/// pdfplumber's `Page.extract_text()` with its defaults.
fn extract_text(chars: &[PlumberChar]) -> String {
    let words = words(chars);
    let mut out = String::new();
    for (i, line) in cluster(&words, |w| w.top, true).into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut line_len = 0usize;
        for word in line {
            if line_len > 0 {
                out.push(' ');
                line_len += 1;
            }
            for c in &word.chars {
                let letters = ligature(&c.text);
                out.push_str(letters);
                line_len += letters.chars().count();
            }
        }
    }
    out
}
