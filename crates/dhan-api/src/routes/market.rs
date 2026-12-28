//! Prices and corporate actions, fetched from the sites the app knows.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_ports::{Store, TrialCopy};
use dhan_services::ServiceError;
use serde::Deserialize;
use serde_json::Value;
use utoipa::IntoParams;

use super::{Answer, Shared, run};
use crate::views::{price_json, shown_as_json as shown};

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Which {
    /// One holding; left out, every one.
    asset_id: Option<i64>,
}

#[utoipa::path(post, path = "/api/prices/refresh", tag = "portfolio", params(Which),
    responses((status = 200, description = "One holding's new price, or how many were looked up and today's snapshot taken"), (status = 404)))]
pub(crate) async fn refresh<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    crate::extract::Params(w): crate::extract::Params<Which>,
) -> Answer<Value> {
    let app = app.0;
    let answer = crate::error::blocking(move || match w.asset_id {
        Some(id) => {
            let price = app.refresh_price(id)?.ok_or_else(|| {
                ServiceError::NotFound(format!("No price feed available for asset {id}"))
            })?;
            Ok(price_json(id, &price))
        }
        None => shown(&app.refresh_prices_now()?),
    })
    .await?;
    Ok(axum::Json(answer))
}

#[utoipa::path(post, path = "/api/corp-actions/fetch", tag = "portfolio", params(Which),
    responses((status = 200, description = "What was found and applied: splits, bonuses, dividends"), (status = 404), (status = 422)))]
pub(crate) async fn corp_actions<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    crate::extract::Params(w): crate::extract::Params<Which>,
) -> Answer<Value> {
    let answer = run(app.0, move |app| {
        shown(&app.fetch_corp_actions(w.asset_id)?)
    })
    .await?;
    Ok(axum::Json(answer))
}
