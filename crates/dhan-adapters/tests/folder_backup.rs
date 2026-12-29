//! Copies of the database in a folder of the person's choosing (`BACKUP_DIR`): written whole
//! under a temporary name and then renamed, the newest six kept, nothing else touched.
#![allow(clippy::unwrap_used)] // a test file

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_adapters::{FolderBackup, Snapshot, backup_folders};
use dhan_ports::{Clock, Offsite, OffsiteError, OffsitePlace};

struct At(&'static str);

impl Clock for At {
    fn now(&self) -> jiff::Timestamp {
        self.0.parse().unwrap()
    }
}

/// A new empty folder of this test's own.
fn scratch(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "folder-backup-{name}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

const DATABASE: &[u8] = b"SQLite format 3\0 made-up pages of a made-up household";

fn snapshot_of(bytes: &'static [u8]) -> Snapshot {
    Arc::new(move || Ok(Some(bytes.to_vec())))
}

fn backup(folder: &Path, at: &'static str, snapshot: Snapshot) -> FolderBackup {
    FolderBackup::new(folder.to_path_buf(), snapshot, Arc::new(At(at)))
}

/// The names in `folder`, sorted.
fn names(folder: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

fn is_backup_name(name: &str) -> bool {
    name.starts_with("dhanboard_backup_")
        && name.contains('Z')
        && Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("db"))
}

#[test]
fn a_copy_is_the_database_as_it_is() {
    let folder = scratch("copy");
    let copy = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert!(is_backup_name(&copy.name), "{}", copy.name);
    assert_eq!(copy.place, OffsitePlace::Folder);
    assert_eq!(copy.folder, folder.display().to_string());
    let written = folder.join(&copy.name);
    assert_eq!(copy.file_id, written.display().to_string());
    assert_eq!(std::fs::read(&written).unwrap(), DATABASE);
    // Only the copy: no temporary file is left behind.
    assert_eq!(names(&folder), std::slice::from_ref(&copy.name));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&written).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "a copy holds the whole database");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_newest_six_are_kept_and_nothing_else_is_touched() {
    let folder = scratch("prune");
    for day in 1..=8 {
        std::fs::write(
            folder.join(format!("dhanboard_backup_2026-11-{day:02}T10-00-00Z.db")),
            b"old",
        )
        .unwrap();
    }
    let others = [
        "notes.txt",
        "dhanboard.db",
        "dhanboard_backup_2020-01-01T00-00-00Z.db.gz",
        "dhanboard_backup_2020-01-01T00-00-00Z.db.old",
        "dhanboard_backup_2020-01-01T00-00-00.db",
        "my dhanboard_backup_2020-01-01T00-00-00Z.db",
    ];
    for other in others {
        std::fs::write(folder.join(other), b"keep me").unwrap();
    }
    std::fs::create_dir(folder.join("dhanboard_backup_2019-01-01T00-00-00Z.db")).unwrap();
    let copy = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    let kept: Vec<String> = names(&folder)
        .into_iter()
        .filter(|n| is_backup_name(n) && folder.join(n).is_file())
        .collect();
    assert_eq!(kept.len(), 6, "{kept:?}");
    assert_eq!(kept.last(), Some(&copy.name));
    assert!(!kept.contains(&"dhanboard_backup_2026-11-03T10-00-00Z.db".to_owned()));
    assert!(kept.contains(&"dhanboard_backup_2026-11-04T10-00-00Z.db".to_owned()));
    for other in others {
        assert_eq!(
            std::fs::read(folder.join(other)).unwrap(),
            b"keep me",
            "{other}"
        );
    }
    assert!(
        folder
            .join("dhanboard_backup_2019-01-01T00-00-00Z.db")
            .is_dir()
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_missing_folder_is_a_clear_error_and_nothing_is_made() {
    let parent = scratch("missing");
    let folder = parent.join("not-there");
    let b = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE));
    let e = b.back_up(None).unwrap_err();
    let OffsiteError::Failed(why) = &e else {
        panic!("{e:?}");
    };
    assert!(why.contains("BACKUP_DIR"), "{why}");
    assert!(why.contains(&folder.display().to_string()), "{why}");
    assert!(!folder.exists(), "the folder is never made");
    // It stays set up, so the schedule tries again; the status says what is wrong.
    let status = b.status();
    assert!(status.configured && status.signed_in);
    assert!(status.message.unwrap().contains("BACKUP_DIR"));
    std::fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn a_file_where_the_folder_should_be_is_refused() {
    let parent = scratch("notafolder");
    let file = parent.join("backups");
    std::fs::write(&file, b"a file").unwrap();
    let e = backup(&file, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap_err();
    assert!(e.to_string().contains("not a folder"), "{e}");
    assert_eq!(std::fs::read(&file).unwrap(), b"a file");
    std::fs::remove_dir_all(&parent).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_written_to_is_a_clear_error() {
    use std::os::unix::fs::PermissionsExt;
    let folder = scratch("readonly");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
    // Someone who may write anywhere (root, as in some containers) cannot test this.
    let probe = folder.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        std::fs::remove_file(&probe).unwrap();
    } else {
        let e = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
            .back_up(None)
            .unwrap_err();
        assert!(e.to_string().contains("could not be written"), "{e}");
        assert_eq!(names(&folder), Vec::<String>::new());
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn no_half_written_file_is_left_when_the_copy_fails() {
    let folder = scratch("half");
    // The database cannot be read: nothing is written.
    let failing: Snapshot = Arc::new(|| Err("disk I/O error".into()));
    let e = backup(&folder, "2026-12-20T06:30:00Z", failing)
        .back_up(None)
        .unwrap_err();
    assert!(e.to_string().contains("disk I/O error"), "{e}");
    assert_eq!(names(&folder), Vec::<String>::new());
    // The rename fails (something already has the copy's name): the temporary file goes.
    let first = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    std::fs::remove_file(folder.join(&first.name)).unwrap();
    std::fs::create_dir(folder.join(&first.name)).unwrap();
    std::fs::write(folder.join(&first.name).join("inside"), b"x").unwrap();
    let e = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap_err();
    assert!(e.to_string().contains("could not be written"), "{e}");
    assert_eq!(names(&folder), std::slice::from_ref(&first.name));
    assert!(folder.join(&first.name).is_dir());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_request_cannot_choose_where_files_are_written() {
    let folder = scratch("chosen");
    let elsewhere = scratch("elsewhere");
    let e = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(Some(&elsewhere.display().to_string()))
        .unwrap_err();
    assert!(matches!(e, OffsiteError::NotSetUp(_)), "{e:?}");
    assert_eq!(names(&folder), Vec::<String>::new());
    assert_eq!(names(&elsewhere), Vec::<String>::new());
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::remove_dir_all(&elsewhere).unwrap();
}

#[test]
fn there_is_no_sign_in_and_the_status_names_the_folder() {
    let folder = scratch("status");
    let b = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE));
    let status = b.status();
    assert!(status.configured && status.signed_in);
    assert_eq!(status.place, OffsitePlace::Folder);
    assert_eq!(status.folder, folder.display().to_string());
    assert_eq!(status.message, None);
    assert!(matches!(
        b.sign_in_at("http://127.0.0.1:8000/oauth/google"),
        Err(OffsiteError::NotSetUp(_))
    ));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn copies_made_later_sort_later() {
    let folder = scratch("order");
    let early = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    let late = backup(&folder, "2026-12-21T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert!(early.name < late.name);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn copies_are_named_in_utc() {
    let folder = scratch("utc");
    let copy = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert_eq!(copy.name, "dhanboard_backup_2026-12-20T06-30-00Z.db");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_copy_just_made_is_never_pruned() {
    // Six copies that sort after this one, as after the clock was set back.
    let folder = scratch("newest");
    for day in 21..=26 {
        std::fs::write(
            folder.join(format!("dhanboard_backup_2026-12-{day}T10-00-00Z.db")),
            b"old",
        )
        .unwrap();
    }
    let copy = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert_eq!(std::fs::read(folder.join(&copy.name)).unwrap(), DATABASE);
    let kept = names(&folder);
    assert_eq!(kept.len(), 6, "{kept:?}");
    assert!(!kept.contains(&"dhanboard_backup_2026-12-21T10-00-00Z.db".to_owned()));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_named_like_a_copy_is_left_alone() {
    let folder = scratch("link");
    let outside = scratch("outside");
    let target = outside.join("precious.db");
    std::fs::write(&target, b"precious").unwrap();
    for day in 1..=7 {
        std::os::unix::fs::symlink(
            &target,
            folder.join(format!("dhanboard_backup_2026-11-{day:02}T10-00-00Z.db")),
        )
        .unwrap();
    }
    backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"precious");
    assert_eq!(names(&folder).len(), 8, "the links stay");
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
}

#[test]
fn a_temporary_file_left_by_a_stopped_run_is_removed_once_old() {
    let folder = scratch("stale");
    let stale = folder.join(".dhanboard_backup_2026-11-01T10-00-00Z.db.part");
    std::fs::write(&stale, b"half a database").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(2);
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let fresh = folder.join(".dhanboard_backup_2026-11-02T10-00-00Z.db.part");
    std::fs::write(&fresh, b"being written now").unwrap();
    backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap();
    assert!(!stale.exists(), "an hour-old half copy goes");
    assert!(fresh.exists(), "a half copy being written now stays");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_temporary_name_already_taken_is_not_removed() {
    let folder = scratch("taken");
    let taken = folder.join(".dhanboard_backup_2026-12-20T06-30-00Z.db.part");
    std::fs::write(&taken, b"not ours").unwrap();
    let e = backup(&folder, "2026-12-20T06:30:00Z", snapshot_of(DATABASE))
        .back_up(None)
        .unwrap_err();
    assert!(e.to_string().contains("could not be written"), "{e}");
    assert_eq!(std::fs::read(&taken).unwrap(), b"not ours");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_folders_offered_are_those_that_are_there() {
    let home = scratch("home");
    assert_eq!(backup_folders(&home), []);
    for there in [
        "Documents",
        "Library/Mobile Documents/com~apple~CloudDocs",
        "Library/CloudStorage/OneDrive-Personal",
        "Library/CloudStorage/GoogleDrive-someone@example.com/My Drive",
    ] {
        std::fs::create_dir_all(home.join(there)).unwrap();
    }
    // A file with the name is not a folder.
    std::fs::write(home.join("Dropbox"), "x").unwrap();
    let found = backup_folders(&home);
    let keys: Vec<_> = found.iter().map(|f| f.key).collect();
    assert_eq!(
        keys,
        ["icloud", "google_drive_app", "onedrive", "documents"]
    );
    assert_eq!(
        found[3].folder,
        home.join("Documents").join("Dhanboard backups")
    );
    // Looking makes nothing.
    assert!(found.iter().all(|f| !f.folder.exists()));
}

#[test]
fn an_offered_folder_is_made_at_the_first_copy() {
    let home = scratch("made");
    let folder = home.join("Documents").join("Dhanboard backups");
    let offered = |at| {
        let clock = Arc::new(At(at));
        FolderBackup::found(folder.clone(), snapshot_of(DATABASE), clock)
    };
    // The folder it goes in is not there: nothing is made, and it says why.
    let b = offered("2026-12-20T06:30:00Z");
    assert!(b.status().message.unwrap().contains("Choose another place"));
    assert!(matches!(b.back_up(None), Err(OffsiteError::Failed(_))));
    assert!(!home.join("Documents").exists());

    std::fs::create_dir(home.join("Documents")).unwrap();
    assert_eq!(b.status().message, None);
    assert!(!folder.exists());
    b.back_up(None).unwrap();
    offered("2026-12-21T06:30:00Z").back_up(None).unwrap();
    assert_eq!(names(&folder).len(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    // A request still cannot name a folder.
    assert!(matches!(
        b.back_up(Some("/elsewhere")),
        Err(OffsiteError::NotSetUp(_))
    ));
}
