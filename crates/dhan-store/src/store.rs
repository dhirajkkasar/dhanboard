//! [`SqliteStore`]: the [`Store`] of the app, one SQLite connection behind a lock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dhan_ports::{Clock, RepoError, Repos, Store, TrialCopy};
use jiff::Timestamp;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::db::Database;
use crate::sql::repo_error;

/// The repositories of one unit of work: one SQLite transaction, and the time it began,
/// which every row it saves is stamped with.
#[derive(Debug)]
pub struct Tx<'c> {
    pub(crate) sql: Transaction<'c>,
    pub(crate) now: Timestamp,
    /// The undo log is recording: started and not yet taken.
    pub(crate) logging: bool,
}

/// The app's database as a [`Store`].
pub struct SqliteStore {
    db: Mutex<Database>,
    clock: Arc<dyn Clock>,
    reads: Arc<AtomicU64>,
}

impl std::fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteStore").finish_non_exhaustive()
    }
}

impl SqliteStore {
    pub fn new(mut db: Database, clock: Arc<dyn Clock>) -> SqliteStore {
        let reads = Arc::new(AtomicU64::new(0));
        count_reads(db.connection(), &reads);
        SqliteStore {
            db: Mutex::new(db),
            clock,
            reads,
        }
    }

    /// How many queries have read the database so far: pages keep to a budget of these,
    /// however many holdings there are.
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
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
            sql: tx,
            now: self.clock.now(),
            logging: false,
        };
        let out = work(&mut repos)?;
        // Tracking never outlives the work that started it; a failed unit rolls it back.
        if repos.logging {
            crate::changes::stop(&repos.sql)?;
        }
        if keep {
            repos.sql.commit().map_err(repo_error)?;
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

/// Whether a statement reads: it starts, after any comments, with `SELECT`, `WITH` or
/// `VALUES`. Statements run by triggers come as `-- TRIGGER ...` and are not queries.
fn is_read(sql: &str) -> bool {
    let mut rest = sql.as_bytes();
    loop {
        rest = rest.trim_ascii_start();
        if let Some(after) = rest.strip_prefix(b"/*") {
            let Some(end) = after.windows(2).position(|w| w == b"*/") else {
                return false;
            };
            rest = &after[end + 2..];
        } else if rest.starts_with(b"--") {
            if rest.starts_with(b"-- TRIGGER") {
                return false;
            }
            let Some(end) = rest.iter().position(|b| *b == b'\n') else {
                return false;
            };
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    [b"select".as_slice(), b"with", b"values"]
        .iter()
        .any(|word| {
            rest.get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
        })
}

/// Counts each query the connection starts.
fn count_reads(conn: &mut Connection, reads: &Arc<AtomicU64>) {
    let reads = Arc::clone(reads);
    let traced = conn.trace_v2(
        TraceEventCodes::SQLITE_TRACE_STMT,
        Some(move |event: TraceEvent<'_>| {
            if let TraceEvent::Stmt(_, sql) = event
                && is_read(sql)
            {
                reads.fetch_add(1, Ordering::Relaxed);
            }
        }),
    );
    // Counting is a check for tests and the performance report; the store works without it,
    // and the tests catch a counter that never counts.
    debug_assert!(traced.is_ok(), "the query counter could not be installed");
}

impl TrialCopy for SqliteStore {
    fn trial_copy(&self) -> Result<SqliteStore, RepoError> {
        let mut db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let mut copy = Database::open_in_memory().map_err(|e| RepoError::Storage(e.to_string()))?;
        {
            let backup = rusqlite::backup::Backup::new(db.connection(), copy.connection())
                .map_err(repo_error)?;
            // In one step, so a writer elsewhere cannot make the copy start over and over.
            match backup.step(-1).map_err(repo_error)? {
                rusqlite::backup::StepResult::Done => {}
                _ => return Err(RepoError::Storage("the database is busy; try again".into())),
            }
        }
        copy.connection()
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(repo_error)?;
        copy.check()
            .map_err(|e| RepoError::Storage(e.to_string()))?;
        Ok(SqliteStore::new(copy, Arc::clone(&self.clock)))
    }
}

#[cfg(test)]
mod tests {
    use super::is_read;

    #[test]
    fn reads_are_told_from_other_statements() {
        for sql in [
            "SELECT 1",
            "  select 1",
            "WITH a AS (SELECT 1) SELECT * FROM a",
            "VALUES (1)",
            "-- note\nSELECT 1",
            "/* note */ SELECT 1",
            "/* a */ -- b\n /* c */select 1",
        ] {
            assert!(is_read(sql), "{sql}");
        }
        for sql in [
            "INSERT INTO t SELECT 1",
            "PRAGMA user_version",
            "BEGIN",
            "-- TRIGGER t",
            "/* never closed SELECT",
            "-- no line end SELECT",
            "SEL",
            "é SELECT",
            "",
        ] {
            assert!(!is_read(sql), "{sql}");
        }
    }
}
