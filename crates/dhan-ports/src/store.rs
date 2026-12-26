//! The database as a whole, and the clock.

use jiff::Timestamp;

use crate::error::RepoError;
use crate::repos::Repos;

/// Where everything is kept. Each piece of work runs in one transaction: a unit of work.
pub trait Store: Send + Sync {
    /// Runs `work` with the repositories; what it wrote is kept if it returns `Ok`, and
    /// undone if it returns `Err`.
    ///
    /// # Errors
    /// What `work` returns, or the store's own error turned into `E`.
    fn write<T, E: From<RepoError>>(
        &self,
        work: impl FnOnce(&mut dyn Repos) -> Result<T, E>,
    ) -> Result<T, E>;

    /// Runs `work` with the repositories on one consistent view of the data; nothing is
    /// written.
    ///
    /// # Errors
    /// What `work` returns, or the store's own error turned into `E`.
    fn read<T, E: From<RepoError>>(
        &self,
        work: impl FnOnce(&mut dyn Repos) -> Result<T, E>,
    ) -> Result<T, E>;
}

/// The time now. Tests give a fixed one.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}
