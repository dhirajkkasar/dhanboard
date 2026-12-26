//! The routes under `/api`, by area. Each runs its work off the async threads.

pub(crate) mod assets;
pub(crate) mod family;
pub(crate) mod goals;
pub(crate) mod members;
pub(crate) mod meta;
pub(crate) mod snapshots;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, put};
use dhan_ports::{Store, TrialCopy};
use dhan_services::ServiceResult;
use serde_json::{Value, json};

use crate::error::blocking;
use crate::{ApiError, App};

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
        .with_state(app)
}
