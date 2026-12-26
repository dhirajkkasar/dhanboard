//! [`SqliteStore`]: the [`Store`] of the app, one SQLite connection behind a lock.

use std::sync::{Arc, Mutex, PoisonError};

use dhan_ports::{Clock, RepoError, Repos, Store};
use jiff::Timestamp;
use rusqlite::{Transaction, TransactionBehavior};

use crate::db::Database;
use crate::sql::repo_error;

/// The repositories of one unit of work: one SQLite transaction, and the time it began,
/// which every row it saves is stamped with.
#[derive(Debug)]
pub struct Tx<'c> {
    pub(crate) tx: Transaction<'c>,
    pub(crate) now: Timestamp,
}

/// The app's database as a [`Store`].
pub struct SqliteStore {
    db: Mutex<Database>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteStore").finish_non_exhaustive()
    }
}

impl SqliteStore {
    pub fn new(db: Database, clock: Arc<dyn Clock>) -> SqliteStore {
        SqliteStore {
            db: Mutex::new(db),
            clock,
        }
    }

    fn run<T, E: From<RepoError>>(
        &self,
        behaviour: TransactionBehavior,
        keep: bool,
        work: impl FnOnce(&mut dyn Repos) -> Result<T, E>,
    ) -> Result<T, E> {
        // A panic in earlier work rolled its transaction back; the connection is still sound.
        let mut db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let tx = db
            .connection()
            .transaction_with_behavior(behaviour)
            .map_err(repo_error)?;
        let mut repos = Tx {
            tx,
            now: self.clock.now(),
        };
        let out = work(&mut repos)?;
        // Tracking never outlives the work that started it.
        crate::changes::end(&repos.tx)?;
        if keep {
            repos.tx.commit().map_err(repo_error)?;
        }
        // Otherwise dropping the transaction rolls it back.
        Ok(out)
    }
}

impl Store for SqliteStore {
    fn write<T, E: From<RepoError>>(
        &self,
        work: impl FnOnce(&mut dyn Repos) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run(TransactionBehavior::Immediate, true, work)
    }

    fn read<T, E: From<RepoError>>(
        &self,
        work: impl FnOnce(&mut dyn Repos) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run(TransactionBehavior::Deferred, false, work)
    }
}
