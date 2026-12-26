//! `GET /api/meta`: what the screens need to know about the app itself.

use axum::Json;
use dhan_services::itr::available_fys;
use serde::Serialize;
use utoipa::ToSchema;

/// The app's version and the financial years it has tax rules for.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct Meta {
    pub version: &'static str,
    pub fiscal_years: Vec<String>,
}

#[utoipa::path(get, path = "/api/meta", responses((status = 200, body = Meta)))]
pub(crate) async fn meta() -> Json<Meta> {
    Json(Meta {
        version: env!("CARGO_PKG_VERSION"),
        fiscal_years: available_fys(),
    })
}
