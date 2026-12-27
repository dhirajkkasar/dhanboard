//! Opening a file, walking its pages, and pdfplumber's `Page.extract_text()`.

// Positions are compared exactly, as Python compares them.
#![allow(clippy::float_cmp)]

use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId};

use crate::font::Shared;
use crate::fontdata::PDF_DOC_TEXT;
use crate::interp::{Char, Matrix, Run, Shape, ShapeKind};
use crate::pdfobj::{self, get, num, resolve};
use crate::plumber::{PlumberChar, extract_text};
use crate::table::{Boxed, PlumberShape, extract_tables};

/// Why a file could not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
pub(crate) const MAX_PAGES: usize = 10_000;

/// The four attributes a page takes from the page tree above it when it lacks its own.
const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// One page: its object, and for each inheritable attribute the object that holds it, so
/// nothing is copied until the page is read.
#[derive(Clone, Copy)]
struct PageRef {
    id: ObjectId,
    owners: [Option<ObjectId>; 4],
}

/// One page's text and tables. A table is its rows; a row is its cells; a cell is `None`
/// where the table has no cell (pdfplumber's `None`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Page {
    pub text: String,
    pub tables: Vec<Vec<Vec<Option<String>>>>,
}

/// A PDF opened in this process.
pub(crate) struct Local {
    doc: Document,
    pages: Vec<PageRef>,
}

