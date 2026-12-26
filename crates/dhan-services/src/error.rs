//! What a service can answer instead of a result.

use dhan_ports::RepoError;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ServiceError {
    /// The thing asked for is not there.
    #[error("{0}")]
    NotFound(String),
    /// What was sent cannot be used; the message says why, for the person who sent it.
    #[error("{0}")]
    Invalid(String),
    /// The figures cannot be worked out from what is stored.
    #[error("{0}")]
    Unworkable(String),
    #[error(transparent)]
    Store(#[from] RepoError),
}

pub type ServiceResult<T> = Result<T, ServiceError>;
