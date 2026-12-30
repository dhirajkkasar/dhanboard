//! Check now: import what the mailbox holds, saving only what raises no doubt. Ported from
//! `app/services/inbox/check_service.py`.
//!
//! Every file is first imported into a throwaway copy of the database. Only if that shows
//! no problem is it imported for real. A dry run does the same with a copy in place of the
//! real one.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex, TryLockError};

use dhan_importers::ImportOptions;
use dhan_importers::inbox::IMPORTABLE;
use dhan_ports::{Backup, Clock, InboxFile, Notifier, Store, Stored, TrialCopy};
use jiff::Timestamp;
use jiff::civil::Date;
use regex::Regex;
use serde::Serialize;

use super::expected::{MONTHLY, Missing, missing_statements, one_month_after};
use super::service::{InboxService, OpenedFile, OpenedMessage};
use crate::error::{ServiceError, ServiceResult};
use crate::imports::commit::{TxnPreview, preview_of};
use crate::imports::trial::demat_notes_now;
use crate::imports::{FileToRead, ImportService, format_of};

/// One check at a time, in this program.
static RUNNING: Mutex<()> = Mutex::new(());

const DONE: [&str; 3] = ["saved", "matched", "dismissed"];

/// What became of a file, or in a dry run would. `matched` means everything in it was
/// already in the tracker. `reasons` says why a file waits; on a saved or matched file, what
/// else it showed.
#[derive(Clone, PartialEq, Serialize)]
pub struct CheckedFile {
    pub id: Option<i64>,
    pub filename: String,
    pub sender: String,
    pub subject: String,
    #[serde(serialize_with = "crate::pytime::local_time_opt")]
    pub received_at: Option<Timestamp>,
    pub kind: Option<String>,
    pub member_id: Option<i64>,
    /// `saved`, `matched`, `waiting`, `duplicate` or `dismissed`.
    pub status: String,
    pub reasons: Vec<String>,
    pub added: i64,
    pub matched: i64,
    pub batch_id: Option<i64>,
    /// Only in the answer to a check.
    pub new: Vec<TxnPreview>,
}

impl std::fmt::Debug for CheckedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedFile")
            .field("id", &self.id)
            .field("status", &self.status)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl From<Stored<InboxFile>> for CheckedFile {
    fn from(r: Stored<InboxFile>) -> CheckedFile {
        let r = r.row;
        CheckedFile {
            id: Some(r.id),
            filename: r.filename,
            sender: r.sender,
            subject: r.subject,
            received_at: r.received_at,
            kind: r.kind,
            member_id: r.member_id,
            status: r.status,
            reasons: r.reasons,
            added: r.added,
            matched: r.matched,
            batch_id: r.batch_id,
            new: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckResponse {
    pub dry_run: bool,
    pub files: Vec<CheckedFile>,
    /// Emails from others, or without a statement.
    pub ignored: usize,
    /// Why, with a count for each. Left out when none was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored_by: Vec<IgnoredBy>,
    /// Which: those most likely to be a statement first, then the newest. Only in this answer; never
    /// stored or logged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored_emails: Vec<IgnoredEmail>,
}

/// What came of a check's summary email.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryEmail {
    SentTo(String),
    /// No one has an address to send it to.
    NoAddress,
    /// Why it could not go; safe to show.
    NotSent(String),
}

impl std::fmt::Debug for SummaryEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the address: this can reach a log.
        f.write_str(match self {
            SummaryEmail::SentTo(_) => "SentTo",
            SummaryEmail::NoAddress => "NoAddress",
            SummaryEmail::NotSent(_) => "NotSent",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IgnoredBy {
    pub reason: &'static str,
    pub count: usize,
}

/// An email that was not used, to tell a missed statement from the rest.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct IgnoredEmail {
    pub reason: &'static str,
    /// The sender's domain.
    pub domain: String,
    pub subject: String,
    pub received_at: Option<Timestamp>,
    pub may_have_file: bool,
    /// Its subject reads like a statement's, and it may have a file.
    pub likely_statement: bool,
    /// The full address of such an email, so that it can be saved for its owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
}

/// Says only why: a subject or sender can name a person or an account.
impl std::fmt::Debug for IgnoredEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IgnoredEmail")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// The most ignored emails an answer lists; the counts are of all.
const MAX_IGNORED_LISTED: usize = 200;

/// Whether a subject reads like that of a statement, forwarded or not.
fn like_a_statement(subject: &str) -> bool {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(statements?|e?cas|contract notes?|trade ?book|holdings?|passbook|(fixed )?deposits?|fds?|folios?|cams|kfintech|cdsl|nsdl|cots|nps|epf|ppf|demat)\b",
        )
        .expect("pattern")
    });
    WORDS.is_match(subject)
}

