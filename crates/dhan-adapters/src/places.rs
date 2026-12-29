//! The folders on this computer a backup can go to, so that nobody types a path: those of
//! iCloud Drive, Dropbox, `OneDrive` and Google Drive's own app, when they are there, and
//! Documents.

use std::path::{Path, PathBuf};

/// The folder made for the copies inside the one found.
const OURS: &str = "Dhanboard backups";

/// A folder that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundFolder {
    /// What the choice is kept as.
    pub key: &'static str,
    pub name: &'static str,
    /// Dhanboard's own folder in it, which may not be there yet.
    pub folder: PathBuf,
}

/// The first of `candidates` that is a folder.
fn first(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|c| c.is_dir())
}

/// macOS keeps the folders of cloud apps here, as `Dropbox` or `OneDrive-Personal`.
fn cloud_storage(home: &Path, starts: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home.join("Library/CloudStorage")) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(starts))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// The folders found in `home`, those kept off this computer first.
pub fn backup_folders(home: &Path) -> Vec<FoundFolder> {
    let google = cloud_storage(home, "GoogleDrive")
        .into_iter()
        .map(|d| d.join("My Drive"));
    let with = |name: &str| {
        let mut all = vec![home.join(name)];
        all.extend(cloud_storage(home, name));
        all
    };
    [
        (
            "icloud",
            "iCloud Drive",
            first([home.join("Library/Mobile Documents/com~apple~CloudDocs")]),
        ),
        ("google_drive_app", "Google Drive", first(google)),
        ("dropbox", "Dropbox", first(with("Dropbox"))),
        ("onedrive", "OneDrive", first(with("OneDrive"))),
        (
            "documents",
            "Documents, on this computer",
            first([home.join("Documents")]),
        ),
    ]
    .into_iter()
    .filter_map(|(key, name, folder)| {
        Some(FoundFolder {
            key,
            name,
            folder: folder?.join(OURS),
        })
    })
    .collect()
}
