//! The server's settings, from the environment and a `.env` file beside it, with the names
//! the Python app used where it had one.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use dhan_adapters::{DEFAULT_FOLDER, GoogleSettings};
use dhan_api::{HttpConfig, Options};

#[derive(Debug)]
pub(crate) struct Settings {
    /// `DHANBOARD_DB`; `None` when nothing names it (see [`crate::place`]).
    pub database: Option<PathBuf>,
    pub listen: SocketAddr,
    /// `PORT` was set.
    pub port_named: bool,
    /// `INBOX_SYNC_ENABLED` was set, on or off.
    pub schedule_named: bool,
    pub http: HttpConfig,
    pub options: Options,
    /// `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` and `GOOGLE_DRIVE_BACKUP_FOLDER`, for the
    /// Google Drive backup; `None` without the first two.
    pub google: Option<GoogleSettings>,
    /// `BACKUP_DIR`: the full path of a folder for copies of the database. Only this setting
    /// chooses it; nothing a web page sends can.
    pub backup_dir: Option<PathBuf>,
}

/// Where copies of the database go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BackupTo {
    Folder(PathBuf),
    /// Google Drive, which says itself whether it is set up.
    GoogleDrive,
}

/// The shortest token taken when other computers can reach the server.
const MIN_OPEN_TOKEN: usize = 32;

