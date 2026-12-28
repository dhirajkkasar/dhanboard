//! Generated and filed returns kept as files, one folder per PAN and assessment year:
//! `<root>/<PAN>/AY<YYYY-YY>/{generated,filed}/`. Ported from `app/services/itr_archive.py`.
//! Off unless a folder is given; a file is never overwritten.

use std::path::{Path, PathBuf};

use dhan_domain::sha256_hex;

/// Where returns are kept as files, if anywhere.
#[derive(Clone, Debug, Default)]
pub struct ItrArchive {
    root: Option<PathBuf>,
}

fn is_pan(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[..5].iter().all(u8::is_ascii_uppercase)
        && b[5..9].iter().all(u8::is_ascii_digit)
        && b[9].is_ascii_uppercase()
}

fn is_ay(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..].iter().all(u8::is_ascii_digit)
}

impl ItrArchive {
    /// `~` at the start is the home folder, and an empty path is no archive, as Python's
    /// `Path(root).expanduser()` with an empty setting.
    pub fn new(root: Option<PathBuf>) -> ItrArchive {
        let root = root.filter(|r| !r.as_os_str().is_empty()).map(|r| {
            // The home folder as the system has it: HOME, or the user's profile on Windows.
            match (r.strip_prefix("~"), std::env::home_dir()) {
                (Ok(rest), Some(home)) => home.join(rest),
                _ => r,
            }
        });
        ItrArchive { root }
    }

    /// Writes the document under a name made from its content, so the same text is kept
    /// once. `kind` is `generated` or `filed`; `form` is `ITR-1` or `ITR-2`.
    ///
    /// # Errors
    /// Why the file could not be written; a PAN or year that is not one is refused, as are a
    /// kind or form that is not one of those.
    pub fn save(
        &self,
        pan: &str,
        ay_label: &str,
        kind: &str,
        form: &str,
        text: &str,
    ) -> Result<Option<PathBuf>, String> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        if !is_pan(pan) || !is_ay(ay_label) {
            return Err("Not a valid PAN or assessment year".into());
        }
        // Only names this app makes: nothing from a file can reach outside the folder.
        if !matches!(kind, "generated" | "filed")
            || !matches!(form, "ITR-1" | "ITR-2" | "ITR1" | "ITR2")
        {
            return Err("Not a kind of return this app keeps".into());
        }
        let folder: PathBuf = [
            root.as_path(),
            Path::new(pan),
            Path::new(&format!("AY{ay_label}")),
            Path::new(kind),
        ]
        .iter()
        .collect();
        private_dirs(&folder)?;
        let path = folder.join(format!("{form}-{}.json", &sha256_hex(text)[..10]));
        // Made new and readable by this user only; one already there holds the same text.
        match new_private_file(&path) {
            Ok(mut f) => {
                use std::io::Write as _;
                f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
        Ok(Some(path))
    }
}

#[cfg(unix)]
fn private_dirs(folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn private_dirs(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())
}

fn new_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_once_by_content_and_only_when_set_up() {
        assert!(ItrArchive::new(Some(PathBuf::new())).root.is_none());
        assert_eq!(
            ItrArchive::default().save("ABCPE1234F", "2026-27", "filed", "ITR2", "{}"),
            Ok(None)
        );
        let dir = std::env::temp_dir().join(format!("itr-archive-{}", std::process::id()));
        let archive = ItrArchive::new(Some(dir.clone()));
        let first = archive
            .save("ABCPE1234F", "2026-27", "filed", "ITR2", "{}")
            .expect("saved")
            .expect("path");
        assert!(first.starts_with(dir.join("ABCPE1234F/AY2026-27/filed")));
        assert_eq!(
            archive
                .save("ABCPE1234F", "2026-27", "filed", "ITR2", "{}")
                .expect("again"),
            Some(first)
        );
        assert!(
            archive
                .save("../x", "2026-27", "filed", "ITR2", "{}")
                .is_err()
        );
        assert!(
            archive
                .save("ABCPE1234F", "2026-27", "../x", "ITR2", "{}")
                .is_err()
        );
        std::fs::remove_dir_all(dir).expect("cleaned");
    }
}