/// The ignored emails, by reason and one by one.
fn ignored(messages: &[OpenedMessage]) -> (Vec<IgnoredBy>, Vec<IgnoredEmail>) {
    let mut by: Vec<IgnoredBy> = Vec::new();
    let mut emails = Vec::new();
    for m in messages {
        let Some(reason) = m.reason else { continue };
        match by.iter_mut().find(|b| b.reason == reason) {
            Some(b) => b.count += 1,
            None => by.push(IgnoredBy { reason, count: 1 }),
        }
        let h = &m.header;
        let domain = h.sender.rsplit_once('@').map_or("", |(_, d)| d);
        let likely_statement = h.may_have_file && like_a_statement(&h.subject);
        emails.push(IgnoredEmail {
            reason,
            domain: dhan_pytext::lower(domain),
            subject: h.subject.chars().take(200).collect(),
            received_at: h.received_at,
            may_have_file: h.may_have_file,
            likely_statement,
            sender: likely_statement.then(|| h.sender.clone()),
        });
    }
    by.sort_by_key(|b| std::cmp::Reverse(b.count));
    emails.sort_by_key(|e| std::cmp::Reverse((e.likely_statement, e.may_have_file, e.received_at)));
    emails.truncate(MAX_IGNORED_LISTED);
    (by, emails)
}

/// What a trial import showed.
#[derive(Default)]
struct Trial {
    /// Cannot be imported at all.
    problems: Vec<String>,
    /// Could be, if the user agrees.
    doubts: Vec<String>,
    /// Worth telling, but no reason to wait.
    notes: Vec<String>,
    balances_differ: bool,
    added: i64,
    matched: i64,
    changes: i64,
    new: Vec<TxnPreview>,
}

impl Trial {
    fn reasons(&self) -> Vec<String> {
        self.problems.iter().chain(&self.doubts).cloned().collect()
    }
    fn shown(&self) -> Vec<String> {
        self.problems
            .iter()
            .chain(&self.doubts)
            .chain(&self.notes)
            .cloned()
            .collect()
    }
}

/// Builds the import service for a store: the real one, or a copy for a dry run.
pub type Imports<S> = Arc<dyn Fn(Arc<S>) -> ImportService<S> + Send + Sync>;

pub struct StatementCheckService<S> {
    store: Arc<S>,
    inbox: InboxService<S>,
    imports: Imports<S>,
    backup: Arc<dyn Backup>,
    clock: Arc<dyn Clock>,
    /// Values changed: today's snapshot, for the net worth chart.
    after_save: Option<Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    notifier: Arc<dyn Notifier>,
}

impl<S> std::fmt::Debug for StatementCheckService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatementCheckService")
            .finish_non_exhaustive()
    }
}

fn one_at_a_time() -> ServiceResult<std::sync::MutexGuard<'static, ()>> {
    match RUNNING.try_lock() {
        Ok(g) => Ok(g),
        Err(TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(TryLockError::WouldBlock) => {
            Err(ServiceError::Conflict("A check is already running.".into()))
        }
    }
}

fn result(f: &OpenedFile, status: &str, reasons: Vec<String>) -> CheckedFile {
    CheckedFile {
        id: None,
        filename: f.filename.clone(),
        sender: f.header.sender.clone(),
        subject: f.header.subject.clone(),
        received_at: f.header.received_at,
        kind: f.kind.clone(),
        member_id: f.member_id,
        status: status.to_owned(),
        reasons,
        added: 0,
        matched: 0,
        batch_id: None,
        new: Vec::new(),
    }
}

/// Saves for real, after one backup before the first.
struct Saver<'a, S> {
    imports: ImportService<S>,
    backup: Option<&'a dyn Backup>,
}