/// Python's way of reading a flag: on only when it is `1`.
fn flag(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

impl Settings {
    /// Reads the settings through `var`, which answers a variable's value if it is set.
    ///
    /// # Errors
    /// A setting that cannot be used, named with what is wrong (never its value).
    pub(crate) fn from(var: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let get = |name: &str| var(name).filter(|v| !v.trim().is_empty());
        let database = match (get("DHANBOARD_DB"), get("DATABASE_URL")) {
            (Some(path), _) => Some(PathBuf::from(path.trim())),
            (None, Some(url)) => {
                Some(PathBuf::from(url.trim().strip_prefix("sqlite:///").ok_or(
                    "DATABASE_URL must be a sqlite:/// address; set DHANBOARD_DB instead",
                )?))
            }
            (None, None) => None,
        };
        let host: IpAddr = match get("HOST") {
            Some(h) => h.trim().parse().map_err(|_| "HOST is not an IP address")?,
            None => IpAddr::V4(Ipv4Addr::LOCALHOST),
        };
        let port: u16 = match get("PORT") {
            Some(p) => p.trim().parse().map_err(|_| "PORT is not a port number")?,
            None => 8000,
        };
        let cors_origins = get("CORS_ORIGINS")
            .unwrap_or_else(|| "http://localhost:3000".to_owned())
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(str::to_owned)
            .collect();
        let http = HttpConfig {
            token: get("API_TOKEN").map(|t| t.trim().to_owned()),
            cors_origins,
            hosts: host.is_loopback().then(HttpConfig::loopback_hosts),
        };
        if http.real_token().is_none() {
            // With no token, only this computer's own pages may reach the data.
            if !host.is_loopback() {
                return Err(
                    "HOST makes the server reachable from other computers; set API_TOKEN first"
                        .into(),
                );
            }
            if http.cors_origins.iter().any(|o| o == "*") {
                return Err(
                    "CORS_ORIGINS=* lets any website read the data; set API_TOKEN first".into(),
                );
            }
        } else if !host.is_loopback()
            && http
                .real_token()
                .is_some_and(|t| t.chars().count() < MIN_OPEN_TOKEN)
        {
            // Other computers can try tokens; a short one can be guessed.
            return Err(
                "HOST makes the server reachable from other computers; API_TOKEN must then be 32 characters or more (openssl rand -hex 32)"
                    .into(),
            );
        }
        let google =
            match (get("GOOGLE_CLIENT_ID"), get("GOOGLE_CLIENT_SECRET")) {
                (Some(id), Some(secret)) => Some(GoogleSettings {
                    client_id: id.trim().to_owned(),
                    client_secret: secret.trim().to_owned(),
                    folder: get("GOOGLE_DRIVE_BACKUP_FOLDER")
                        .map_or_else(|| DEFAULT_FOLDER.to_owned(), |f| f.trim().to_owned()),
                }),
                (None, None) => None,
                _ => return Err(
                    "GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET go together; set both or neither"
                        .into(),
                ),
            };
        let backup_dir = match get("BACKUP_DIR") {
            Some(dir) => {
                let dir = PathBuf::from(dir.trim());
                if !dir.is_absolute() {
                    return Err(
                        "BACKUP_DIR must be a full path to a folder, such as /Users/you/Dropbox/dhanboard"
                            .into(),
                    );
                }
                Some(dir)
            }
            None => None,
        };
        Ok(Settings {
            google,
            backup_dir,
            database,
            port_named: get("PORT").is_some(),
            schedule_named: get("INBOX_SYNC_ENABLED").is_some(),
            listen: SocketAddr::new(host, port),
            http,
            options: Options {
                epf_autofill: flag(get("EPF_AUTOFILL_ON_STARTUP").as_deref()),
                database: None,
                itr_archive: get("ITR_ARCHIVE_DIR").map(|d| PathBuf::from(d.trim())),
                allow_manual_entry: flag(get("ALLOW_MANUAL_ENTRY").as_deref()),
                scheduled: flag(get("INBOX_SYNC_ENABLED").as_deref()),
            },
        })
    }
}

impl Settings {
    /// Where copies go: the folder when `BACKUP_DIR` is set, even with Google set too (said
    /// in the note to log), and Google Drive otherwise.
    pub(crate) fn backup_to(&self) -> (BackupTo, Option<String>) {
        match &self.backup_dir {
            Some(dir) => (
                BackupTo::Folder(dir.clone()),
                self.google.is_some().then(|| {
                    "BACKUP_DIR is set, so backups go to that folder and not to Google Drive"
                        .to_owned()
                }),
            ),
            None => (BackupTo::GoogleDrive, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pairs: &[(&str, &str)]) -> Result<Settings, String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Settings::from(|name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        })
    }

    #[test]
    fn a_backup_folder_is_a_full_path() {
        assert!(read(&[]).unwrap().backup_dir.is_none());
        let folder = std::env::temp_dir().join("Dropbox").join("dhanboard");
        let typed = format!(" {} ", folder.display());
        let s = read(&[("BACKUP_DIR", &typed)]).unwrap();
        assert_eq!(s.backup_dir, Some(folder));
        // A relative path would depend on the folder the server starts in.
        let e = read(&[("BACKUP_DIR", "backups")]).unwrap_err();
        assert!(e.contains("BACKUP_DIR") && e.contains("full path"), "{e}");
        assert!(!e.contains("backups\""), "{e}");
    }

    #[test]
    fn a_backup_folder_wins_over_google_drive_and_says_so() {
        let folder = std::env::temp_dir().join("backups");
        let only_folder = read(&[("BACKUP_DIR", &folder.display().to_string())]).unwrap();
        assert_eq!(
            only_folder.backup_to(),
            (BackupTo::Folder(folder.clone()), None)
        );
        let only_google =
            read(&[("GOOGLE_CLIENT_ID", "id"), ("GOOGLE_CLIENT_SECRET", "s")]).unwrap();
        assert_eq!(only_google.backup_to(), (BackupTo::GoogleDrive, None));
        let both = read(&[
            ("BACKUP_DIR", &folder.display().to_string()),
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_CLIENT_SECRET", "s"),
        ])
        .unwrap();
        let (to, note) = both.backup_to();
        assert_eq!(to, BackupTo::Folder(folder));
        let note = note.unwrap();
        assert!(
            note.contains("BACKUP_DIR") && note.contains("Google Drive"),
            "{note}"
        );
        assert_eq!(
            read(&[]).unwrap().backup_to(),
            (BackupTo::GoogleDrive, None)
        );
    }

    #[test]
    fn google_drive_needs_both_client_values() {
        assert!(read(&[]).unwrap().google.is_none());
        let s = read(&[("GOOGLE_CLIENT_ID", " id "), ("GOOGLE_CLIENT_SECRET", "s")]).unwrap();
        let g = s.google.unwrap();
        assert_eq!(
            (g.client_id.as_str(), g.folder.as_str()),
            ("id", "dhanboard-backup")
        );
        let e = read(&[("GOOGLE_CLIENT_ID", "id")]).unwrap_err();
        assert!(e.contains("GOOGLE_CLIENT_SECRET") && !e.contains("id\""));
        let f = read(&[
            ("GOOGLE_CLIENT_ID", "i"),
            ("GOOGLE_CLIENT_SECRET", "s"),
            ("GOOGLE_DRIVE_BACKUP_FOLDER", "Mine"),
        ])
        .unwrap();
        assert_eq!(f.google.unwrap().folder, "Mine");
    }

    #[test]
    fn defaults_listen_on_this_computer_only() {
        let s = read(&[]).unwrap();
        assert_eq!(s.database, None);
        assert!(!s.port_named && !s.schedule_named);
        assert_eq!(s.listen, "127.0.0.1:8000".parse().unwrap());
        assert_eq!(s.http.cors_origins, ["http://localhost:3000"]);
        assert!(s.http.token.is_none());
        assert!(!s.options.scheduled && !s.options.epf_autofill && !s.options.allow_manual_entry);
        assert_eq!(s.http.hosts, Some(HttpConfig::loopback_hosts()));
    }

    #[test]
    fn no_token_keeps_the_data_on_this_computer() {
        let e = read(&[("HOST", "0.0.0.0")]).unwrap_err();
        assert!(e.contains("API_TOKEN"));
        let e = read(&[("HOST", "0.0.0.0"), ("API_TOKEN", "changeme")]).unwrap_err();
        assert!(e.contains("API_TOKEN"));
        assert!(
            read(&[("CORS_ORIGINS", "*")])
                .unwrap_err()
                .contains("API_TOKEN")
        );
        let e = read(&[("HOST", "0.0.0.0"), ("API_TOKEN", "a-long-random-value")]).unwrap_err();
        assert!(e.contains("32 characters"), "{e}");
        let open = read(&[("HOST", "0.0.0.0"), ("API_TOKEN", &"x".repeat(32))]).unwrap();
        assert_eq!(open.http.hosts, None);
        assert!(read(&[("CORS_ORIGINS", "*"), ("API_TOKEN", "a-long-random-value")]).is_ok());
    }

    #[test]
    fn reads_python_names() {
        let s = read(&[
            ("DATABASE_URL", "sqlite:///./portfolio.db"),
            ("API_TOKEN", " t0ken "),
            ("CORS_ORIGINS", "http://a.test, http://b.test,"),
            ("INBOX_SYNC_ENABLED", "1"),
            ("EPF_AUTOFILL_ON_STARTUP", "true"),
            ("ITR_ARCHIVE_DIR", "~/itr"),
            ("PORT", "9000"),
        ])
        .unwrap();
        assert_eq!(s.database, Some(PathBuf::from("./portfolio.db")));
        assert_eq!(s.http.token.as_deref(), Some("t0ken"));
        assert_eq!(s.http.cors_origins, ["http://a.test", "http://b.test"]);
        assert!(s.options.scheduled);
        // As Python: only "1" turns a flag on.
        assert!(!s.options.epf_autofill);
        assert_eq!(s.options.itr_archive, Some(PathBuf::from("~/itr")));
        assert_eq!(s.listen.port(), 9000);
    }

    #[test]
    fn our_own_database_name_wins() {
        let s = read(&[
            ("DHANBOARD_DB", "/data/d.db"),
            ("DATABASE_URL", "sqlite:///x.db"),
        ])
        .unwrap();
        assert_eq!(s.database, Some(PathBuf::from("/data/d.db")));
    }

    #[test]
    fn bad_settings_name_the_setting_not_the_value() {
        let e = read(&[("DATABASE_URL", "postgres://user:secret@h/db")]).unwrap_err();
        assert!(e.contains("DATABASE_URL") && !e.contains("secret"));
        assert!(read(&[("PORT", "eighty")]).unwrap_err().contains("PORT"));
        assert!(
            read(&[("HOST", "example.com")])
                .unwrap_err()
                .contains("HOST")
        );
    }
}
