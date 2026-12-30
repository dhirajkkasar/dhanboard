//! Copies of the database, in the folder `BACKUP_DIR` names or in Google Drive: whether one can
//! be made, a copy now, and Google's sign-in, which ends at `/oauth/google` on this computer.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::connect_info::MockConnectInfo;
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{Extensions, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use dhan_ports::{OffsiteError, OffsitePlace, OffsiteStatus, Store, TrialCopy};
use dhan_services::ServiceResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Shared, run};
use crate::extract::{Body, Params};
use crate::{ApiError, App};

/// Where Google sends the browser back after a sign-in.
pub(crate) const RETURN_PATH: &str = "/oauth/google";
/// The answer where the server has no backup.
pub(crate) const NOT_HERE: &str = "Backup is not set up on this server.";
/// The longest folder name taken.
const MOST_FOLDER: usize = 100;

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct BackupStatus {
    /// Where copies go: `folder` (`BACKUP_DIR`) or `google_drive`.
    place: String,
    /// The server has a backup folder, or Google's client ID and secret.
    configured: bool,
    /// Copies can be made with nobody there: a folder, or a kept Google sign-in.
    signed_in: bool,
    /// What stops a copy, if anything.
    message: Option<String>,
    /// The folder copies go to: a path on this computer, or a Drive folder's name.
    folder: String,
    /// The Google account signed in, when known.
    account: Option<String>,
    /// The file on this computer that everything is kept in.
    #[serde(skip_serializing_if = "Option::is_none")]
    database: Option<String>,
    /// Where copies can go instead. Left out when the server's settings name the folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    places: Vec<PlaceView>,
    /// The key of the place chosen; not among `places` when it has gone from this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen: Option<String>,
}

/// A place that can be chosen.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct PlaceView {
    key: &'static str,
    name: &'static str,
    /// The folder: a path on this computer, or a Drive folder's name.
    folder: String,
}

/// The place to keep copies in from now on.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct ChosenPlace {
    /// A `key` of `places`. A path is not taken.
    place: String,
}

fn status_of<S: Store + TrialCopy + 'static>(app: &App<S>) -> ServiceResult<BackupStatus> {
    let status = app.offsite().map_or_else(
        || OffsiteStatus {
            message: Some(NOT_HERE.into()),
            ..OffsiteStatus::default()
        },
        |o| o.status(),
    );
    Ok(BackupStatus {
        places: app
            .backup_places()
            .iter()
            .map(|p| PlaceView {
                key: p.key,
                name: p.name,
                folder: p.offsite.status().folder,
            })
            .collect(),
        chosen: app.chosen_backup_place()?,
        database: app
            .options
            .database
            .as_ref()
            .map(|p| p.display().to_string()),
        ..BackupStatus::from(status)
    })
}

impl From<OffsiteStatus> for BackupStatus {
    fn from(s: OffsiteStatus) -> BackupStatus {
        BackupStatus {
            place: s.place.key().to_owned(),
            configured: s.configured,
            signed_in: s.signed_in,
            message: s.message,
            folder: s.folder,
            account: s.account,
            database: None,
            places: Vec::new(),
            chosen: None,
        }
    }
}

fn refused(e: OffsiteError) -> ApiError {
    match e {
        OffsiteError::NotSetUp(m) => ApiError::new(StatusCode::CONFLICT, "NOT_SET_UP", m),
        OffsiteError::SignInNeeded(m) => ApiError::new(StatusCode::CONFLICT, "SIGN_IN_NEEDED", m),
        OffsiteError::Failed(m) => ApiError::new(StatusCode::BAD_GATEWAY, "BACKUP_FAILED", m),
    }
}

#[utoipa::path(get, path = "/api/backup", tag = "app",
    responses((status = 200, body = BackupStatus)))]
pub(crate) async fn status<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<BackupStatus> {
    Ok(axum::Json(run(app.0, |app| status_of(app)).await?))
}

#[utoipa::path(put, path = "/api/backup/place", tag = "app", request_body = ChosenPlace,
    responses((status = 200, body = BackupStatus), (status = 404, description = "Not a place offered here"), (status = 422)))]
pub(crate) async fn choose<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(c): Body<ChosenPlace>,
) -> Answer<BackupStatus> {
    let status = run(app.0, move |app| {
        app.choose_backup_place(&c.place)?;
        status_of(app)
    })
    .await?;
    Ok(axum::Json(status))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Folder {
    /// The Drive folder for this copy; the configured one when left out.
    folder: Option<String>,
}

#[utoipa::path(post, path = "/api/backup", tag = "app", params(Folder),
    responses((status = 200, description = "The copy: `place` (`folder` or `google_drive`), `name`, `folder`, `file_id` (in a folder, the copy's path)"),
              (status = 409, description = "NOT_SET_UP (also a folder asked of a folder backup), SIGN_IN_NEEDED, or one is running"),
              (status = 502, description = "The copy could not be made")))]
