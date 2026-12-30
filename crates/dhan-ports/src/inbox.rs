//! The statements mailbox, where its passwords live, and telling the user something.

use std::collections::{BTreeMap, HashSet};

/// Secret names: the mailbox address and its Google app password.
pub const ADDRESS: &str = "mailbox_address";
pub const APP_PASSWORD: &str = "mailbox_app_password";
/// The password CAMS locks its statements with.
pub const CAMS_PASSWORD: &str = "cams_password";

/// A member's birth date, kept with the secrets: statement passwords are made from it.
pub fn birth_date_key(member_id: i64) -> String {
    format!("birth_date:{member_id}")
}

/// An email's header block as the mailbox gave it.
#[derive(Clone, PartialEq, Eq)]
pub struct RawHeader {
    /// Stays the same between checks.
    pub key: String,
    pub raw: Vec<u8>,
    /// Gmail has it under Sent: written by this account, not only claiming to be.
    pub sent_from_here: bool,
}

impl std::fmt::Debug for RawHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawHeader")
            .field("key", &self.key)
            .field("sent_from_here", &self.sent_from_here)
            .finish_non_exhaustive()
    }
}

/// The mailbox could not be read. The message is safe to show: it never holds a secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct MailboxError(pub String);

/// Reading the statements mailbox. Nothing here can change, move or delete an email.
pub trait Mailbox: Send + Sync {
    /// Every message's header block except those with a key in `skip`.
    ///
    /// # Errors
    /// Why the mailbox could not be read.
    fn headers(&self, skip: &HashSet<String>) -> Result<Vec<RawHeader>, MailboxError>;

    /// The complete messages, by key.
    ///
    /// # Errors
    /// Why the mailbox could not be read.
    fn fetch(&self, keys: &[String]) -> Result<BTreeMap<String, Vec<u8>>, MailboxError>;
}

/// The secret store could not be used. The message is safe to show.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SecretError(pub String);

/// Where the mailbox password and the statement passwords live: never the database, a
/// settings file or the logs.
pub trait SecretStore: Send + Sync {
    /// # Errors
    /// When the store cannot be reached.
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    /// # Errors
    /// When the store cannot be reached.
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
}

/// Telling the user that something needs them, without opening the website.
pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, message: &str);
}

/// Tells nobody.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullNotifier;

impl Notifier for NullNotifier {
    fn notify(&self, _title: &str, _message: &str) {}
}

/// Where an email's HTML shows the logo: the sender puts the picture in the email itself, since
/// mail programs block pictures on the web and drop SVG.
pub const LOGO: &str = "cid:logo@dhanboard";

/// Sends an email from the statements mailbox.
pub trait MailSender: Send + Sync {
    /// # Errors
    /// Why it was not sent; safe to show.
    fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<(), MailboxError>;
}
