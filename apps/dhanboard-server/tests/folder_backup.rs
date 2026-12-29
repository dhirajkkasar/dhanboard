//! A folder backup of a real database: the copy opens, holds the same rows, and a restored
//! copy is the database again.
#![allow(clippy::unwrap_used)] // a test file

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_adapters::{FolderBackup, Snapshot};
use dhan_ports::{Clock, Offsite};
use dhan_store::{LocalBackup, migrate_from_python};

struct At;

impl Clock for At {
    fn now(&self) -> jiff::Timestamp {
        "2026-12-20T06:30:00Z".parse().unwrap()
    }
}

/// The made-up demo household, as `dhan demo` writes it.
const DEMO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/parity/reference/store/demo.sqlite"
);

fn scratch(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "server-backup-{name}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Rows in each of a few tables, and whether SQLite finds the file sound.
fn rows(path: &Path) -> (String, Vec<i64>) {
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    let counts = ["members", "assets", "transactions", "goals"]
        .iter()
        .map(|t| {
            db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        })
        .collect();
    (check, counts)
}

#[test]
fn a_copy_opens_matches_and_restores() {
    let home = scratch("home");
    let backups = scratch("backups");
    let database = home.join("dhanboard.db");
    migrate_from_python(Path::new(DEMO), &database).unwrap();
    let before = rows(&database);
    assert_eq!(before.0, "ok");
    assert!(before.1[1] > 0, "the demo has holdings");

    let clock: Arc<dyn Clock> = Arc::new(At);
    let local = LocalBackup::new(Some(database.clone()), Arc::clone(&clock));
    let snapshot: Snapshot = Arc::new(move || local.snapshot());
    let copy = FolderBackup::new(backups.clone(), snapshot, clock)
        .back_up(None)
        .unwrap();
    let copied = backups.join(&copy.name);
    assert_eq!(rows(&copied), before);

    // Restored as the README says: the server stopped, the copy over dhanboard.db.
    let restored_home = scratch("restored");
    let restored = restored_home.join("dhanboard.db");
    std::fs::copy(&copied, &restored).unwrap();
    assert_eq!(rows(&restored), before);
    // The server opens it as its own database.
    dhan_store::Database::open(&restored).unwrap();

    for dir in [home, backups, restored_home] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
