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
    /// It would duplicate something already there.
    #[error("{0}")]
    Duplicate(String),
    /// It cannot be done in the state things are in; the message says why.
    #[error("{0}")]
    Conflict(String),
    /// Not allowed: the message says what to do instead.
    #[error("{0}")]
    Forbidden(String),
    /// Allowed once the person has seen the risk the message names.
    #[error("{0}")]
    NeedsConfirmation(String),
    /// The PDF is locked, and nothing known opens it.
    #[error("{0}")]
    PasswordNeeded(String),
    /// The file does not say which share it is about.
    #[error("{0}")]
    ShareNeeded(String),
    /// The figures cannot be worked out from what is stored.
    #[error("{0}")]
    Unworkable(String),
    /// No importer reads this source and format.
    #[error("{0}")]
    UnknownImporter(String),
    /// The backup before saving failed, so nothing was saved.
    #[error("{0}")]
    BackupFailed(String),
    /// Something the app needed did not work, so nothing was done; the message is safe to show.
    #[error("{0}")]
    Failed(String),
    /// The mailbox could not be read; the message is safe to show.
    #[error("{0}")]
    MailboxUnavailable(String),
    /// The secret store could not be used; the message is safe to show.
    #[error("{0}")]
    SecretStoreUnavailable(String),
    #[error(transparent)]
    Store(#[from] RepoError),
}

pub type ServiceResult<T> = Result<T, ServiceError>;

impl From<dhan_ports::MailboxError> for ServiceError {
    fn from(e: dhan_ports::MailboxError) -> ServiceError {
        ServiceError::MailboxUnavailable(e.0)
    }
}

impl From<dhan_ports::SecretError> for ServiceError {
    fn from(e: dhan_ports::SecretError) -> ServiceError {
        ServiceError::SecretStoreUnavailable(e.0)
    }
}
