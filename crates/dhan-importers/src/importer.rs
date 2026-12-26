//! The importer trait and the inputs an importer may take (`BaseImporter`).

use dhan_domain::AssetType;

use crate::result::{Format, ImportResult, Source, Validation};

/// What the user gave along with the file.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ImportOptions {
    /// The uploaded file's name; some layouts are told apart by it.
    pub filename: String,
    /// JSON the user typed, such as `{"ticker": "AMZN", "exchange_rates": {"2025-03": 86.5}}`.
    pub user_inputs: Option<String>,
}

/// Debug output says only whether each was given: a statement's file name often holds the
/// PAN.
impl std::fmt::Debug for ImportOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportOptions")
            .field("filename", &!self.filename.is_empty())
            .field("user_inputs", &self.user_inputs.is_some())
            .finish()
    }
}

/// Reads one kind of file. A new provider is one more type implementing this, listed in
/// [`crate::Registry::standard`]; nothing else changes.
pub trait Importer {
    /// Where the files come from.
    fn source(&self) -> Source;

    /// The kind of holding the file is about.
    fn asset_type(&self) -> AssetType;

    /// The kind of file.
    fn format(&self) -> Format;

    /// Reads the file. A file that cannot be read gives a result with errors, never a panic.
    fn parse(&self, file: &[u8]) -> ImportResult;

    /// Checks what [`Importer::parse`] read; passes unless the importer says otherwise.
    fn validate(&self, result: &ImportResult) -> Validation {
        let _ = result;
        Validation::ok()
    }
}
