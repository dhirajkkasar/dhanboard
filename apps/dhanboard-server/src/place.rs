//! Where the settings and the database are when nothing names them: in the folder the server
//! starts in or beside the program, as before, when they are there already; and otherwise in
//! the system's usual folder for an app's data, so that it does not matter where the app was
//! unpacked or how it was started. An existing database is never moved, copied or replaced.

use std::path::{Path, PathBuf};

const DATABASE: &str = "dhanboard.db";
const SETTINGS: &str = ".env";

/// The folders looked in, in this order.
#[derive(Debug, Default)]
pub(crate) struct Folders {
    /// Where the server was started.
    pub started_in: Option<PathBuf>,
    /// Where the program is.
    pub beside: Option<PathBuf>,
    /// The system's folder for this app's data, which may not be there yet.
    pub usual: Option<PathBuf>,
}

impl Folders {
    pub(crate) fn here() -> Folders {
        Folders {
            started_in: std::env::current_dir().ok(),
            beside: std::env::current_exe()
                .ok()
                .and_then(|p| p.canonicalize().ok())
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            usual: usual(|name| std::env::var_os(name).map(PathBuf::from)),
        }
    }

    /// Those that already hold a file of this name.
    fn holding(&self, name: &str) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = Vec::new();
        for folder in [&self.started_in, &self.beside, &self.usual]
            .into_iter()
            .flatten()
        {
            let file = folder.join(name);
            if file.is_file() && !found.contains(&file) {
                found.push(file);
            }
        }
        found
    }

    /// The settings file, if there is one.
    pub(crate) fn settings(&self) -> Option<PathBuf> {
        self.holding(SETTINGS).into_iter().next()
    }

    /// The database to open: the first that is there, or a new one in the usual folder.
    /// Also the others found, which are left alone.
    pub(crate) fn database(&self) -> (PathBuf, Vec<PathBuf>) {
        let mut found = self.holding(DATABASE).into_iter();
        if let Some(first) = found.next() {
            return (first, found.collect());
        }
        let folder = self.usual.as_ref().or(self.started_in.as_ref());
        (
            folder.map_or_else(|| PathBuf::from(DATABASE), |f| f.join(DATABASE)),
            Vec::new(),
        )
    }
}

/// The system's folder for this app's data. Only a full path is taken.
fn usual(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let full = |name: &str| var(name).filter(|p| p.is_absolute());
    if cfg!(windows) {
        full("LOCALAPPDATA").map(|p| p.join("Dhanboard"))
    } else if cfg!(target_os = "macos") {
        full("HOME").map(|p| p.join("Library/Application Support/Dhanboard"))
    } else {
        full("XDG_DATA_HOME")
            .or_else(|| full("HOME").map(|p| p.join(".local/share")))
            .map(|p| p.join("dhanboard"))
    }
}

/// Makes the database's folder, for its owner only, unless it is there.
pub(crate) fn make_folder_of(database: &Path) -> std::io::Result<()> {
    let Some(folder) = database.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    if folder.is_dir() {
        return Ok(());
    }
    let mut maker = std::fs::DirBuilder::new();
    maker.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.create(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three empty folders of this test's own.
    fn folders(name: &str) -> (PathBuf, Folders) {
        let root = std::env::temp_dir().join(format!("dhan-place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in ["started", "beside"] {
            std::fs::create_dir_all(root.join(f)).unwrap();
        }
        let folders = Folders {
            started_in: Some(root.join("started")),
            beside: Some(root.join("beside")),
            usual: Some(root.join("data").join("Dhanboard")),
        };
        (root, folders)
    }

    #[test]
    fn a_new_database_goes_in_the_usual_folder() {
        let (root, f) = folders("new");
        let (database, others) = f.database();
        assert_eq!(database, root.join("data/Dhanboard/dhanboard.db"));
        assert_eq!(others, Vec::<PathBuf>::new());
        assert_eq!(f.settings(), None);
        // Looking makes nothing; opening makes the folder, for its owner only.
        assert!(!root.join("data").exists());
        make_folder_of(&database).unwrap();
        make_folder_of(&database).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(database.parent().unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_existing_database_is_found_and_never_replaced() {
        let (root, f) = folders("existing");
        make_folder_of(&root.join("data/Dhanboard/dhanboard.db")).unwrap();
        for (folder, others) in [("data/Dhanboard", 0), ("beside", 1), ("started", 2)] {
            let file = root.join(folder).join("dhanboard.db");
            std::fs::write(&file, folder).unwrap();
            let (database, left) = f.database();
            // The older places win, so an update never opens an empty one instead.
            assert_eq!(database, file);
            assert_eq!(left.len(), others);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), folder);
        }
        // The same folder twice is one database.
        let same = Folders {
            beside: f.started_in.clone(),
            ..folders_of(&f)
        };
        assert_eq!(same.database().1.len(), 1);
        std::fs::write(root.join("beside/.env"), "PORT=1").unwrap();
        assert_eq!(f.settings(), Some(root.join("beside").join(".env")));
        std::fs::remove_dir_all(root).unwrap();
    }

    fn folders_of(f: &Folders) -> Folders {
        Folders {
            started_in: f.started_in.clone(),
            beside: f.beside.clone(),
            usual: f.usual.clone(),
        }
    }

    #[test]
    fn a_relative_home_is_not_taken() {
        assert_eq!(usual(|_| Some(PathBuf::from("somewhere"))), None);
        assert_eq!(usual(|_| None), None);
        let home = std::env::temp_dir();
        let found = usual(|_| Some(home.clone())).unwrap();
        assert!(found.starts_with(&home));
        assert!(found.ends_with("Dhanboard") || found.ends_with("dhanboard"));
    }
}
