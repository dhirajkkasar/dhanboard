//! What a repository can answer instead of a result.

/// A repository's error. Messages name tables and IDs, never the values of a row.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RepoError {
    #[error("{what} {id} was not found")]
    NotFound { what: &'static str, id: i64 },
    /// A row would repeat a key that must be unique, or point to a row that is not there.
    #[error("{0}")]
    Conflict(String),
    #[error("storage error: {0}")]
    Storage(String),
}

pub type RepoResult<T> = Result<T, RepoError>;
