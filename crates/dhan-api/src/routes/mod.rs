//! The routes under `/api`, by area. Each runs its work off the async threads.

pub(crate) mod assets;
pub(crate) mod backup;
pub(crate) mod demo;
pub(crate) mod events;
pub(crate) mod family;
pub(crate) mod goals;
pub(crate) mod imports;
pub(crate) mod inbox;
pub(crate) mod itr;
pub(crate) mod login;
pub(crate) mod market;
pub(crate) mod members;
pub(crate) mod meta;
pub(crate) mod portfolio;
pub(crate) mod setup;
pub(crate) mod snapshots;
pub(crate) mod tax;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use dhan_ports::{Store, TrialCopy};
use dhan_services::ServiceResult;
use serde_json::{Value, json};

use crate::error::blocking;
use crate::{ApiError, App};

/// The largest body of a route that takes a few fields: their own limit, below the server's.
const SMALL_BODY: usize = 16 * 1024;

/// The largest return input sent at once.
const INPUT_BODY: usize = 1 << 20;

/// The app as the routes hold it.
pub(crate) type Shared<S> = axum::extract::State<Arc<App<S>>>;

/// Runs `work` with the app off the async threads.
pub(crate) async fn run<S, T>(
    app: Arc<App<S>>,
    work: impl FnOnce(&App<S>) -> ServiceResult<T> + Send + 'static,
) -> Result<T, ApiError>
where
    S: Store + TrialCopy + 'static,
    T: Send + 'static,
{
    blocking(move || work(&app)).await
}

/// A JSON answer.
pub(crate) type Answer<T> = Result<Json<T>, ApiError>;
/// A JSON answer to something made: 201.
pub(crate) type Made<T> = Result<(StatusCode, Json<T>), ApiError>;
/// Nothing to answer: 204.
pub(crate) type Done = Result<StatusCode, ApiError>;

pub(crate) fn made<T>(value: T) -> (StatusCode, Json<T>) {
    (StatusCode::CREATED, Json(value))
}

/// Whether the server answers.
#[utoipa::path(get, path = "/health", responses((status = 200, description = "The server answers")))]
pub(crate) async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

/// The areas a write changes: the first part of its route (`assets`, `goals`,
/// `family-info` and so on), with the holdings for writes that change them; none for the
/// POSTs that only read.
fn areas(path: &str, query: &str) -> Vec<&'static str> {
    let path = path.trim_start_matches('/').trim_start_matches("api/");
    let first = path.split('/').next().unwrap_or_default();
    let read_only = path == "imports/preview"
        || path == "imports/files"
        || path == "inbox/test"
        || (path == "inbox/check"
            && query
                .split('&')
                .any(|p| matches!(p, "dry_run=true" | "dry_run=1")));
    if read_only {
        return Vec::new();
    }
    match first {
        // Fetched corporate actions change the holdings.
        "corp-actions" => vec!["assets"],
        // Saving or undoing an import, or a mailed file saved, changes the holdings too.
        "imports" => vec!["imports", "assets"],
        "inbox" => vec!["inbox", "assets"],
        // A generated or filed return keeps the year's losses for the tax page.
        "itr" => vec!["itr", "tax"],
        "" => Vec::new(),
        _ => AREAS.iter().copied().filter(|a| *a == first).collect(),
    }
}

/// Every area a route can change.
const AREAS: [&str; 12] = [
    "members",
    "assets",
    "goals",
    "family-info",
    "snapshots",
    "portfolio",
    "prices",
    "tax",
    "imports",
    "inbox",
    "itr",
    "setup",
];

/// After a change that worked, tells the screens listening which areas changed.
async fn changed<S: Store + TrialCopy + 'static>(
    axum::extract::State(app): axum::extract::State<Arc<App<S>>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let writes =
        request.method() != axum::http::Method::GET && request.method() != axum::http::Method::HEAD;
    let areas = areas(
        request.uri().path(),
        request.uri().query().unwrap_or_default(),
    );
    let response = next.run(request).await;
    if writes && response.status().is_success() {
        for area in areas {
            app.changed(area);
        }
    }
    response
}

/// The app's records: members, holdings, goals, family information, snapshots.
fn records<S: Store + TrialCopy + 'static>() -> Router<Arc<App<S>>> {
    Router::new()
        .route("/meta", get(meta::meta::<S>))
        .route(
            "/backup",
            get(backup::status::<S>).post(backup::back_up::<S>),
        )
        .route(
            "/start-at-login",
            get(login::status::<S>)
                .put(login::change::<S>)
                .layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route("/backup/place", put(backup::choose::<S>))
        .route("/backup/sign-in", post(backup::sign_in::<S>))
        .route(
            "/members",
            get(members::list::<S>).post(members::create::<S>),
        )
        .route("/assets", get(assets::list::<S>).post(assets::create::<S>))
        .route(
            "/assets/{asset_id}",
            get(assets::get::<S>)
                .put(assets::update::<S>)
                .delete(assets::close::<S>),
        )
        .route(
            "/assets/{asset_id}/transactions",
            get(assets::txns::<S>).post(assets::add_txn::<S>),
        )
        .route(
            "/assets/{asset_id}/transactions/{txn_id}",
            put(assets::change_txn::<S>).delete(assets::delete_txn::<S>),
        )
        .route(
            "/assets/{asset_id}/valuations",
            post(assets::add_valuation::<S>),
        )
        .route(
            "/assets/{asset_id}/valuations/{valuation_id}",
            delete(assets::delete_valuation::<S>),
        )
        .route("/goals", get(goals::list::<S>).post(goals::create::<S>))
        .route("/goals/allocations", put(goals::share_out::<S>))
        .route(
            "/goals/{goal_id}",
            get(goals::get::<S>)
                .put(goals::update::<S>)
                .delete(goals::delete::<S>),
        )
        .route(
            "/family-info",
            get(family::list::<S>).post(family::create::<S>),
        )
        .route(
            "/family-info/{card_id}",
            put(family::update::<S>).delete(family::delete::<S>),
        )
        .route("/loans", get(family::loans::<S>))
        .route(
            "/snapshots",
            get(snapshots::list::<S>).post(snapshots::take::<S>),
        )
}

