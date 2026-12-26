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

/// A copy of a store, everything as it is now, whose changes are thrown away: to try an
/// import on before it is saved.
pub trait TrialCopy: Store + Sized {
    /// # Errors
    /// When the data cannot be copied.
    fn trial_copy(&self) -> Result<Self, RepoError>;
}

/// The time now. Tests give a fixed one.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;

    /// Today on this computer's calendar, as Python's `date.today()`: every date the app
    /// stores is a local one.
    fn today(&self) -> jiff::civil::Date {
        self.now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date()
    }
}

/// A copy of the data kept before something is saved over it.
pub trait Backup: Send + Sync {
    /// # Errors
    /// Why no copy was made.
    fn take(&self) -> Result<(), String>;
}
