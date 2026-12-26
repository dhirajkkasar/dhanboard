//! Outside systems: price feeds, SBI rates, NSE, IMAP, SMTP, Keychain, notifications, Google Drive.

mod imap;
mod notify;
#[cfg(test)]
mod script;
mod secrets;
mod smtp;
mod tls;
mod web;

pub use imap::GmailMailbox;
pub use notify::MacNotifier;
pub use secrets::{KeychainSecrets, SERVICE};
pub use smtp::GmailSender;
pub use web::{HOSTS, HttpWeb, MAX_BODY, allowed_host};
