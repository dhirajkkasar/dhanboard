//! Settings for the statements mailbox, and what is waiting in it. Ported from
//! `app/services/inbox/inbox_service.py`.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dhan_importers::inbox::{
    Attachment, IMPORTABLE, MessageHeader, Person, attachments, distrust_reason, file_kind,
    find_member, mailbox, open_file, parse_header, recipients,
};
use dhan_ports::{
    ADDRESS, APP_PASSWORD, CAMS_PASSWORD, InboxFile, Mailbox, SecretStore, Store, birth_date_key,
};
use jiff::civil::Date;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{ServiceError, ServiceResult};

/// The emails fetched in one go.
const FETCH_AT_ONCE: usize = 10;

/// The most files read from one email: a statement email carries a few.
pub const MAX_FILES_PER_EMAIL: usize = 50;

/// What is set. Says that a secret exists, never what it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InboxSettings {
    pub address: Option<String>,
    pub app_password_set: bool,
    pub cams_password_set: bool,
    pub members_with_birth_date: Vec<i64>,
    pub member_addresses: BTreeMap<i64, Vec<String>>,
}

/// What to change; anything left out keeps its saved value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SettingsUpdate {
    pub address: Option<String>,
    pub app_password: Option<String>,
    pub cams_password: Option<String>,
    pub birth_dates: BTreeMap<i64, Date>,
    /// Replaces the list of each member given.
    pub member_addresses: BTreeMap<i64, Vec<String>>,
}

/// Says only what was given: it holds passwords.
impl std::fmt::Debug for SettingsUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsUpdate")
            .field("address", &self.address.is_some())
            .field("app_password", &self.app_password.is_some())
            .field("cams_password", &self.cams_password.is_some())
            .field("birth_dates", &self.birth_dates.len())
            .field("member_addresses", &self.member_addresses.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConnectionTest {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unprocessed: Option<usize>,
}

/// A file of an email, opened in memory.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedFile {
    pub header: MessageHeader,
    /// SHA-256 of the file as sent.
    pub digest: String,
    pub filename: String,
    /// `ready`, `waiting` or `duplicate`.
    pub status: &'static str,
    pub reason: Option<String>,
    pub kind: Option<String>,
    pub member_id: Option<i64>,
    /// Without its password; empty when it could not be opened.
    pub content: Vec<u8>,
}

impl std::fmt::Debug for OpenedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenedFile")
            .field("status", &self.status)
            .field("kind", &self.kind)
            .field("member_id", &self.member_id)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedMessage {
    pub header: MessageHeader,
    /// Why it was ignored.
    pub reason: Option<&'static str>,
    pub files: Vec<OpenedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IdentifiedFile {
    pub filename: String,
    pub kind: Option<String>,
    pub member_id: Option<i64>,
    pub status: &'static str,
    pub reason: Option<String>,
}

/// `ignored` emails were not opened, or had nothing to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IdentifiedMessage {
    pub key: String,
    pub sender: String,
    pub subject: String,
    pub received_at: Option<jiff::Timestamp>,
    pub status: &'static str,
    pub reason: Option<&'static str>,
    pub files: Vec<IdentifiedFile>,
}

pub struct InboxService<S> {
    store: Arc<S>,
    secrets: Arc<dyn SecretStore>,
    mailbox: Arc<dyn Mailbox>,
}

impl<S> std::fmt::Debug for InboxService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InboxService").finish_non_exhaustive()
    }
}

/// An email address as the settings keep it, or why it is not one. The message does not
/// repeat what was sent.
fn email_address(v: &str) -> ServiceResult<String> {
    let v = dhan_pytext::lower(dhan_pytext::strip(v));
    let ok = v.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !local.contains(char::is_whitespace)
            && !domain.contains(['@'])
            && !domain.contains(char::is_whitespace)
            && domain
                .split_once('.')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
    });
    if ok {
        Ok(v)
    } else {
        Err(ServiceError::Invalid("this is not an email address".into()))
    }
}