impl fmt::Debug for Local {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Local")
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

/// Reads a file into a document, decrypting it with the password given. Without one, a
/// locked file is read as it is, still locked.
fn load(bytes: &[u8], password: Option<String>) -> Result<Document, PdfError> {
    if bytes.len() > MAX_PDF_BYTES {
        return Err(PdfError::NotPdf);
    }
    let options = LoadOptions {
        password,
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
    loaded.map_err(|e| match e {
        lopdf::Error::InvalidPassword
        | lopdf::Error::Decryption(lopdf::encryption::DecryptionError::IncorrectPassword) => {
            PdfError::WrongPassword
        }
        lopdf::Error::Decryption(_) | lopdf::Error::UnsupportedSecurityHandler(_) => {
            PdfError::UnsupportedEncryption
        }
        _ => PdfError::NotPdf,
    })
}

impl Local {
    /// Opens a file, with its password when it is locked (pdfplumber passes `""` when none).
    pub(crate) fn open(bytes: &[u8], password: Option<&str>) -> Result<Local, PdfError> {
        let doc = load(bytes, Some(password.unwrap_or("").to_owned()))?;
        if doc.is_encrypted() {
            return Err(PdfError::WrongPassword);
        }
        let pages =
            catch_unwind(AssertUnwindSafe(|| page_tree(&doc))).map_err(|_| PdfError::NotPdf)?;
        Ok(Local { doc, pages })
    }

    /// Opens a file with no password, or else with the first of `passwords` that opens it,
    /// whose position is given. The file is read once to find the password, then once more
    /// with it, however many there are to try.
    ///
    /// # Errors
    /// [`PdfError::WrongPassword`] when none opens it, and why else it could not be read.
    pub(crate) fn open_with_any(
        bytes: &[u8],
        passwords: &[&str],
    ) -> Result<(Local, Option<usize>), PdfError> {
        match Local::open(bytes, None) {
            Err(PdfError::WrongPassword) => {}
            other => return other.map(|pdf| (pdf, None)),
        }
        let locked = load(bytes, None)?;
        let found = passwords
            .iter()
            .position(|pw| {
                catch_unwind(AssertUnwindSafe(|| {
                    locked.authenticate_password(pw).is_ok()
                }))
                .unwrap_or(false)
            })
            .ok_or(PdfError::WrongPassword)?;
        drop(locked);
        Ok((Local::open(bytes, Some(passwords[found]))?, Some(found)))
    }

    /// The file without its password, as pdfium saves it with `FPDF_REMOVE_SECURITY`: the
    /// objects as they were read, written out with no encryption.
    ///
    /// # Errors
    /// When the document cannot be written out again.
    pub(crate) fn unlocked(self) -> Result<Vec<u8>, PdfError> {
        let mut doc = self.doc;
        doc.trailer.remove(b"Encrypt");
        doc.encryption_state = None;
        let mut out = Vec::new();
        catch_unwind(AssertUnwindSafe(|| doc.save_to(&mut out)))
            .map_err(|_| PdfError::NotPdf)?
            .map_err(|_| PdfError::NotPdf)?;
        Ok(out)
    }

    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The `CreationDate` of the file's information dictionary, as pdfplumber decodes it,
    /// or `""` when there is none.
    pub(crate) fn creation_date(&self) -> String {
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
    pub(crate) fn texts(&self) -> Vec<String> {
        self.read(usize::MAX, false)
            .into_iter()
            .map(|p| p.text)
            .collect()
    }

    /// The first page's text alone, as `pdf.pages[0].extract_text()`; `""` for none. The
    /// other pages are not read.
    pub(crate) fn first_text(&self) -> String {
        self.read(1, false)
            .into_iter()
            .next()
            .map_or_else(String::new, |p| p.text)
    }

    /// Every page's text and tables, as `page.extract_text()` and `page.extract_tables()`.
    pub(crate) fn pages(&self) -> Vec<Page> {
        self.read(usize::MAX, true)
    }

    /// The first `count` pages.
    fn read(&self, count: usize, with_tables: bool) -> Vec<Page> {
        let mut shared = Shared::default();
        self.pages
            .iter()
            .take(count)
            .map(|p| {
                let objects = AssertUnwindSafe(|| self.objects(*p, &mut shared, with_tables));
                let Ok((chars, shapes)) = catch_unwind(objects) else {
                    return Page::default();
                };
                let text =
                    catch_unwind(AssertUnwindSafe(|| extract_text(&chars))).unwrap_or_default();
                // As in Python, a failure finding tables leaves the page's text alone.
                let tables = match shapes {
                    Some(shapes) if with_tables => catch_unwind(AssertUnwindSafe(|| {
                        extract_tables(&shapes, &chars, &mut shared.budget)
                    }))
                    .unwrap_or_default(),
                    _ => Vec::new(),
                };
                Page { text, tables }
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

    /// The page's characters and shapes as pdfplumber lists them, in drawing order.
    /// The shapes are `None` when some were left out, so the page's tables cannot be found.
    fn objects(
        &self,
        page: PageRef,
        shared: &mut Shared,
        with_shapes: bool,
    ) -> (Vec<PlumberChar>, Option<Vec<PlumberShape>>) {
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
        if !with_shapes {
            run = run.without_shapes();
        }
        run.contents(resources, &contents, ctm, &HashSet::new(), 0);
        let layout = run.finish();
        let (mb_x0, mb_top, height) = plumber_box(raw_box, rotation);
        let chars = layout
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
            .collect();
        let lost = layout.shapes_lost;
        let shapes = layout
            .shapes
            .into_iter()
            .map(|s: Shape| {
                let [x0, y0, x1, y1] = s.bbox;
                let boxed = Boxed {
                    x0: if mb_x0 == 0.0 { x0 } else { x0 + mb_x0 },
                    x1: if mb_x0 == 0.0 { x1 } else { x1 + mb_x0 },
                    top: (height - y1) + mb_top,
                    bottom: (height - y0) + mb_top,
                    width: x1 - x0,
                    height: y1 - y0,
                };
                match s.kind {
                    ShapeKind::Line => PlumberShape::Line(boxed),
                    ShapeKind::Rect => PlumberShape::Rect(boxed),
                    // `point2coord`
                    ShapeKind::Curve => PlumberShape::Curve(
                        s.pts
                            .iter()
                            .map(|&(x, y)| (mb_x0 + x, mb_top + height - y))
                            .collect(),
                    ),
                }
            })
            .collect();
        (chars, (!lost).then_some(shapes))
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

#[cfg(test)]
mod locked {
    use crate::{Pdf, PdfError};

    #[test]
    fn a_locked_file_opens_with_its_password_and_saves_without_it() {
        for (name, password) in [
            ("rc4", "asha0101"),
            ("aes128", "ravi0903"),
            ("aes256", "ABCPF1234G"),
        ] {
            let path = format!(
                "{}/../../tools/parity/reference/inbox/{name}.pdf",
                env!("CARGO_MANIFEST_DIR")
            );
            let bytes = std::fs::read(path).expect("fixture");
            assert!(
                matches!(Pdf::open(&bytes, None), Err(PdfError::WrongPassword)),
                "{name}"
            );
            assert!(
                matches!(
                    Pdf::open(&bytes, Some("wrong")),
                    Err(PdfError::WrongPassword)
                ),
                "{name}"
            );
            let (pdf, which) = Pdf::open_with_any(&bytes, &["x", password]).expect(name);
            assert_eq!(which, Some(1));
            let text = pdf.texts().join("\n");
            assert!(text.contains("NPS Transaction Statement"), "{name}: {text}");
            let unlocked = pdf.unlocked().expect("saved");
            let again = Pdf::open(&unlocked, None).expect("opens with no password");
            assert_eq!(again.texts().join("\n"), text, "{name}");
        }
    }
}
