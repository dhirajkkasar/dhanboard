//! Outside systems: price feeds, SBI rates, NSE, IMAP, SMTP, Keychain, notifications, Google Drive.

mod web;

pub use web::{HOSTS, HttpWeb, MAX_BODY, allowed_host};
