//! The outside world of the demo: no internet, no mailbox, no email, no passwords kept and
//! no backup, so nothing done there reaches anything of the person's own.

use std::collections::{BTreeMap, HashSet};

use dhan_ports::{
    Backup, MailSender, Mailbox, MailboxError, RawHeader, SecretError, SecretStore, Web,
    WebRequest, WebResponse,
};

/// Stands in for every connection of the demo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offline;

const NOT_HERE: &str = "This is the demo: it does not go online or keep passwords.";

impl Web for Offline {
    fn get(&self, _: &WebRequest<'_>) -> Result<WebResponse, String> {
        Err(NOT_HERE.into())
    }
}

impl Mailbox for Offline {
    fn headers(&self, _: &HashSet<String>) -> Result<Vec<RawHeader>, MailboxError> {
        Err(MailboxError(NOT_HERE.into()))
    }
    fn fetch(&self, _: &[String]) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
        Err(MailboxError(NOT_HERE.into()))
    }
}

impl MailSender for Offline {
    fn send(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), MailboxError> {
        Err(MailboxError(NOT_HERE.into()))
    }
}

impl SecretStore for Offline {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError(NOT_HERE.into()))
    }
}

/// Nothing to copy: the demo is in memory, and is thrown away.
impl Backup for Offline {
    fn take(&self) -> Result<(), String> {
        Ok(())
    }
}
