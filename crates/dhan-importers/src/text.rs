//! The text of a statement PDF, as the Python app read it with pdfplumber.

use dhan_pdf::Pdf;

/// The most characters of a name, ID or row description kept: each row copies
/// them, so a crafted statement could otherwise fill memory. Python kept them whole; real
/// ones are well under 200.
pub(crate) const MAX_TEXT: usize = 300;

/// The most bytes kept, so that four-byte characters cannot make a kept text four times
/// longer than an ASCII one.
pub(crate) const MAX_TEXT_BYTES: usize = 2 * MAX_TEXT;

/// The first [`MAX_TEXT`] characters, cut further to [`MAX_TEXT_BYTES`] at a character's
/// start.
pub(crate) fn clip(text: &str) -> &str {
    let mut end = text
        .char_indices()
        .nth(MAX_TEXT)
        .map_or(text.len(), |(at, _)| at)
        .min(MAX_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Python's message for a PDF pdfplumber cannot open, locked ones included.
pub const UNOPENABLE: &str =
    "Could not open this PDF. If it asks for a password, open it and save a copy without one";

/// Every page's text joined by newlines: `"\n".join(page.extract_text() or "" ...)`.
///
/// # Errors
/// [`UNOPENABLE`] when the file is not a PDF, is damaged, or asks for a password.
pub fn pdf_text(file: &[u8]) -> Result<String, String> {
    let pdf = Pdf::open(file, None).map_err(|_| UNOPENABLE.to_owned())?;
    Ok(pdf.texts().join("\n"))
}