fn digest(content: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(content)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

impl<S: Store> InboxService<S> {
    pub fn new(
        store: Arc<S>,
        secrets: Arc<dyn SecretStore>,
        mailbox: Arc<dyn Mailbox>,
    ) -> InboxService<S> {
        InboxService {
            store,
            secrets,
            mailbox,
        }
    }

    fn member_ids(&self) -> ServiceResult<Vec<i64>> {
        Ok(self
            .store
            .read(|r| r.members())?
            .iter()
            .map(|m| m.id)
            .collect())
    }

    fn addresses(&self) -> ServiceResult<BTreeMap<i64, Vec<String>>> {
        Ok(self.store.read(|r| r.addresses())?)
    }

    /// What is set.
    ///
    /// # Errors
    /// When the Keychain or the store cannot be read.
    pub fn settings(&self) -> ServiceResult<InboxSettings> {
        let mut with_birth = Vec::new();
        for id in self.member_ids()? {
            if self
                .secrets
                .get(&birth_date_key(id))?
                .is_some_and(|d| !d.is_empty())
            {
                with_birth.push(id);
            }
        }
        let set = |name: &str| -> ServiceResult<bool> {
            Ok(self.secrets.get(name)?.is_some_and(|v| !v.is_empty()))
        };
        Ok(InboxSettings {
            address: self.secrets.get(ADDRESS)?,
            app_password_set: set(APP_PASSWORD)?,
            cams_password_set: set(CAMS_PASSWORD)?,
            members_with_birth_date: with_birth,
            member_addresses: self.addresses()?,
        })
    }

    /// Stores what was given; anything left out keeps its saved value.
    ///
    /// # Errors
    /// `Invalid` for an address, app password or birth date that cannot be right, or an
    /// unknown member; when the Keychain or the store refuses it.
    pub fn save_settings(&self, body: SettingsUpdate, today: Date) -> ServiceResult<InboxSettings> {
        let address = body.address.as_deref().map(email_address).transpose()?;
        let app_password = match body.app_password.as_deref() {
            Some(pw) => {
                let letters = dhan_pytext::lower(
                    &pw.chars()
                        .filter(|c| !dhan_pytext::is_space(*c))
                        .collect::<String>(),
                );
                if letters.len() != 16 || !letters.bytes().all(|b| b.is_ascii_lowercase()) {
                    return Err(ServiceError::Invalid(
                        "a Google app password is 16 letters; do not enter your normal password"
                            .into(),
                    ));
                }
                Some(letters)
            }
            None => None,
        };
        if body
            .birth_dates
            .values()
            .any(|d| !(jiff::civil::date(1900, 1, 1) <= *d && *d < today))
        {
            return Err(ServiceError::Invalid(
                "a birth date must be in the past".into(),
            ));
        }
        let mut given = BTreeMap::new();
        for (member, group) in &body.member_addresses {
            let mut list: Vec<String> = Vec::new();
            for a in group {
                let a = email_address(a)?;
                if !list.contains(&a) {
                    list.push(a);
                }
            }
            given.insert(*member, list);
        }
        let ids: HashSet<i64> = self.member_ids()?.into_iter().collect();
        if let Some(unknown) = body
            .birth_dates
            .keys()
            .chain(given.keys())
            .filter(|id| !ids.contains(id))
            .min()
        {
            return Err(ServiceError::Invalid(format!(
                "There is no member with ID {unknown}."
            )));
        }
        let mut wanted = self.addresses()?;
        wanted.extend(given.clone());
        let every: Vec<&String> = wanted.values().flatten().collect();
        if every.len() != every.iter().collect::<HashSet<_>>().len() {
            return Err(ServiceError::Invalid(
                "An email address can belong to only one member, and one of these already does."
                    .into(),
            ));
        }
        for (id, day) in &body.birth_dates {
            self.secrets.set(&birth_date_key(*id), &day.to_string())?;
        }
        if let Some(a) = address.filter(|a| !a.is_empty()) {
            self.secrets.set(ADDRESS, &a)?;
        }
        if let Some(pw) = app_password.filter(|p| !p.is_empty()) {
            self.secrets.set(APP_PASSWORD, &pw)?;
        }
        if let Some(pw) = body.cams_password.filter(|p| !p.is_empty()) {
            self.secrets.set(CAMS_PASSWORD, &pw)?;
        }
        if !given.is_empty() {
            self.store.write(|r| r.replace_addresses(&given))?;
        }
        self.settings()
    }

    fn unprocessed_raw(&self) -> ServiceResult<Vec<MessageHeader>> {
        // A Keychain that cannot be used is told as such, not as a mailbox problem.
        self.secrets.get(ADDRESS)?;
        let done: HashSet<String> = self.store.read(|r| r.message_keys())?.into_iter().collect();
        Ok(self
            .mailbox
            .headers(&done)?
            .into_iter()
            .map(|h| parse_header(&h.key, &h.raw, h.sent_from_here))
            .collect())
    }

    /// Whether the mailbox can be read, and how many emails wait in it.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn test_connection(&self) -> ServiceResult<ConnectionTest> {
        match self.unprocessed_raw() {
            Ok(h) => Ok(ConnectionTest {
                ok: true,
                reason: None,
                unprocessed: Some(h.len()),
            }),
            Err(
                ServiceError::MailboxUnavailable(why) | ServiceError::SecretStoreUnavailable(why),
            ) => Ok(ConnectionTest {
                ok: false,
                reason: Some(why),
                unprocessed: None,
            }),
            Err(e) => Err(e),
        }
    }

    /// The emails not yet read.
    ///
    /// # Errors
    /// `MailboxUnavailable`, or when the store cannot be read.
    pub fn unprocessed(&self) -> ServiceResult<Vec<MessageHeader>> {
        self.unprocessed_raw()
    }

    pub(crate) fn people(&self) -> ServiceResult<Vec<Person>> {
        let (members, addresses) = self
            .store
            .read(|r| -> ServiceResult<_> { Ok((r.members()?, r.addresses()?)) })?;
        let mut people = Vec::new();
        for m in members {
            let born = self
                .secrets
                .get(&birth_date_key(m.id))?
                .and_then(|d| d.parse::<Date>().ok());
            people.push(Person {
                id: m.id,
                pan: m.pan.as_str().to_owned(),
                name: m.name.clone(),
                birth_date: born,
                addresses: addresses
                    .get(&m.id)
                    .map_or_else(Vec::new, |l| l.iter().map(|a| mailbox(a)).collect()),
            });
        }
        Ok(people)
    }

    /// Unread emails with their files opened, in memory only. `settled` files, (email key,
    /// digest), are left out; a file in `done` came in another email before.
    ///
    /// # Errors
    /// `MailboxUnavailable`; when the Keychain or the store cannot be read.
    pub fn open_waiting(
        &self,
        settled: &HashSet<(String, String)>,
        done: &HashSet<String>,
    ) -> ServiceResult<Vec<OpenedMessage>> {
        let people = self.people()?;
        let own: Vec<String> = people.iter().flat_map(|p| p.addresses.clone()).collect();
        let headers = self.unprocessed_raw()?;
        let reasons: Vec<Option<&'static str>> =
            headers.iter().map(|h| distrust_reason(h, &own)).collect();
        let trusted: Vec<String> = headers
            .iter()
            .zip(&reasons)
            .filter(|(_, r)| r.is_none())
            .map(|(h, _)| h.key.clone())
            .collect();
        // A few emails at a time, each dropped once read: a first check can find years of them.
        let mut next = 0;
        let mut raw: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let cams = self.secrets.get(CAMS_PASSWORD)?;
        let mut seen = done.clone();
        let mut found = Vec::new();
        for (h, reason) in headers.into_iter().zip(reasons) {
            if reason.is_some() {
                found.push(OpenedMessage {
                    header: h,
                    reason,
                    files: Vec::new(),
                });
                continue;
            }
            if !raw.contains_key(&h.key) && next < trusted.len() {
                let end = (next + FETCH_AT_ONCE).min(trusted.len());
                raw = self.mailbox.fetch(&trusted[next..end])?;
                next = end;
            }
            let body = raw.remove(&h.key).unwrap_or_default();
            let body = body.as_slice();
            let by_household = h.sent_from_here || own.contains(&mailbox(&h.sender));
            let mut addresses = vec![mailbox(&h.sender)];
            addresses.extend(recipients(body));
            let subject = if by_household {
                h.subject.clone()
            } else {
                String::new()
            };
            // One file per content: the same file twice in an email is read once.
            let mut attached: Vec<(String, Attachment)> = Vec::new();
            for a in attachments(body).into_iter().take(MAX_FILES_PER_EMAIL) {
                let d = digest(&a.content);
                match attached.iter_mut().find(|(k, _)| *k == d) {
                    Some(slot) => slot.1 = a,
                    None => attached.push((d, a)),
                }
            }
            let mut files = Vec::new();
            let any = !attached.is_empty();
            for (d, a) in attached {
                if settled.contains(&(h.key.clone(), d.clone())) {
                    continue;
                }
                let repeated = seen.contains(&d);
                files.push(open(
                    &h,
                    &d,
                    &a,
                    &people,
                    &addresses,
                    &subject,
                    cams.as_deref(),
                    repeated,
                ));
                seen.insert(d);
            }
            let reason = if any {
                None
            } else {
                Some("no PDF or CSV attached")
            };
            found.push(OpenedMessage {
                header: h,
                reason,
                files,
            });
        }
        Ok(found)
    }

    /// A file seen before, fetched again. Its email was trusted then, and cannot have
    /// changed.
    ///
    /// # Errors
    /// `MailboxUnavailable`; `Conflict` when the email is gone or the file cannot be opened.
    pub fn reopen(&self, row: &InboxFile, member_id: i64) -> ServiceResult<OpenedFile> {
        let raw = self.mailbox.fetch(std::slice::from_ref(&row.message_key))?;
        let body = raw.get(&row.message_key).map_or(&[][..], Vec::as_slice);
        let same = attachments(body)
            .into_iter()
            .find(|a| digest(&a.content) == row.digest)
            .ok_or_else(|| {
                ServiceError::Conflict(
                    "This email is no longer in the mailbox. Send the file again.".into(),
                )
            })?;
        let opened = open_file(
            &same.filename,
            &same.content,
            &self.people()?,
            self.secrets.get(CAMS_PASSWORD)?.as_deref(),
        )
        .map_err(|e| ServiceError::Conflict(format!("This file cannot be opened: {e}.")))?;
        Ok(OpenedFile {
            header: MessageHeader {
                key: row.message_key.clone(),
                sender: row.sender.clone(),
                subject: row.subject.clone(),
                received_at: row.received_at,
                dkim_domains: Vec::new(),
                sent_from_here: false,
            },
            digest: row.digest.clone(),
            filename: row.filename.clone(),
            status: "ready",
            reason: None,
            kind: row.kind.clone(),
            member_id: Some(member_id),
            content: opened.content,
        })
    }

    /// What each waiting file is and whose. Nothing is saved.
    ///
    /// # Errors
    /// As [`InboxService::open_waiting`].
    pub fn identify(&self) -> ServiceResult<Vec<IdentifiedMessage>> {
        Ok(self
            .open_waiting(&HashSet::new(), &HashSet::new())?
            .into_iter()
            .map(|m| IdentifiedMessage {
                key: m.header.key,
                sender: m.header.sender,
                subject: m.header.subject,
                received_at: m.header.received_at,
                status: if m.reason.is_some() {
                    "ignored"
                } else {
                    "read"
                },
                reason: m.reason,
                files: m
                    .files
                    .into_iter()
                    .map(|f| IdentifiedFile {
                        filename: f.filename,
                        kind: f.kind,
                        member_id: f.member_id,
                        status: f.status,
                        reason: f.reason,
                    })
                    .collect(),
            })
            .collect())
    }
}