impl<S: Store + TrialCopy> Saver<'_, S> {
    fn save(&mut self, f: &OpenedFile) -> ServiceResult<(Option<i64>, Vec<String>)> {
        if let Some(b) = self.backup.take() {
            b.take().map_err(|_| {
                ServiceError::BackupFailed(
                    "The backup before saving failed, so nothing was saved.".into(),
                )
            })?;
        }
        let staged = self.imports.read(&file_to_read(f, f.member_id))?;
        Ok(match self.imports.commit_or_nothing(&staged)? {
            Ok(done) => (done.batch_id, Vec::new()),
            Err(errors) => (None, errors),
        })
    }
}

fn file_to_read(f: &OpenedFile, member_id: Option<i64>) -> FileToRead<'_> {
    FileToRead {
        source: f.kind.as_deref().unwrap_or(""),
        format: format_of(&f.filename),
        content: &f.content,
        member_id,
        options: ImportOptions {
            filename: f.filename.clone(),
            user_inputs: None,
        },
        subject: Some(&f.header.subject),
    }
}

/// Tries a file on a copy of `imports`' store.
fn trial<S: Store + TrialCopy>(
    imports: &ImportService<S>,
    f: &OpenedFile,
    member_id: i64,
) -> Trial {
    let staged = match imports.read(&file_to_read(f, Some(member_id))) {
        Ok(s) => s,
        Err(ServiceError::Store(_)) => {
            return Trial {
                problems: vec!["the file could not be read".into()],
                ..Trial::default()
            };
        }
        Err(e) => {
            return Trial {
                problems: vec![e.to_string()],
                ..Trial::default()
            };
        }
    };
    let new = preview_of(String::new(), &staged.result).transactions;
    match imports.try_on_copy(&staged) {
        Ok((done, found)) => Trial {
            problems: done.errors,
            doubts: found.doubts,
            notes: found.notes,
            balances_differ: found.balances_differ,
            added: i64::try_from(done.inserted).unwrap_or(i64::MAX),
            matched: i64::try_from(done.skipped).unwrap_or(i64::MAX),
            changes: found.changes,
            new,
        },
        Err(ServiceError::Store(_)) => Trial {
            problems: vec!["the file could not be read".into()],
            ..Trial::default()
        },
        Err(e) => Trial {
            problems: vec![e.to_string()],
            ..Trial::default()
        },
    }
}

fn save_with<S: Store + TrialCopy>(
    save: &mut Saver<'_, S>,
    f: &OpenedFile,
    t: Trial,
) -> ServiceResult<CheckedFile> {
    if t.changes == 0 {
        return Ok(CheckedFile {
            matched: t.matched,
            ..result(f, "matched", t.notes)
        });
    }
    let (batch_id, errors) = save.save(f)?;
    if !errors.is_empty() {
        return Ok(result(f, "waiting", errors));
    }
    Ok(CheckedFile {
        added: t.added,
        matched: t.matched,
        new: t.new,
        batch_id,
        ..result(f, "saved", t.notes)
    })
}

fn import_or_wait<S: Store + TrialCopy>(
    save: &mut Saver<'_, S>,
    f: &OpenedFile,
    t: Trial,
) -> ServiceResult<CheckedFile> {
    if t.reasons().is_empty() {
        return save_with(save, f, t);
    }
    Ok(CheckedFile {
        added: t.added,
        matched: t.matched,
        ..result(f, "waiting", t.shown())
    })
    .map(|mut c| {
        c.new = t.new;
        c
    })
}

/// Keeps what became of a file; the answer gets the row's ID.
fn record<S: Store>(target: &S, f: &OpenedFile, result: &mut CheckedFile) -> ServiceResult<()> {
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let row = target.write(|r| {
        r.save_inbox_file(&InboxFile {
            id: 0,
            message_key: f.header.key.clone(),
            digest: f.digest.clone(),
            filename: cut(&f.filename, 255),
            sender: cut(&f.header.sender, 255),
            subject: cut(&f.header.subject, 500),
            received_at: f.header.received_at,
            kind: f.kind.clone(),
            member_id: f.member_id,
            status: result.status.clone(),
            reasons: result.reasons.clone(),
            added: result.added,
            matched: result.matched,
            batch_id: result.batch_id,
            updated_at: Timestamp::UNIX_EPOCH,
        })
    })?;
    result.id = Some(row.id);
    Ok(())
}

