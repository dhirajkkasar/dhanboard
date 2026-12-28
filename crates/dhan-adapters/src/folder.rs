//! Copies of the database in a folder the person chose with `BACKUP_DIR`, such as one that
//! iCloud Drive, Dropbox or `OneDrive` keeps in step. Each copy is written whole under a
//! temporary name and then renamed, so the folder never holds half a copy; the newest
//! [`KEEP`] are kept, and only files with Dhanboard's own backup name are ever deleted.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_ports::{Clock, Offsite, OffsiteCopy, OffsiteError, OffsitePlace, OffsiteStatus};
use jiff::tz::TimeZone;

use crate::drive::Snapshot;

/// How many copies are kept.
pub const KEEP: usize = 6;
/// The start of a copy's name; the rest is `YYYY-MM-DDTHH-MM-SS.db`.
const PREFIX: &str = "dhanboard_backup_";
const SUFFIX: &str = ".db";

/// Copies of the database in a folder on this computer.
pub struct FolderBackup {
    folder: PathBuf,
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
            snapshot,
            clock,
        }
    }

    fn shown(&self) -> String {
        self.folder.display().to_string()
    }

    /// Why no copy can go to the folder now, if anything stops it.
    fn unusable(&self) -> Option<String> {
        match std::fs::metadata(&self.folder) {
            Ok(m) if m.is_dir() => None,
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
    fn write(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let temporary = self.folder.join(format!(".{name}.part"));
        let written = write_private(&temporary, bytes)
            .and_then(|()| std::fs::rename(&temporary, self.folder.join(name)));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }

    /// Deletes all but the newest [`KEEP`] copies; anything else in the folder is left alone.
    fn prune(&self) -> std::io::Result<()> {
        let mut copies: Vec<String> = std::fs::read_dir(&self.folder)?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| is_copy_name(n))
            .collect();
        // The name holds the time, so name order is age order.
        copies.sort();
        let old = copies.len().saturating_sub(KEEP);
        for name in &copies[..old] {
            std::fs::remove_file(self.folder.join(name))?;
        }
        Ok(())
    }
}

/// A file only its owner can read and write: a copy holds the whole database.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `dhanboard_backup_YYYY-MM-DDTHH-MM-SS.db` and nothing else.
fn is_copy_name(name: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(SUFFIX))
    else {
        return false;
    };
    let shape = "0000-00-00T00-00-00";
    stamp.len() == shape.len()
        && stamp.bytes().zip(shape.bytes()).all(|(c, s)| {
            if s == b'0' {
                c.is_ascii_digit()
            } else {
                c == s
            }
        })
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
        Err(OffsiteError::NotSetUp(
            "Backups go to the folder in BACKUP_DIR, which needs no sign-in.".into(),
        ))
    }

    fn finish_sign_in(&self, _state: &str, _code: &str) -> Result<Option<String>, OffsiteError> {
        Err(OffsiteError::NotSetUp(
            "Backups go to the folder in BACKUP_DIR, which needs no sign-in.".into(),
        ))
    }

    fn back_up(&self, folder: Option<&str>) -> Result<OffsiteCopy, OffsiteError> {
        if folder.is_some_and(|f| !f.trim().is_empty()) {
            return Err(OffsiteError::NotSetUp(
                "Backups go only to the folder in BACKUP_DIR; another folder cannot be asked for."
                    .into(),
            ));
        }
        if let Some(why) = self.unusable() {
            return Err(OffsiteError::Failed(why));
        }
        let bytes = (self.snapshot)()
            .map_err(|e| OffsiteError::Failed(format!("The database could not be copied: {e}")))?
            .ok_or_else(|| {
                OffsiteError::Failed("A database kept in memory has no file to copy.".into())
            })?;
        let stamp = self
            .clock
            .now()
            .to_zoned_datetime(TimeZone::system())
            .strftime("%Y-%m-%dT%H-%M-%S")
            .to_string();
        let name = format!("{PREFIX}{stamp}{SUFFIX}");
        self.write(&name, &bytes).map_err(|e| {
            OffsiteError::Failed(format!(
                "The backup could not be written to {}: {e}",
                self.shown()
            ))
        })?;
        self.prune().map_err(|e| {
            OffsiteError::Failed(format!(
                "The backup {name} was made, but older ones could not be removed from {}: {e}",
                self.shown()
            ))
        })?;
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
        assert!(is_copy_name("dhanboard_backup_2026-12-20T12-00-00.db"));
        for other in [
            "dhanboard_backup_2026-12-20T12-00-00.db.gz",
            "dhanboard_backup_2026-12-20T12-00.db",
            "dhanboard_backup_2026-12-20 12-00-00.db",
            "xdhanboard_backup_2026-12-20T12-00-00.db",
            ".dhanboard_backup_2026-12-20T12-00-00.db.part",
            "dhanboard.db",
        ] {
            assert!(!is_copy_name(other), "{other}");
        }
    }
}