#[allow(clippy::too_many_arguments)]
fn open(
    h: &MessageHeader,
    digest: &str,
    a: &Attachment,
    people: &[Person],
    addresses: &[String],
    subject: &str,
    cams: Option<&str>,
    repeated: bool,
) -> OpenedFile {
    let result = |status, reason: Option<&str>, kind: Option<&str>, member_id, content: Vec<u8>| {
        OpenedFile {
            header: h.clone(),
            digest: digest.to_owned(),
            filename: a.filename.clone(),
            status,
            reason: reason.map(str::to_owned),
            kind: kind.map(str::to_owned),
            member_id,
            content,
        }
    };
    if repeated {
        return result(
            "duplicate",
            Some("the same file is in another email"),
            None,
            None,
            Vec::new(),
        );
    }
    let opened = match open_file(&a.filename, &a.content, people, cams) {
        Ok(o) => o,
        Err(e) => return result("waiting", Some(e.0), None, None, Vec::new()),
    };
    let Some(kind) = file_kind(&a.filename, &opened.text) else {
        return result(
            "waiting",
            Some("did not recognise this statement"),
            None,
            None,
            Vec::new(),
        );
    };
    let (member_id, unsure) = match find_member(&opened, people, addresses, subject) {
        Ok(id) => (Some(id), None),
        Err(why) => (None, Some(why)),
    };
    let reason =
        unsure.or_else(|| (!IMPORTABLE.contains(&kind)).then_some("format not supported yet"));
    let status = if reason.is_some() { "waiting" } else { "ready" };
    result(status, reason, Some(kind), member_id, opened.content)
}
