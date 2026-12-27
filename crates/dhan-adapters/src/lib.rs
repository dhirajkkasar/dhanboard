//! Outside systems: price feeds, SBI rates, NSE, IMAP, SMTP, Keychain, notifications, Google Drive.

mod clock;
mod drive;
mod imap;
mod notify;
mod pdf;
#[cfg(test)]
mod script;
mod secrets;
mod smtp;
mod tls;
mod web;

pub use clock::SystemClock;
pub use drive::{DEFAULT_FOLDER, DRIVE_SIGN_IN, Endpoints, GoogleDrive, GoogleSettings, Snapshot};
pub use imap::GmailMailbox;
pub use notify::MacNotifier;
pub use pdf::{
    PdfWorkers, WORKER as PDF_WORKER, read_in_workers as read_pdfs_in_workers, work as pdf_work,
};
pub use secrets::{KeychainSecrets, SERVICE};
pub use smtp::GmailSender;
pub use web::{HOSTS, HttpWeb, MAX_BODY, allowed_host};
