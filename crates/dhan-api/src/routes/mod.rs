//! The routes under `/api`, by area.

pub(crate) mod meta;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use dhan_ports::{Store, TrialCopy};
use serde_json::{Value, json};

use crate::App;

/// Whether the server answers.
#[utoipa::path(get, path = "/health", responses((status = 200, description = "The server answers")))]
pub(crate) async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

pub(crate) fn api<S: Store + TrialCopy + 'static>(app: Arc<App<S>>) -> Router {
    Router::new()
        .route("/meta", axum::routing::get(meta::meta))
        .with_state(app)
}