pub(crate) async fn back_up<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(f): Params<Folder>,
) -> Answer<Value> {
    let folder = f
        .folder
        .map(|f| f.trim().to_owned())
        .filter(|f| !f.is_empty());
    if folder
        .as_deref()
        .is_some_and(|f| f.chars().count() > MOST_FOLDER || f.chars().any(char::is_control))
    {
        return Err(ApiError::invalid(
            "query.folder: at most 100 characters, without control characters",
        ));
    }
    let shared = Arc::clone(&app.0);
    let copy = run(app.0, move |_| shared.back_up(folder.as_deref()))
        .await?
        .map_err(refused)?;
    Ok(axum::Json(
        json!({"place": copy.place.key(), "name": copy.name, "folder": copy.folder, "file_id": copy.file_id}),
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Again {
    /// Sign in again even though a sign-in is kept, to use another Google account.
    #[serde(default)]
    again: bool,
}

#[utoipa::path(post, path = "/api/backup/sign-in", tag = "app", params(Again),
    responses((status = 200, description = "`url`: the address to open in a browser on this computer"),
              (status = 409, description = "NOT_SET_UP, ALREADY_SIGNED_IN, or not asked on this computer")))]
pub(crate) async fn sign_in<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(again): Params<Again>,
    request: Request,
) -> Answer<Value> {
    // Google sends the browser back to this computer only, and only a program on this computer
    // starts a sign-in.
    let not_here = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "NOT_ON_THIS_COMPUTER",
            "Sign in from the computer the server runs on, at http://localhost or 127.0.0.1.",
        )
    };
    if !from_this_computer(request.extensions()) {
        return Err(not_here());
    }
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .filter(|h| loopback(h))
        .map(str::to_owned)
        .ok_or_else(not_here)?;
    let return_to = format!("http://{host}{RETURN_PATH}");
    let url = run(app.0, move |app| {
        let Some(o) = app.offsite() else {
            return Ok(Err(refused(OffsiteError::NotSetUp(NOT_HERE.into()))));
        };
        let kept = o.status();
        // A folder has no sign-in: it says so itself.
        if kept.signed_in && !again.again && kept.place != OffsitePlace::Folder {
            return Ok(Err(ApiError::new(
                StatusCode::CONFLICT,
                "ALREADY_SIGNED_IN",
                format!(
                    "Already signed in to Google Drive{}. To use another account: dhan backup --sign-in-again",
                    kept.account.map_or_else(String::new, |a| format!(" as {a}"))
                ),
            )));
        }
        Ok(o.sign_in_at(&return_to).map_err(refused))
    })
    .await??;
    Ok(axum::Json(json!({ "url": url })))
}

/// The request came over loopback, whatever its `Host` says. With no peer known, it did not.
pub(crate) fn from_this_computer(extensions: &Extensions) -> bool {
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(p)| *p)
        // What a test serves in place of a connection, as axum's own extractor reads it.
        .or_else(|| extensions.get::<MockConnectInfo<SocketAddr>>().map(|m| m.0));
    // A dual-stack listener sees 127.0.0.1 as ::ffff:127.0.0.1.
    peer.is_some_and(|p| p.ip().to_canonical().is_loopback())
}

/// `localhost`, `127.0.0.1` or `[::1]`, with a port or without.
fn loopback(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((name, port)) => (name, port),
            None => return false,
        },
        None => host.find(':').map_or((host, ""), |i| host.split_at(i)),
    };
    let port_ok = port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    port_ok
        && matches!(
            name.to_ascii_lowercase().as_str(),
            "localhost" | "127.0.0.1" | "::1"
        )
}

#[derive(Debug, Deserialize)]
pub(crate) struct Returned {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

/// Google's return: the `state` names a sign-in this server started, so the page needs no
/// token. It answers a small page saying how it went.
pub(crate) async fn returned<S: Store + TrialCopy + 'static>(
    State(app): State<Arc<App<S>>>,
    Query(q): Query<Returned>,
    request: Request,
) -> Response {
    let outcome = match (q.state, q.code, q.error) {
        _ if !from_this_computer(request.extensions()) => {
            Err("Finish the sign-in in a browser on the computer the server runs on.".to_owned())
        }
        (_, _, Some(_)) => Err("Google did not give the sign-in.".to_owned()),
        (Some(state), Some(code), None) if state.len() <= 128 && code.len() <= 2048 => {
            match tokio::task::spawn_blocking(move || match app.offsite() {
                Some(o) => o.finish_sign_in(&state, &code).map_err(|e| e.to_string()),
                None => Err(NOT_HERE.into()),
            })
            .await
            {
                Ok(done) => done,
                Err(_) => Err("The sign-in stopped unexpectedly.".into()),
            }
        }
        _ => Err("This address needs Google's answer.".into()),
    };
    let (status, title, text) = match outcome {
        Ok(account) => (
            StatusCode::OK,
            "Signed in to Google Drive",
            format!(
                "Dhanboard can now keep copies in Google Drive{}. You can close this tab.",
                account.map_or_else(String::new, |a| format!(", in the account {a}"))
            ),
        ),
        Err(why) => (StatusCode::BAD_REQUEST, "Not signed in", why),
    };
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{title}</title><h1>{title}</h1><p>{}</p>",
        escape(&text)
    );
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(page),
    )
        .into_response()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page Google sends the browser back to, outside `/api`.
pub(crate) fn return_router<S: Store + TrialCopy + 'static>(app: Arc<App<S>>) -> Router {
    Router::new()
        .route(RETURN_PATH, axum::routing::get(returned::<S>))
        .with_state(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_names_are_loopback() {
        for ok in [
            "localhost",
            "localhost:8000",
            "127.0.0.1:8000",
            "[::1]:8000",
            "LOCALHOST:1",
        ] {
            assert!(loopback(ok), "{ok}");
        }
        for no in [
            "evil.test",
            "localhost.evil.test:8000",
            "127.0.0.1:80x",
            "[::1",
            "127.0.0.2:8000",
            "localhost:",
        ] {
            assert!(!loopback(no), "{no}");
        }
    }

    #[test]
    fn the_page_escapes_what_it_shows() {
        assert_eq!(escape("<b>&\""), "&lt;b&gt;&amp;&quot;");
    }
}
