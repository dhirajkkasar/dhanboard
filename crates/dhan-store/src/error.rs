//! What can go wrong in storage. Messages name tables and columns, never the values in them.

/// A storage error.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "this database was written by a newer Dhanboard (schema {found}; this version knows up to {known}); update Dhanboard"
    )]
    Newer { found: i64, known: i64 },
    #[error(
        "this is a database of the Python app; copy it into a new Dhanboard database with `dhan migrate`"
    )]
    Python,
    #[error("this file is not a Dhanboard database")]
    Foreign,
    #[error(
        "this Dhanboard database's tables were changed outside Dhanboard; restore a backup or copy the data again"
    )]
    Altered,
    #[error("{0}")]
    Migrate(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}
