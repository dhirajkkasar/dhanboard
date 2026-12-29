//! SQLite storage: schema, migrations, repositories, unit of work, portfolio reader, change log.
//!
//! [`Database`] opens a Dhanboard database and brings its schema up to date.
//! [`migrate_from_python`] copies a database of the Python app into a new one, once.
//! [`SqliteStore`] is the app's [`dhan_ports::Store`]: every repository, one transaction per
//! piece of work, and the undo log of imports.

mod changes;
mod db;
mod demo;
mod error;
mod file;
mod python;
mod repos;
mod sql;
mod store;
mod time;

mod backup;
pub use backup::LocalBackup;
pub use db::{Database, SCHEMA_VERSION, TABLES};
pub use demo::{renew_demo, write_demo};
pub use error::StoreError;
pub use python::{MigrateReport, PYTHON_HEAD, migrate_from_python};
pub use store::{SqliteStore, Tx};
pub use time::{format_utc, parse_utc};
