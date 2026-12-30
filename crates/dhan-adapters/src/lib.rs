//! Outside systems: price feeds, SBI rates, NSE, IMAP, SMTP, the secret stores, notifications, Google Drive,
//! and a backup folder.

mod clock;
mod drive;
mod folder;
mod imap;
mod login;
mod notify;
mod offline;
mod pdf;
mod places;
#[cfg(test)]
mod script;
mod secrets;
mod smtp;
mod tls;
mod web;

pub use clock::SystemClock;
pub use drive::{DEFAULT_FOLDER, DRIVE_SIGN_IN, Endpoints, GoogleDrive, GoogleSettings, Snapshot};
pub use folder::{FolderBackup, KEEP as BACKUPS_KEPT};
pub use imap::GmailMailbox;
pub use login::LoginScript;
pub use notify::SystemNotifier;
pub use offline::Offline;
pub use pdf::{
    PdfWorkers, WORKER as PDF_WORKER, read_in_workers as read_pdfs_in_workers, work as pdf_work,
};
pub use places::{FoundFolder, backup_folders};
pub use secrets::{SERVICE, STORE_NAME, SystemSecrets};
pub use smtp::GmailSender;
pub use web::{HOSTS, HttpWeb, MAX_BODY, allowed_host};
