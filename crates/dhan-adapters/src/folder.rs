//! Copies of the database in a folder the person chose with `BACKUP_DIR`, such as one that
//! iCloud Drive, Dropbox or `OneDrive` keeps in step. Each copy is written whole under a
//! temporary name and then renamed, so the folder never holds half a copy; the newest
//! [`KEEP`] are kept, and only files with Dhanboard's own backup name are ever deleted.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dhan_ports::{Clock, Offsite, OffsiteCopy, OffsiteError, OffsitePlace, OffsiteStatus};

use crate::drive::Snapshot;

/// How many copies are kept.
pub const KEEP: usize = 6;
/// A copy's name: the prefix, the time in UTC as `YYYY-MM-DDTHH-MM-SSZ`, and `.db`. UTC, so
/// that name order is time order whatever the time zone or a clock change.
const PREFIX: &str = "dhanboard_backup_";
const SUFFIX: &str = ".db";
/// A copy being written: `.` + its name + this.
const UNFINISHED: &str = ".part";
/// How old a copy being written must be before it counts as left by a stopped run.
const STALE: Duration = Duration::from_hours(1);

/// Copies of the database in a folder on this computer.
pub struct FolderBackup {
    folder: PathBuf,
    /// The folder was found by the app, not named in `BACKUP_DIR`: it is made when missing.
    found: bool,
    snapshot: Snapshot,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for FolderBackup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderBackup")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

impl FolderBackup {
    /// `folder` is `BACKUP_DIR`: a full path to a folder that is already there.
    pub fn new(folder: PathBuf, snapshot: Snapshot, clock: Arc<dyn Clock>) -> FolderBackup {
        FolderBackup {
            folder,
            found: false,
            snapshot,
            clock,
        }
    }

    /// `folder` is one the app offers itself (see [`crate::backup_folders`]). It is made at
    /// the first copy; the folder it goes in must be there.
    pub fn found(folder: PathBuf, snapshot: Snapshot, clock: Arc<dyn Clock>) -> FolderBackup {
        FolderBackup {
            found: true,
            ..FolderBackup::new(folder, snapshot, clock)
        }
    }

    /// What a sign-in is answered with: a folder needs none.
    fn no_sign_in(&self) -> &'static str {
        if self.found {
            "Backups go to a folder, which needs no sign-in."
        } else {
            "Backups go to the folder in BACKUP_DIR, which needs no sign-in."
        }
    }

    fn shown(&self) -> String {
        self.folder.display().to_string()
    }

    /// Why no copy can go to the folder now, if anything stops it.
    fn unusable(&self) -> Option<String> {
        match std::fs::metadata(&self.folder) {
            Ok(m) if m.is_dir() => None,
            Err(_) if self.found => match self.folder.parent() {
                Some(parent) if parent.is_dir() => None,
                _ => Some(format!(
                    "The folder for backups cannot be made, because the one it goes in is not there: {}. Choose another place.",
                    self.shown()
                )),
            },
            Ok(_) if self.found => Some(format!(
                "There is a file where the backup folder should be: {}. Rename it, or choose another place.",
                self.shown()
            )),
            Ok(_) => Some(format!(
                "BACKUP_DIR is not a folder: {}. Set it to a folder that is there.",
                self.shown()
            )),
            Err(_) => Some(format!(
                "The backup folder in BACKUP_DIR is not there: {}. Make it, or set BACKUP_DIR to a folder that is there; the next backup tries again.",
                self.shown()
            )),
        }
    }

    /// Writes `bytes` as `name` in the folder: first under a temporary name, then renamed.
    /// A temporary file this run did not make is never removed.
    fn write(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let temporary = self.folder.join(format!(".{name}{UNFINISHED}"));
        let mut file = private_new_file(&temporary)?;
        let written = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                std::fs::rename(&temporary, self.folder.join(name))
            });
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }

    /// Deletes all but the newest [`KEEP`] copies, never `made`, the one just written; and
    /// copies left half-written by a run that was stopped, once an hour old. Anything else in
    /// the folder is left alone. A copy that cannot be removed is logged, not an error: the
    /// new copy was made.
    fn prune(&self, made: &str) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return;
        };
        let mut copies = Vec::new();
        for entry in entries.flatten() {
            // Not a link or a folder, whatever its name.
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if is_copy_name(&name) && name != made {
                copies.push(name);
            } else if is_unfinished_name(&name) && older_than(&entry, STALE) {
                remove(&entry.path());
            }
        }
        for name in to_prune(copies) {
            remove(&self.folder.join(name));
        }
    }
}

/// The older copies beyond those kept, given every copy but the one just made.
fn to_prune(mut others: Vec<String>) -> Vec<String> {
    // Name order is age order; the copy just made is one of the [`KEEP`].
    others.sort();
    let old = others.len().saturating_sub(KEEP - 1);
    others.truncate(old);
    others
}

fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        tracing::warn!(file = %path.display(), error = %e, "an old backup could not be removed");
    }
}

fn older_than(entry: &std::fs::DirEntry, age: Duration) -> bool {
    entry
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|a| a > age)
}

/// Makes the folder, for its owner only, unless it is there.
fn private_folder(path: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets the mode"))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        made => made,
    }
}

/// A new file only its owner can read and write: a copy holds the whole database. A file
/// already there is an error, never opened.
fn private_new_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// `dhanboard_backup_YYYY-MM-DDTHH-MM-SSZ.db` and nothing else.
fn is_copy_name(name: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(SUFFIX))
    else {
        return false;
    };
    let shape = "0000-00-00T00-00-00Z";
    stamp.len() == shape.len()
        && stamp.bytes().zip(shape.bytes()).all(|(c, s)| {
            if s == b'0' {
                c.is_ascii_digit()
            } else {
                c == s
            }
        })
}

/// `.` + a copy's name + `.part`.
fn is_unfinished_name(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|n| n.strip_suffix(UNFINISHED))
        .is_some_and(is_copy_name)
}

impl Offsite for FolderBackup {
    fn status(&self) -> OffsiteStatus {
        // There is no sign-in: the schedule makes copies by itself, and one that fails
        // because the folder has gone is tried again, as a failed Drive backup is.
        OffsiteStatus {
            place: OffsitePlace::Folder,
            configured: true,
            signed_in: true,
            message: self.unusable(),
            folder: self.shown(),
            account: None,
        }
    }

    fn sign_in_at(&self, _return_to: &str) -> Result<String, OffsiteError> {
        Err(OffsiteError::NotSetUp(self.no_sign_in().into()))
    }

    fn finish_sign_in(&self, _state: &str, _code: &str) -> Result<Option<String>, OffsiteError> {
        Err(OffsiteError::NotSetUp(self.no_sign_in().into()))
    }

    fn back_up(&self, folder: Option<&str>) -> Result<OffsiteCopy, OffsiteError> {
        if folder.is_some_and(|f| !f.trim().is_empty()) {
            return Err(OffsiteError::NotSetUp(
                if self.found {
                    "Backups go only to the place chosen on the Backup page; another folder cannot be asked for."
                } else {
                    "Backups go only to the folder in BACKUP_DIR; another folder cannot be asked for."
                }
                .into(),
            ));
        }
        if let Some(why) = self.unusable() {
            return Err(OffsiteError::Failed(why));
        }
        if self.found
            && let Err(e) = private_folder(&self.folder)
        {
            return Err(OffsiteError::Failed(format!(
                "The backup folder could not be made: {}: {e}",
                self.shown()
            )));
        }
        let bytes = (self.snapshot)()
            .map_err(|e| OffsiteError::Failed(format!("The database could not be copied: {e}")))?
            .ok_or_else(|| {
                OffsiteError::Failed("A database kept in memory has no file to copy.".into())
            })?;
        let stamp = self.clock.now().strftime("%Y-%m-%dT%H-%M-%SZ").to_string();
        let name = format!("{PREFIX}{stamp}{SUFFIX}");
        self.write(&name, &bytes).map_err(|e| {
            OffsiteError::Failed(format!(
                "The backup could not be written to {}: {e}",
                self.shown()
            ))
        })?;
        self.prune(&name);
        Ok(OffsiteCopy {
            place: OffsitePlace::Folder,
            folder: self.shown(),
            file_id: self.folder.join(&name).display().to_string(),
            name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dhanboards_own_names_are_copies() {
        assert!(is_copy_name("dhanboard_backup_2026-12-20T12-00-00Z.db"));
        for other in [
            "dhanboard_backup_2026-12-20T12-00-00Z.db.gz",
            "dhanboard_backup_2026-12-20T12-00-00.db",
            "dhanboard_backup_2026-12-20T12-00Z.db",
            "dhanboard_backup_2026-12-20 12-00-00Z.db",
            "xdhanboard_backup_2026-12-20T12-00-00Z.db",
            ".dhanboard_backup_2026-12-20T12-00-00Z.db.part",
            "dhanboard.db",
        ] {
            assert!(!is_copy_name(other), "{other}");
        }
        assert!(is_unfinished_name(
            ".dhanboard_backup_2026-12-20T12-00-00Z.db.part"
        ));
        assert!(!is_unfinished_name(".dhanboard.db.part"));
    }

    #[test]
    fn five_others_are_kept_beside_the_new_copy() {
        let others: Vec<String> = (1..=7)
            .map(|d| format!("dhanboard_backup_2026-11-0{d}T10-00-00Z.db"))
            .collect();
        assert_eq!(
            to_prune(others),
            [
                "dhanboard_backup_2026-11-01T10-00-00Z.db",
                "dhanboard_backup_2026-11-02T10-00-00Z.db"
            ]
        );
        assert_eq!(to_prune(vec!["a".into(); 5]), Vec::<String>::new());
    }
}
