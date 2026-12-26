//! Stand-ins for the outside world: a stopped clock, a web with no sites, an empty
//! mailbox, secrets in memory, a mail sender that keeps what it was given.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use dhan_ports::{
    Backup, Clock, MailSender, Mailbox, MailboxError, Notifier, RawHeader, SecretError,
    SecretStore, Web, WebRequest, WebResponse,
};
use jiff::Timestamp;

/// Always the same moment.
#[derive(Clone, Copy, Debug)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// No site answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoWeb;

impl Web for NoWeb {
    fn get(&self, _: &WebRequest<'_>) -> Result<WebResponse, String> {
        Err("offline".into())
    }
}

/// A mailbox with nothing in it.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyMailbox;

impl Mailbox for EmptyMailbox {
    fn headers(&self, _: &HashSet<String>) -> Result<Vec<RawHeader>, MailboxError> {
        Ok(Vec::new())
    }
    fn fetch(&self, _: &[String]) -> Result<BTreeMap<String, Vec<u8>>, MailboxError> {
        Ok(BTreeMap::new())
    }
}

/// Secrets kept in memory.
#[derive(Debug, Default)]
pub struct MemorySecrets(pub Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| SecretError("poisoned".into()))?
            .get(name)
            .cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        self.0
            .lock()
            .map_err(|_| SecretError("poisoned".into()))?
            .insert(name.to_owned(), value.to_owned());
        Ok(())
    }
}

/// Keeps each email's recipient and subject.
#[derive(Debug, Default)]
pub struct KeptMail(pub Mutex<Vec<(String, String)>>);

impl MailSender for KeptMail {
    fn send(&self, to: &str, subject: &str, _: &str, _: &str) -> Result<(), MailboxError> {
        self.0
            .lock()
            .map_err(|_| MailboxError("poisoned".into()))?
            .push((to.to_owned(), subject.to_owned()));
        Ok(())
    }
}

/// Keeps each notification.
#[derive(Debug, Default)]
pub struct KeptNotes(pub Mutex<Vec<(String, String)>>);

impl Notifier for KeptNotes {
    fn notify(&self, title: &str, message: &str) {
        if let Ok(mut v) = self.0.lock() {
            v.push((title.to_owned(), message.to_owned()));
        }
    }
}

/// A backup that always works and keeps nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoBackup;

impl Backup for NoBackup {
    fn take(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Shared handles, so a test can look at what a fake was given.
#[derive(Debug, Default, Clone)]
pub struct Kept {
    pub mail: Arc<KeptMail>,
    pub notes: Arc<KeptNotes>,
    pub secrets: Arc<MemorySecrets>,
}