impl<S: Store + TrialCopy> StatementCheckService<S> {
    pub fn new(
        store: Arc<S>,
        inbox: InboxService<S>,
        imports: Imports<S>,
        backup: Arc<dyn Backup>,
        clock: Arc<dyn Clock>,
        notifier: Arc<dyn Notifier>,
    ) -> StatementCheckService<S> {
        StatementCheckService {
            store,
            inbox,
            imports,
            backup,
            clock,
            after_save: None,
            notifier,
        }
    }

    /// What to run once something was saved, such as today's snapshot.
    #[must_use]
    pub fn after_save(mut self, f: Arc<dyn Fn() -> Result<(), String> + Send + Sync>) -> Self {
        self.after_save = Some(f);
        self
    }

    pub fn inbox(&self) -> &InboxService<S> {
        &self.inbox
    }

    fn saved(&self) {
        if let Some(f) = &self.after_save {
            // A failed snapshot does not undo the check.
            let _ = f();
        }
    }

    /// Reads the mailbox and imports what raises no doubt; a dry run does it on a copy.
    ///
    /// # Errors
    /// `Conflict` when a check is running; `MailboxUnavailable`; `Failed` when the backup
    /// before saving fails.
    pub fn check(&self, dry_run: bool) -> ServiceResult<CheckResponse> {
        let found = {
            let _running = one_at_a_time()?;
            if dry_run {
                let copy = Arc::new(self.store.trial_copy()?);
                return self.check_on(&copy, true);
            }
            self.check_on(&self.store, false)?
        };
        if found.files.iter().any(|f| f.status == "saved") {
            self.saved();
        }
        let waiting = found.files.iter().filter(|f| f.status == "waiting").count();
        let missing = self.missing(self.clock.now())?.len();
        if waiting > 0 || missing > 0 {
            let mut said = Vec::new();
            if waiting > 0 {
                said.push(format!(
                    "{waiting} file{} waiting for you",
                    if waiting > 1 { "s are" } else { " is" }
                ));
            }
            if missing > 0 {
                said.push(format!(
                    "{missing} monthly statement{} not come",
                    if missing > 1 { "s have" } else { " has" }
                ));
            }
            self.notifier.notify(
                "Portfolio tracker",
                &format!("{}. See the Imports page.", said.join(" and ")),
            );
        }
        Ok(found)
    }

    fn check_on(&self, target: &Arc<S>, dry_run: bool) -> ServiceResult<CheckResponse> {
        let rows = target.read(|r| r.inbox_files(None))?;
        let settled: HashSet<(String, String)> = rows
            .iter()
            .filter(|r| r.status != "waiting")
            .map(|r| (r.message_key.clone(), r.digest.clone()))
            .collect();
        let done: HashSet<String> = rows
            .iter()
            .filter(|r| DONE.contains(&r.status.as_str()))
            .map(|r| r.digest.clone())
            .collect();
        let messages = self.inbox.open_waiting(&settled, &done)?;
        let files: Vec<&OpenedFile> = messages.iter().flat_map(|m| &m.files).collect();
        let mut results: Vec<Option<CheckedFile>> = files
            .iter()
            .map(|f| {
                (f.status != "ready").then(|| {
                    result(
                        f,
                        f.status,
                        f.reason.iter().filter(|r| !r.is_empty()).cloned().collect(),
                    )
                })
            })
            .collect();

        let imports = (self.imports)(Arc::clone(target));
        let mut save = Saver {
            imports: (self.imports)(Arc::clone(target)),
            backup: (!dry_run).then_some(self.backup.as_ref()),
        };
        let mut queue: Vec<usize> = (0..files.len())
            .filter(|i| files[*i].status == "ready")
            .collect();
        while !queue.is_empty() {
            let (mut held, mut progress) = (Vec::new(), false);
            for i in queue {
                let f = files[i];
                let t = trial(&imports, f, f.member_id.unwrap_or_default());
                let differ = t.balances_differ;
                let mut r = import_or_wait(&mut save, f, t)?;
                if r.status == "saved" {
                    progress = true;
                    record(target.as_ref(), f, &mut r)?;
                } else if differ {
                    held.push(i);
                }
                results[i] = Some(r);
            }
            // A statement can be waiting for an earlier one that was further down.
            queue = if progress { held } else { Vec::new() };
        }

        let mut found = Vec::with_capacity(files.len());
        for (f, r) in files.iter().zip(results) {
            let mut r = r.unwrap_or_else(|| result(f, "waiting", Vec::new()));
            record(target.as_ref(), f, &mut r)?;
            found.push(r);
        }
        target.write(|r| -> ServiceResult<()> {
            let waiting: HashSet<String> = r
                .inbox_files(Some("waiting"))?
                .into_iter()
                .map(|f| f.row.message_key)
                .collect();
            for m in &messages {
                if m.reason.is_none() && !waiting.contains(&m.header.key) {
                    r.add_message(&m.header.key, "read", None)?;
                }
            }
            Ok(())
        })?;
        if dry_run {
            for r in &mut found {
                r.id = None;
                r.batch_id = None;
            }
        }
        let (ignored_by, ignored_emails) = ignored(&messages);
        Ok(CheckResponse {
            dry_run,
            files: found,
            ignored: messages.iter().filter(|m| m.reason.is_some()).count(),
            ignored_by,
            ignored_emails,
        })
    }

