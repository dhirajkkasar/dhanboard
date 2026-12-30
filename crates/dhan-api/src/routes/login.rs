//! Whether the server starts at each login, and the switch for it.

use axum::http::{Extensions, StatusCode};
use dhan_ports::{LoginStatus, StartAtLogin, Store, TrialCopy};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::backup::from_this_computer;
use super::{Answer, Shared, run};
use crate::extract::Body;
use crate::{ApiError, App};

const NOT_HERE: &str = "Only Dhanboard started from a download can be set to start at login here.";

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AtLogin {
    /// It can be turned on and off here.
    available: bool,
    on: bool,
    /// Why not, or what to know.
    note: Option<String>,
}

/// On or off, from the next login.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Switch {
    on: bool,
}

fn status_of<S: Store + TrialCopy + 'static>(app: &App<S>) -> AtLogin {
    let s = app.start_at_login().map_or_else(
        || LoginStatus {
            note: Some(NOT_HERE.into()),
            ..LoginStatus::default()
        },
        StartAtLogin::status,
    );
    AtLogin {
        available: s.available,
        on: s.on,
        note: s.note,
    }
}

#[utoipa::path(get, path = "/api/start-at-login", tag = "app",
    responses((status = 200, body = AtLogin)))]
pub(crate) async fn status<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<AtLogin> {
    Ok(axum::Json(run(app.0, |app| Ok(status_of(app))).await?))
}

#[utoipa::path(put, path = "/api/start-at-login", tag = "app", request_body = Switch,
    responses((status = 200, body = AtLogin),
              (status = 409, description = "NOT_AVAILABLE, NOT_ON_THIS_COMPUTER, or NOT_CHANGED with why"), (status = 422)))]
pub(crate) async fn change<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    extensions: Extensions,
    Body(wanted): Body<Switch>,
) -> Answer<AtLogin> {
    let no = |code: &'static str, why: String| ApiError::new(StatusCode::CONFLICT, code, why);
    // It changes what this computer starts, so nobody on another one may.
    if !from_this_computer(&extensions) {
        let why = "Change this on the computer Dhanboard runs on.";
        return Err(no("NOT_ON_THIS_COMPUTER", why.into()));
    }
    let done = run(app.0, move |app| {
        let Some(login) = app.start_at_login() else {
            return Ok(Err(no("NOT_AVAILABLE", NOT_HERE.into())));
        };
        Ok(login
            .set(wanted.on)
            .map(|()| status_of(app))
            .map_err(|why| no("NOT_CHANGED", why)))
    })
    .await??;
    Ok(axum::Json(done))
}
