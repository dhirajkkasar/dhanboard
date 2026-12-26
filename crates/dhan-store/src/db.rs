//! Opening a database and keeping its schema up to date.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension};

use crate::error::StoreError;
use crate::file::create_private;

/// The schema's changes, in order. A database records how many it has had in
/// `PRAGMA user_version`; opening it applies the rest.
const MIGRATIONS: &[(&str, &str)] = &[("0001_schema", include_str!("migrations/0001_schema.sql"))];

/// The schema version this build writes.
#[allow(clippy::cast_possible_wrap)] // a handful of migrations
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Every table of the schema, in alphabetical order.
pub const TABLES: [&str; 19] = [
    "assets",
    "cas_snapshots",
    "deposits",
    "family_info",
    "goal_allocations",
    "goals",
    "import_batches",
    "import_changes",
    "inbox_files",
    "inbox_messages",
    "itr_returns",
    "loss_carryforwards",
    "members",
    "portfolio_snapshots",
    "settings",
    "tax_payments",
    "tax_years",
    "transactions",
    "valuations",
];

/// An open Dhanboard database.
#[derive(Debug)]
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens the database at `path`, making it if there is none, and brings its schema up to
    /// date.
    ///
    /// # Errors
    /// [`StoreError::Python`] for a database of the Python app, [`StoreError::Foreign`] for
    /// another file, [`StoreError::Newer`] for one written by a newer Dhanboard.
    pub fn open(path: &Path) -> Result<Database, StoreError> {
        // A new file is made readable by its owner alone; SQLite gives its journal files
        // the same rights. A link at the path is not followed.
        create_private(path, false)?;
        // SQLite refuses a path with any link in it (macOS's /var is one), so the folder is
        // resolved first; a link in place of the file itself is still refused.
        let folder = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => std::fs::canonicalize(p)?,
            _ => std::env::current_dir()?,
        };
        let path = folder.join(path.file_name().ok_or(StoreError::Foreign)?);
        let flags = OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let db = Database::ready(Connection::open_with_flags(&path, flags)?)?;
        // Only once the file is known to be Dhanboard's: another program's is left as it was.
        db.conn.pragma_update(None, "journal_mode", "WAL")?;
        db.conn.pragma_update(None, "synchronous", "NORMAL")?;
        Ok(db)
    }

    /// A new database in memory, for tests and trial imports.
    ///
    /// # Errors
    /// Only if SQLite cannot start.
    pub fn open_in_memory() -> Result<Database, StoreError> {
        Database::ready(Connection::open_in_memory()?)
    }

    fn ready(mut conn: Connection) -> Result<Database, StoreError> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // Views and triggers of any database attached later run no functions with side effects.
        conn.pragma_update(None, "trusted_schema", "OFF")?;
        upgrade(&mut conn)
            .and_then(|()| check_schema(&conn))
            .map_err(|e| match e {
                StoreError::Sqlite(ref s)
                    if s.sqlite_error_code() == Some(ErrorCode::NotADatabase) =>
                {
                    StoreError::Foreign
                }
                other => other,
            })?;
        Ok(Database { conn })
    }

    /// The schema version the database is at.
    ///
    /// # Errors
    /// Only if SQLite cannot read it.
    /// Checks the schema is this app's own, as opening does.
    ///
    /// # Errors
    /// When it is another program's, newer, or altered.
    pub fn check(&self) -> Result<(), StoreError> {
        check_schema(&self.conn)
    }

    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// The tables the database holds, in alphabetical order.
    ///
    /// # Errors
    /// Only if SQLite cannot read its schema.
    pub fn tables(&self) -> Result<Vec<String>, StoreError> {
        let mut query = self.conn.prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let names = query.query_map([], |r| r.get(0))?;
        Ok(names.collect::<Result<_, _>>()?)
    }

    pub(crate) fn connection(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

/// Every table, index, trigger and view, with the SQL that made it.
type Schema = Vec<(String, String, Option<String>)>;

fn schema_of(conn: &Connection) -> Result<Schema, StoreError> {
    let mut query = conn.prepare(
        "SELECT type, name, sql FROM main.sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
    )?;
    let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The schema exactly as this build's migrations make it: a database whose tables, triggers
/// or views were changed elsewhere could make the app run SQL it never wrote.
fn check_schema(conn: &Connection) -> Result<(), StoreError> {
    static EXPECTED: std::sync::OnceLock<Result<Schema, String>> = std::sync::OnceLock::new();
    let expected = EXPECTED.get_or_init(|| {
        let mut fresh = Connection::open_in_memory().map_err(|e| e.to_string())?;
        upgrade(&mut fresh).map_err(|e| e.to_string())?;
        schema_of(&fresh).map_err(|e| e.to_string())
    });
    match expected {
        Ok(expected) if *expected == schema_of(conn)? => Ok(()),
        Ok(_) => Err(StoreError::Altered),
        Err(e) => Err(StoreError::Migrate(e.clone())),
    }
}

/// Applies the migrations the database has not had, all in one transaction.
fn upgrade(conn: &mut Connection) -> Result<(), StoreError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(StoreError::Newer {
            found: version,
            known: SCHEMA_VERSION,
        });
    }
    if version == 0 {
        let python: Option<String> = tx
            .query_row(
                "SELECT name FROM sqlite_schema WHERE name = 'alembic_version'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if python.is_some() {
            return Err(StoreError::Python);
        }
        let objects: i64 = tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        if objects > 0 {
            return Err(StoreError::Foreign);
        }
    }
    let done = usize::try_from(version).unwrap_or(0);
    for (n, (_, sql)) in MIGRATIONS.iter().enumerate().skip(done) {
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(n + 1).unwrap_or(i64::MAX),
        )?;
    }
    tx.commit()?;
    Ok(())
}
