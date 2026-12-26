//! Parse, validate, deduplicate (`ImportPipeline`).

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::dedup::Deduplicator;
use crate::importer::ImportOptions;
use crate::registry::{NoImporter, Registry};
use crate::result::{ImportResult, MonthHints, cap_messages};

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
    /// The file, or what the user typed with it, is past what is read. Python read any size.
    #[error("The {what} is too large: at most {limit}")]
    TooLarge {
        what: &'static str,
        limit: &'static str,
    },
}

/// The largest file read: real statements are a few megabytes.
pub const MAX_FILE_BYTES: usize = 32 << 20;
/// The most a user types with a file (a ticker, a rate a month).
pub const MAX_USER_INPUTS: usize = 64 << 10;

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
        if file.len() > MAX_FILE_BYTES {
            return Err(ImportError::TooLarge {
                what: "file",
                limit: "32 MB",
            });
        }
        if options
            .user_inputs
            .as_ref()
            .is_some_and(|u| u.len() > MAX_USER_INPUTS)
        {
            return Err(ImportError::TooLarge {
                what: "text typed with the file",
                limit: "64 KB",
            });
        }
        let mut result = importer.parse(file);
        for list in [
            &mut result.errors,
            &mut result.warnings,
            &mut result.notices,
        ] {
            cap_messages(list);
        }
        let validation = importer.validate(&result);
        let mut errors = validation.errors;
        let mut seen: HashSet<String> = errors.iter().cloned().collect();
        for e in &result.errors {
            if seen.insert(e.clone()) {
                errors.push(e.clone());
            }
        }
        cap_messages(&mut errors);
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
            ImportError::TooLarge { what, .. } => f
                .debug_struct("TooLarge")
                .field("what", what)
                .finish_non_exhaustive(),
            ImportError::Invalid { errors, .. } => f
                .debug_struct("Invalid")
                .field("errors", &errors.len())
                .finish_non_exhaustive(),
        }
    }
}
