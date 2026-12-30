//! The statements mailbox: what was read and what waits, its settings, the monthly
//! statements that have not come, and the check itself.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use std::collections::BTreeMap;

use dhan_ports::{Store, TrialCopy};
use dhan_services::inbox::{
    CheckResponse, CheckedFile, ConnectionTest, InboxSettings, Missing, SettingsUpdate,
    SummaryEmail,
};
use dhan_services::scheduler::JobStatus;
use dhan_services::{ServiceError, ServiceResult};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Shared, run};
use crate::extract::{Body, Ids, Params, py_bool};

/// The longest CAMS password taken.
const MOST_PASSWORD: usize = 128;
/// The most members, and addresses for one member, in one change.
const MOST_MEMBERS: usize = 100;
const MOST_ADDRESSES: usize = 20;

/// What becomes of a read file.
const STATUSES: [&str; 5] = ["waiting", "saved", "matched", "dismissed", "duplicate"];

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Filter {
    /// `waiting`, `saved`, `matched`, `dismissed` or `duplicate`; all when left out.
    status: Option<String>,
}

/// The inbox page.
#[derive(Serialize)]
pub(crate) struct InboxPage {
    /// `None` when the secret store cannot be read here; `settings_message` says why.
    settings: Option<InboxSettings>,
    settings_message: Option<String>,
    /// Whether this server runs the jobs by itself, and each job's last run.
    status: Value,
    files: Vec<CheckedFile>,
    missing: Vec<Missing>,
}

#[utoipa::path(get, path = "/api/inbox", tag = "inbox", params(Filter),
    responses((status = 200, description = "`settings` (never a secret; null with `settings_message` where the secret store cannot be read), `status` of the jobs, the `files` read, the `missing` statements")))]
pub(crate) async fn page<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(filter): Params<Filter>,
) -> Answer<InboxPage> {
    if filter
        .status
        .as_deref()
        .is_some_and(|s| !STATUSES.contains(&s))
    {
        return Err(ServiceError::Invalid(
            "query.status: waiting, saved, matched, dismissed or duplicate".into(),
        )
        .into());
    }
    let app = app.0;
    let page = crate::error::blocking(move || -> ServiceResult<InboxPage> {
        let check = app.statement_check();
        let jobs: BTreeMap<&str, JobStatus> = app.scheduler().status()?;
        let mut status = json!(jobs);
        status["enabled"] = json!(app.options.scheduled);
        // Without a secret store (a Linux server with no desktop keyring) the rest still shows.
        let (settings, settings_message) = match app.inbox().settings() {
            Ok(settings) => (Some(settings), None),
            Err(ServiceError::SecretStoreUnavailable(why)) => (None, Some(why)),
            Err(e) => return Err(e),
        };
        Ok(InboxPage {
            settings,
            settings_message,
            status,
            files: check.files(filter.status.as_deref())?,
            missing: check.missing(app.clock().now())?,
        })
    })
    .await?;
    Ok(axum::Json(page))
}

/// Anything left out keeps its saved value. Secrets go to the system's secret store and are
/// never sent back.
#[derive(Deserialize, ToSchema)]
pub(crate) struct Settings {
    address: Option<String>,
    /// The Google app password: 16 letters.
    app_password: Option<String>,
    /// The password of CAMS statements.
    cams_password: Option<String>,
    /// Member ID to birth date, for statement passwords.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, String>)]
    birth_dates: BTreeMap<i64, Date>,
    /// Member ID to the addresses statements come to; replaces each member's list given.
    #[serde(default)]
    member_addresses: BTreeMap<i64, Vec<String>>,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never a password, an address or a birth date.
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

#[utoipa::path(put, path = "/api/inbox/settings", tag = "inbox", request_body = Settings,
    responses((status = 200, description = "What is set; says that a secret exists, never what it is"), (status = 422)))]