    /// The files read, with one status or all. What a demat statement differed on is compared
    /// again with the holdings as they are now.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn files(&self, status: Option<&str>) -> ServiceResult<Vec<CheckedFile>> {
        self.store.read(|r| {
            let mut files = Vec::new();
            for row in r.inbox_files(status)? {
                let mut file = CheckedFile::from(row);
                if file.kind.as_deref() == Some("cdsl")
                    && matches!(file.status.as_str(), "saved" | "matched")
                {
                    file.reasons = demat_notes_now(r, file.member_id, &file.reasons)?;
                }
                files.push(file);
            }
            Ok(files)
        })
    }

    /// Monthly statements that have not come for a member who gets them.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn missing(&self, now: Timestamp) -> ServiceResult<Vec<Missing>> {
        late_statements(&*self.store, now)
    }

    /// Leaves a statement out of the missing ones for a month.
    ///
    /// # Errors
    /// `Invalid` for a kind that is not monthly; `NotFound` for an unknown member.
    pub fn remind_later(&self, member_id: i64, kind: &str, today: Date) -> ServiceResult<Date> {
        if !MONTHLY.contains(&kind) {
            // Never the kind sent: a fixed message that names the monthly ones.
            let mut kinds: Vec<&str> = MONTHLY.to_vec();
            kinds.sort_unstable();
            return Err(ServiceError::Invalid(format!(
                "That is not a monthly statement, so there is no reminder for it; these are: {}.",
                kinds.join(", ")
            )));
        }
        let until = one_month_after(today);
        self.store.write(|r| -> ServiceResult<()> {
            if r.member(member_id)?.is_none() {
                return Err(ServiceError::NotFound(format!(
                    "There is no member with ID {member_id}."
                )));
            }
            r.hide_reminder(member_id, kind, until)?;
            Ok(())
        })?;
        Ok(until)
    }

    fn waiting(&self, file_id: i64) -> ServiceResult<Stored<InboxFile>> {
        let row = self
            .store
            .read(|r| r.inbox_file(file_id))?
            .ok_or_else(|| ServiceError::NotFound(format!("There is no inbox file {file_id}.")))?;
        if row.status != "waiting" {
            return Err(ServiceError::Conflict(format!(
                "This file is not waiting: it is {}.",
                row.status
            )));
        }
        Ok(row)
    }

    fn finish(&self, message_key: &str) -> ServiceResult<()> {
        self.store.write(|r| -> ServiceResult<()> {
            if r.inbox_files(Some("waiting"))?
                .iter()
                .all(|f| f.message_key != message_key)
            {
                r.add_message(message_key, "read", None)?;
            }
            Ok(())
        })
    }

    /// Saves a waiting file in spite of its doubts, provided they are still the ones the
    /// user saw.
    ///
    /// # Errors
    /// `NotFound`; `Conflict` when it is not waiting, cannot be read yet, has no member, or
    /// would now do something else; `Invalid` for an unknown member.
    pub fn approve(&self, file_id: i64, member_id: Option<i64>) -> ServiceResult<CheckedFile> {
        let result = {
            let _running = one_at_a_time()?;
            let shown = self.waiting(file_id)?;
            if let Some(m) = member_id
                && self.store.read(|r| r.member(m))?.is_none()
            {
                return Err(ServiceError::Invalid(format!(
                    "There is no member with ID {m}."
                )));
            }
            let member_id = member_id.or(shown.member_id);
            if !shown
                .kind
                .as_deref()
                .is_some_and(|k| IMPORTABLE.contains(&k))
            {
                return Err(ServiceError::Conflict(
                    "The tracker cannot read this kind of file yet, so there is nothing to save."
                        .into(),
                ));
            }
            let Some(member_id) = member_id else {
                return Err(ServiceError::Conflict(
                    "Say which member this file belongs to.".into(),
                ));
            };
            let f = self.inbox.reopen(&shown, member_id)?;
            let imports = (self.imports)(Arc::clone(&self.store));
            let t = trial(&imports, &f, member_id);
            if !t.problems.is_empty() || (!t.reasons().is_empty() && t.shown() != shown.reasons) {
                let mut waiting = result(&f, "waiting", t.shown());
                record(self.store.as_ref(), &f, &mut waiting)?;
                return Err(ServiceError::Conflict(if t.problems.is_empty() {
                    format!(
                        "What this file would do has changed since the last check: {}",
                        t.reasons().join("; ")
                    )
                } else {
                    t.problems.join("; ")
                }));
            }
            let mut save = Saver {
                imports: (self.imports)(Arc::clone(&self.store)),
                backup: Some(self.backup.as_ref()),
            };
            let mut done = save_with(&mut save, &f, t)?;
            record(self.store.as_ref(), &f, &mut done)?;
            self.finish(&f.header.key)?;
            done
        };
        if result.status == "saved" {
            self.saved();
        }
        Ok(result)
    }

    /// Sets a waiting file aside.
    ///
    /// # Errors
    /// `NotFound`, or `Conflict` when it is not waiting.
    pub fn dismiss(&self, file_id: i64) -> ServiceResult<CheckedFile> {
        let _running = one_at_a_time()?;
        let row = self.waiting(file_id)?;
        let key = row.message_key.clone();
        let mut file = row.row;
        file.status = "dismissed".into();
        let saved = self.store.write(|r| r.save_inbox_file(&file))?;
        self.finish(&key)?;
        Ok(saved.into())
    }

    /// Puts a dismissed file back among those waiting. Its email is read again at the next
    /// check, which saves the file if nothing is wrong with it by then.
    ///
    /// # Errors
    /// `NotFound`, or `Conflict` when it is not dismissed.
    pub fn restore(&self, file_id: i64) -> ServiceResult<CheckedFile> {
        let _running = one_at_a_time()?;
        self.store.write(|r| {
            let mut file = r
                .inbox_file(file_id)?
                .ok_or_else(|| ServiceError::NotFound("File not found".into()))?
                .row;
            if file.status != "dismissed" {
                return Err(ServiceError::Conflict("This file is not dismissed.".into()));
            }
            file.status = "waiting".into();
            r.forget_message(&file.message_key)?;
            Ok(r.save_inbox_file(&file)?.into())
        })
    }
}

