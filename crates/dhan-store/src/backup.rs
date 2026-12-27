//! A local copy of the database, taken before the inbox writes to it. Ported from
//! `app/repositories/local_backup.py`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_ports::{Backup, Clock};
use jiff::tz::TimeZone;

/// The copies kept; older ones are removed.
const KEEP: usize = 6;

/// Copies the database file beside it, in `inbox-backups`, readable by this user only.
pub struct LocalBackup {
    path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for LocalBackup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalBackup").finish_non_exhaustive()
    }
}

impl LocalBackup {
    /// `path` is the database file; `None` for a database in memory, which has none.
    pub fn new(path: Option<PathBuf>, clock: Arc<dyn Clock>) -> LocalBackup {
        LocalBackup { path, clock }
    }

    /// Where the copy is, or `None` when there is no database file.
    ///
    /// # Errors
    /// Why no copy was made.
    pub fn take_copy(&self) -> Result<Option<PathBuf>, String> {
        let Some(path) = &self.path else {
            return Ok(None);
        };
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let folder = path
            .parent()
            .unwrap_or(Path::new("."))
            .join("inbox-backups");
        make_private_dir(&folder)?;
        let stem = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let prefix = format!("{stem}.before-inbox-");
        let stamp = self
            .clock
            .now()
            .to_zoned_datetime(TimeZone::system())
            .strftime("%Y%m%d-%H%M%S");
        let target = folder.join(format!("{prefix}{stamp}.db"));
        // A name no one else uses, made new: nothing planted there is followed or reused.
        let nanos = self.clock.now().subsec_nanosecond();
        let unfinished = folder.join(format!(
            "{prefix}{stamp}.{}-{nanos}.tmp",
            std::process::id()
        ));
        create_private_file(&unfinished)?;
        let guard = Unfinished(&unfinished);
        sqlite_copy(&path, &unfinished)?;
        std::fs::rename(&unfinished, &target).map_err(|e| e.to_string())?;
        std::mem::forget(guard);
        let mut old: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with(&prefix) && Path::new(n).extension().is_some_and(|e| e == "db")
                })
            })
            .collect();
        old.sort();
        let extra = old.len().saturating_sub(KEEP);
        for p in old.into_iter().take(extra) {
            std::fs::remove_file(p).map_err(|e| e.to_string())?;
        }
        Ok(Some(target))
    }
}

impl LocalBackup {
    /// The whole database as one file's bytes, for a copy kept elsewhere; `None` for a
    /// database in memory. The copy is made beside the database, readable by this user only,
    /// and removed once read.
    ///
    /// # Errors
    /// Why no copy was made.
    pub fn snapshot(&self) -> Result<Option<Vec<u8>>, String> {
        let Some(path) = &self.path else {
            return Ok(None);
        };
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let folder = path
            .parent()
            .unwrap_or(Path::new("."))
            .join("inbox-backups");
        make_private_dir(&folder)?;
        remove_stale_copies(&folder);
        let nanos = self.clock.now().subsec_nanosecond();
        let unfinished = folder.join(format!("offsite.{}-{nanos}.tmp", std::process::id()));
        create_private_file(&unfinished)?;
        let _guard = Unfinished(&unfinished);
        sqlite_copy(&path, &unfinished)?;
        std::fs::read(&unfinished)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

/// Copies left by a run that was stopped halfway: each is the whole database, so none stays.
/// Only those an hour old, so a copy being made now is left alone.
fn remove_stale_copies(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with("offsite.")
            && (name.ends_with(".tmp") || name.ends_with(".tmp-journal"));
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > std::time::Duration::from_secs(3600));
        if ours && old && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// SQLite's own copy of `src` into the empty file `dst`: it includes changes still in the
/// -wal file, which copying the file would miss.
fn sqlite_copy(src: &Path, dst: &Path) -> Result<(), String> {
    let src =
        rusqlite::Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
    let mut dst = rusqlite::Connection::open(dst).map_err(|e| e.to_string())?;
    let backup = rusqlite::backup::Backup::new(&src, &mut dst).map_err(|e| e.to_string())?;
    // All pages in one step; a writer that holds the file a moment is waited for.
    let mut tries = 0;
    loop {
        match backup.step(-1).map_err(|e| e.to_string())? {
            rusqlite::backup::StepResult::Done => return Ok(()),
            _ if tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => return Err("the database is busy; try again".into()),
        }
    }
}

/// Removes a copy that was not finished, and its journal, when the backup fails.
struct Unfinished<'a>(&'a Path);

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
        let mut journal = self.0.as_os_str().to_owned();
        journal.push("-journal");
        let _ = std::fs::remove_file(journal);
    }
}

#[cfg(unix)]
fn make_private_dir(folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.to_string()),
    }
    // A link, or a folder someone else owns, is not used.
    let meta = std::fs::symlink_metadata(folder).map_err(|e| e.to_string())?;
    let mine = std::fs::metadata(folder.parent().unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?
        .uid();
    if !meta.is_dir() || meta.uid() != mine {
        return Err("the backup folder is not a folder of this user's".into());
    }
    if meta.permissions().mode() & 0o777 != 0o700 {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_private_dir(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> Result<(), String> {
    std::fs::File::create(path)
        .map(drop)
        .map_err(|e| e.to_string())
}

impl Backup for LocalBackup {
    fn take(&self) -> Result<(), String> {
        self.take_copy().map(drop)
    }
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};

    use super::*;
    use crate::{Database, SqliteStore};

    struct Ticking(std::sync::Mutex<Timestamp>);

    impl Clock for Ticking {
        fn now(&self) -> Timestamp {
            let mut t = self.0.lock().expect("lock");
            *t += SignedDuration::from_secs(1);
            *t
        }
    }

    #[test]
    fn keeps_the_last_six_copies() {
        let dir = std::env::temp_dir().join(format!("dhan-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let db = dir.join("tracker.db");
        let clock: Arc<dyn Clock> = Arc::new(Ticking(std::sync::Mutex::new(Timestamp::UNIX_EPOCH)));
        let store = SqliteStore::new(Database::open(&db).expect("db"), Arc::clone(&clock));
        drop(store);
        let backup = LocalBackup::new(Some(db), clock);
        for _ in 0..8 {
            backup.take().expect("copy");
        }
        let copies: Vec<_> = std::fs::read_dir(dir.join("inbox-backups"))
            .expect("folder")
            .collect();
        assert_eq!(copies.len(), 6);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("inbox-backups"))
                .expect("folder")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        assert!(
            LocalBackup::new(
                None,
                Arc::new(Ticking(std::sync::Mutex::new(Timestamp::UNIX_EPOCH)))
            )
            .take_copy()
            .expect("none")
            .is_none()
        );
        std::fs::remove_dir_all(dir).expect("clean");
    }

    #[test]
    fn a_snapshot_is_the_whole_database_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("dhan-snapshot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let db = dir.join("tracker.db");
        let clock: Arc<dyn Clock> = Arc::new(Ticking(std::sync::Mutex::new(Timestamp::UNIX_EPOCH)));
        drop(SqliteStore::new(
            Database::open(&db).expect("db"),
            Arc::clone(&clock),
        ));
        let bytes = LocalBackup::new(Some(db), clock)
            .snapshot()
            .expect("snapshot")
            .expect("a file");
        assert!(bytes.starts_with(b"SQLite format 3\0"));
        let left: Vec<_> = std::fs::read_dir(dir.join("inbox-backups"))
            .expect("folder")
            .collect();
        assert_eq!(left.len(), 0);
        std::fs::remove_dir_all(dir).expect("clean");
    }
}
