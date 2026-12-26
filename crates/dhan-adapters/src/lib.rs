//! Outside systems: price feeds, SBI rates, NSE, IMAP, SMTP, Keychain, notifications, Google Drive.

mod imap;
mod notify;
mod secrets;
mod web;

pub use imap::GmailMailbox;
pub use notify::MacNotifier;
pub use secrets::{KeychainSecrets, SERVICE};
pub use web::{HOSTS, HttpWeb, MAX_BODY, allowed_host};