/// Monthly statements that have not come for a member who gets them, less those the user
/// asked to hear about later.
///
/// # Errors
/// When the store cannot be read.
pub fn late_statements<S: Store>(store: &S, now: Timestamp) -> ServiceResult<Vec<Missing>> {
    let today = now.to_zoned_datetime(jiff::tz::TimeZone::system()).date();
    let (hidden, files) = store.read(|r| -> ServiceResult<_> {
        Ok((r.reminders_hidden_on(today)?, r.inbox_files(None)?))
    })?;
    let late = missing_statements(
        files
            .into_iter()
            .map(|f| (f.row.member_id, f.row.kind, f.row.received_at)),
        now,
    );
    Ok(late
        .into_iter()
        .filter(|m| {
            !hidden
                .iter()
                .any(|(id, k)| *id == m.member_id && *k == m.kind)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::like_a_statement;

    #[test]
    fn a_statement_is_told_from_an_advert() {
        for yes in [
            "Fwd: July 2026, Consolidated Account Statement (CAS) with Attachment",
            "Fwd: CoTS for the month Jun-2026",
            "Asha HDFC FDs",
            "Fwd: Advice for your ICICI Bank Fixed Deposit XXXXXXXX1234",
            "Combined contract note",
        ] {
            assert!(like_a_statement(yes), "{yes}");
        }
        for no in [
            "Recruiters are noticing your profile",
            "Handpicked new jobs in case you missed them",
            "30% salary jumps",
        ] {
            assert!(!like_a_statement(no), "{no}");
        }
    }
}
