//! Text from PDF files, read the way pdfplumber 0.11 and pdfminer.six read it, so the
//! importers see the same text the Python app saw.
//!
//! Only the parts the importers use are here: opening a file (with its password), each
//! page's `extract_text()` and `extract_tables()`, and the file's creation date.

mod apart;
mod budget;
mod cmap;
mod encoding;
mod font;
mod interp;
mod pdfobj;
mod plumber;
mod ps;
mod table;
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, clippy::too_many_lines, clippy::doc_markdown)]
mod fontdata;
mod text;

pub use apart::{Isolation, Pdf, read_apart, serve};
pub use text::{MAX_PDF_BYTES, Page, PdfError};
