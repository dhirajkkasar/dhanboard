//! The routes under `/api`, by area. Each runs its work off the async threads.

pub(crate) mod assets;
pub(crate) mod events;
pub(crate) mod family;
pub(crate) mod goals;
pub(crate) mod market;
pub(crate) mod members;
pub(crate) mod meta;
pub(crate) mod portfolio;
pub(crate) mod snapshots;
pub(crate) mod tax;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::routing::{get, put};
use dhan_ports::{Store, TrialCopy};
use dhan_services::ServiceResult;
use serde_json::{Value, json};

use crate::error::blocking;
use crate::{ApiError, App};

/// The largest body of a route that takes a few fields: their own limit, below the server's.
const SMALL_BODY: usize = 16 * 1024;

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

/// After a change that worked, tells the screens listening which area changed: the first
/// part of the route (`assets`, `goals`, `family-info` and so on).
async fn changed<S: Store + TrialCopy + 'static>(
    axum::extract::State(app): axum::extract::State<Arc<App<S>>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let writes =
        request.method() != axum::http::Method::GET && request.method() != axum::http::Method::HEAD;
    let area = request
        .uri()
        .path()
        .trim_start_matches('/')
        .trim_start_matches("api/")
        .split('/')
        .next()
        .unwrap_or_default();
    // Fetched corporate actions change the holdings.
    let area = if area == "corp-actions" {
        "assets"
    } else {
        area
    }
    .to_owned();
    let response = next.run(request).await;
    if writes && response.status().is_success() && !area.is_empty() {
        app.changed(&area);
    }
    response
}

pub(crate) fn api<S: Store + TrialCopy + 'static>(app: Arc<App<S>>) -> Router {
    Router::new()
        .route("/meta", get(meta::meta::<S>))
        .route(
            "/members",
            get(members::list::<S>).post(members::create::<S>),
        )
        .route("/assets", axum::routing::post(assets::create::<S>))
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
            axum::routing::post(assets::add_valuation::<S>),
        )
        .route(
            "/assets/{asset_id}/valuations/{valuation_id}",
            axum::routing::delete(assets::delete_valuation::<S>),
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
        .route(
            "/snapshots",
            get(snapshots::list::<S>).post(snapshots::take::<S>),
        )
        .route("/portfolio", get(portfolio::page::<S>))
        .route("/portfolio/targets", put(portfolio::targets::<S>))
        .route("/holdings", get(portfolio::holdings::<S>))
        .route("/assets/{asset_id}/lots", get(portfolio::lots::<S>))
        .route("/prices/refresh", axum::routing::post(market::refresh::<S>))
        .route(
            "/corp-actions/fetch",
            axum::routing::post(market::corp_actions::<S>),
        )
        .route("/events", get(events::events::<S>))
        .route("/tax/{member}/{fy}", get(tax::page::<S>))
        .route(
            "/tax/{member}/{fy}/income",
            put(tax::income::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route(
            "/tax/{member}/{fy}/payments",
            axum::routing::post(tax::add_payment::<S>).layer(DefaultBodyLimit::max(SMALL_BODY)),
        )
        .route(
            "/tax/payments/{payment_id}",
            axum::routing::delete(tax::delete_payment::<S>),
        )
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&app),
            changed::<S>,
        ))
        .with_state(app)
}
