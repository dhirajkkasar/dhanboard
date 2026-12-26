//! The text of a statement PDF, as the Python app read it with pdfplumber.

use dhan_pdf::Pdf;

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
