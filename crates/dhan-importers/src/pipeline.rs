//! Parse, validate, deduplicate (`ImportPipeline`).

use std::fmt::Write as _;

use crate::dedup::Deduplicator;
use crate::importer::ImportOptions;
use crate::registry::{NoImporter, Registry};
use crate::result::{ImportResult, MonthHints};

/// The file could not be imported. Its Display is the message for the user; Debug output
/// leaves the messages out, as they can quote the file.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    NoImporter(#[from] NoImporter),
    /// The importer, or its check, found errors; the message joins them.
    #[error("{message}")]
    Invalid {
        message: String,
        errors: Vec<String>,
        required_inputs: Option<MonthHints>,
    },
}

/// Runs one file through its importer and the deduplicator.
#[derive(Clone, Copy, Debug)]
pub struct Pipeline<'a, D> {
    registry: &'a Registry,
    deduplicator: &'a D,
}

impl<'a, D: Deduplicator> Pipeline<'a, D> {
    pub fn new(registry: &'a Registry, deduplicator: &'a D) -> Pipeline<'a, D> {
        Pipeline {
            registry,
            deduplicator,
        }
    }

    /// Parses the file, checks it, and leaves out what is stored.
    ///
    /// # Errors
    /// [`ImportError::NoImporter`] for an unknown source and format; [`ImportError::Invalid`]
    /// when the importer's check fails or it found errors, which block the preview even
    /// when the check passes.
    pub fn run(
        &self,
        source: &str,
        format: &str,
        file: &[u8],
        options: &ImportOptions,
    ) -> Result<ImportResult, ImportError> {
        let importer = self.registry.get(source, format, options)?;
        let result = importer.parse(file);
        let validation = importer.validate(&result);
        let mut errors = validation.errors;
        for e in &result.errors {
            if !errors.contains(e) {
                errors.push(e.clone());
            }
        }
        if !validation.is_valid || !errors.is_empty() {
            let mut message = if errors.is_empty() {
                "Validation failed".to_owned()
            } else {
                errors.join("; ")
            };
            if let Some(hints) = &validation.required_inputs {
                let _ = write!(
                    message,
                    " (required_months: {}; provided_months: {})",
                    or_none(&hints.required_months),
                    or_none(&hints.provided_months)
                );
            }
            return Err(ImportError::Invalid {
                message,
                errors,
                required_inputs: validation.required_inputs,
            });
        }
        Ok(self.deduplicator.filter_duplicates(result))
    }
}

fn or_none(months: &[String]) -> String {
    if months.is_empty() {
        "none".to_owned()
    } else {
        months.join(", ")
    }
}

impl std::fmt::Debug for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NoImporter(e) => f.debug_tuple("NoImporter").field(e).finish(),
            ImportError::Invalid { errors, .. } => f
                .debug_struct("Invalid")
                .field("errors", &errors.len())
                .finish_non_exhaustive(),
        }
    }
}
