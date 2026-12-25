//! Errors where Python's ITR code raises `ValueError`; messages are Python's.

/// A schedule that cannot be built as asked.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ItrError {
    /// The message Python gives, word for word.
    #[error("{0}")]
    Refused(String),
    /// The bundled ITR schema for the year cannot be read.
    #[error(transparent)]
    Rules(#[from] dhan_rules::RulesError),
}