pub(crate) async fn settings<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(body): Body<Settings>,
) -> Answer<InboxSettings> {
    // Bounded here, before anything reaches the secret store or the database.
    if body
        .cams_password
        .as_ref()
        .is_some_and(|p| p.chars().count() > MOST_PASSWORD)
    {
        return Err(ServiceError::Invalid("body.cams_password: too long".into()).into());
    }
    if body.member_addresses.len() > MOST_MEMBERS
        || body.birth_dates.len() > MOST_MEMBERS
        || body
            .member_addresses
            .values()
            .any(|a| a.len() > MOST_ADDRESSES)
    {
        return Err(ServiceError::Invalid("body: too many members or addresses".into()).into());
    }
    let update = SettingsUpdate {
        address: body.address,
        app_password: body.app_password,
        cams_password: body.cams_password,
        birth_dates: body.birth_dates,
        member_addresses: body.member_addresses,
    };
    let saved = run(app.0, move |app| {
        app.inbox().save_settings(update, app.clock().today())
    })
    .await?;
    Ok(axum::Json(saved))
}

#[utoipa::path(post, path = "/api/inbox/test", tag = "inbox",
    responses((status = 200, description = "Whether the mailbox can be read, and how many emails wait")))]
pub(crate) async fn test<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<ConnectionTest> {
    Ok(axum::Json(
        run(app.0, |app| app.inbox().test_connection()).await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct DryRun {
    /// Say what would happen, and save nothing.
    #[serde(default, deserialize_with = "py_bool")]
    dry_run: bool,
}

#[utoipa::path(post, path = "/api/inbox/check", tag = "inbox", params(DryRun),
    responses((status = 200, description = "What became of each file; only files that raise no doubt are saved"),
              (status = 409, description = "A check is already running")))]
pub(crate) async fn check<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(d): Params<DryRun>,
) -> Answer<CheckResponse> {
    let app = app.0;
    let done = crate::error::blocking(move || -> ServiceResult<CheckResponse> {
        if d.dry_run {
            app.statement_check().check(true)
        } else {
            app.check_now()
        }
    })
    .await?;
    Ok(axum::Json(done))
}

/// The last summary email.
#[derive(Serialize)]
pub(crate) struct LastEmail {
    at: String,
    outcome: SummaryEmail,
}

#[utoipa::path(get, path = "/api/inbox/summary-email", tag = "inbox",
    responses((status = 200, description = "When the last summary email was tried since the server started (`at`), and its `outcome`: `sent_to` an address, `not_sent` with why, or `no_address`. Null before the first")))]
pub(crate) async fn summary_email<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
) -> Answer<Option<LastEmail>> {
    let last = app.0.last_summary_email();
    Ok(axum::Json(last.map(|(at, outcome)| LastEmail {
        at: dhan_services::pytime::local(at),
        outcome,
    })))
}

/// What to do with a waiting file.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    /// Save it in spite of its reasons.
    Approve,
    Dismiss,
    /// Put a dismissed file back among those waiting.
    Restore,
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct FileAction {
    action: Action,
    /// Whose file it is, when the app could not tell (approve only).
    member_id: Option<i64>,
}

#[utoipa::path(post, path = "/api/inbox/files/{file_id}", tag = "inbox", request_body = FileAction,
    params(("file_id" = i64, Path)),
    responses((status = 200, description = "The file"), (status = 404),
              (status = 409, description = "Its reasons are no longer the ones shown")))]
pub(crate) async fn file<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Body(body): Body<FileAction>,
) -> Answer<CheckedFile> {
    let app = app.0;
    let done = crate::error::blocking(move || match body.action {
        Action::Approve => app.statement_check().approve(id, body.member_id),
        Action::Dismiss => app.statement_check().dismiss(id),
        Action::Restore => app.statement_check().restore(id),
    })
    .await?;
    Ok(axum::Json(done))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct Later {
    member_id: i64,
    /// A monthly statement: `cdsl`, `mfcentral`, `nps`, `ibkr`, `fidelity_open`, `paasa`.
    kind: String,
}

#[utoipa::path(post, path = "/api/inbox/missing/later", tag = "inbox", request_body = Later,
    responses((status = 200, description = "`hidden_until`: not mentioned, here or in the monthly email, till then"),
              (status = 404), (status = 422)))]
pub(crate) async fn later<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(body): Body<Later>,
) -> Answer<Value> {
    let app = app.0;
    let until = crate::error::blocking(move || {
        app.statement_check()
            .remind_later(body.member_id, &body.kind, app.clock().today())
    })
    .await?;
    Ok(axum::Json(json!({"hidden_until": until})))
}