/// What the holdings are worth and earn, prices, and live updates.
fn portfolio<S: Store + TrialCopy + 'static>() -> Router<Arc<App<S>>> {
    Router::new()
        .route("/portfolio", get(portfolio::page::<S>))
        .route("/portfolio/targets", put(portfolio::targets::<S>))
        .route("/holdings", get(portfolio::holdings::<S>))
        .route("/benchmark", get(portfolio::benchmark::<S>))
        .route("/retirement", get(portfolio::retirement::<S>))
        .route("/assets/{asset_id}/lots", get(portfolio::lots::<S>))
        .route("/prices/refresh", post(market::refresh::<S>))
        .route("/corp-actions/fetch", post(market::corp_actions::<S>))
        .route("/events", get(events::events::<S>))
}

/// Tax, imports and the statements mailbox.
fn tax_and_imports<S: Store + TrialCopy + 'static>() -> Router<Arc<App<S>>> {
    Router::new()
        .route("/tax/{member}/{fy}", get(tax::page::<S>))
        .route(
            "/tax/{member}/{fy}/income",
            put(tax::income::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route(
            "/tax/{member}/{fy}/payments",
            post(tax::add_payment::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route(
            "/tax/payments/{payment_id}",
            delete(tax::delete_payment::<S>),
        )
        .route(
            "/imports/preview",
            post(imports::preview::<S>).layer(DefaultBodyLimit::max(imports::MOST_FORM)),
        )
        .route(
            "/imports/files",
            post(imports::preview_file::<S>).layer(DefaultBodyLimit::max(imports::MOST_FORM)),
        )
        .route("/imports/{preview_id}/commit", post(imports::commit::<S>))
        .route(
            "/setup",
            get(setup::page::<S>)
                .put(setup::change::<S>)
                .layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route("/imports/batches", get(imports::batches::<S>))
        .route("/imports/batches/{batch_id}/undo", post(imports::undo::<S>))
        .route("/inbox", get(inbox::page::<S>))
        .route(
            "/inbox/settings",
            put(inbox::settings::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route("/inbox/test", post(inbox::test::<S>))
        .route("/inbox/check", post(inbox::check::<S>))
        .route("/inbox/summary-email", get(inbox::summary_email::<S>))
        .route(
            "/inbox/files/{file_id}",
            post(inbox::file::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route(
            "/inbox/missing/later",
            post(inbox::later::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
}

/// Income tax returns.
fn itr<S: Store + TrialCopy + 'static>() -> Router<Arc<App<S>>> {
    let form = || DefaultBodyLimit::max(imports::MOST_FORM);
    Router::new()
        .route(
            "/itr/returns",
            get(itr::list::<S>).post(itr::create::<S>).layer(form()),
        )
        .route("/itr/returns/{return_id}", get(itr::get::<S>))
        .route(
            "/itr/returns/{return_id}/input",
            put(itr::input::<S>).layer(DefaultBodyLimit::max(INPUT_BODY)),
        )
        .route(
            "/itr/returns/{return_id}/documents",
            post(itr::document::<S>).layer(form()),
        )
        .route(
            "/itr/returns/{return_id}/foreign-values",
            post(itr::foreign_values::<S>),
        )
        .route(
            "/itr/returns/{return_id}/differences/{key}",
            post(itr::settle::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route("/itr/returns/{return_id}/revise", post(itr::revise::<S>))
        .route(
            "/itr/returns/{return_id}/assemble",
            post(itr::assemble::<S>),
        )
        .route(
            "/itr/returns/{return_id}/generate",
            post(itr::generate::<S>),
        )
        .route("/itr/returns/{return_id}/json", get(itr::file::<S>))
}

pub(crate) fn api<S: Store + TrialCopy + 'static>(app: Arc<App<S>>) -> Router {
    Router::new()
        .merge(records::<S>())
        .merge(portfolio::<S>())
        .merge(tax_and_imports::<S>())
        .merge(itr::<S>())
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&app),
            changed::<S>,
        ))
        .with_state(app)
}

#[cfg(test)]
mod tests {
    use super::areas;

    const NONE: [&str; 0] = [];

    #[test]
    fn each_write_names_what_it_changes() {
        assert_eq!(areas("/api/goals/3", ""), ["goals"]);
        assert_eq!(areas("/api/corp-actions/fetch", ""), ["assets"]);
        assert_eq!(
            areas("/api/imports/abc/commit", "accept_risks=true"),
            ["imports", "assets"]
        );
        assert_eq!(areas("/api/imports/preview", "source=ppf"), NONE);
        assert_eq!(areas("/api/imports/files", "member_id=1"), NONE);
        assert_eq!(areas("/api/inbox/check", "dry_run=true"), NONE);
        assert_eq!(areas("/api/inbox/check", ""), ["inbox", "assets"]);
        assert_eq!(areas("/api/inbox/test", ""), NONE);
        assert_eq!(areas("/api/whatever", ""), NONE);
    }
}
