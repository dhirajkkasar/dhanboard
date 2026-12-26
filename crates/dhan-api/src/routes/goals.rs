//! Goals, with their progress and projection, and how the holdings are shared among them.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use std::collections::BTreeMap;

use dhan_ports::{Store, TrialCopy};
use dhan_services::records::{self, GoalInput, GoalView, HoldingShares};
use dhan_services::{ServiceError, ServiceResult};
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Done, Made, Shared, made, run};
use crate::App;
use crate::extract::{Body, Ids, Params};
use crate::views::shown;

fn view(g: &GoalView) -> Value {
    shown(g, g.created_at)
}

#[utoipa::path(get, path = "/api/goals", tag = "records",
    responses((status = 200, description = "Every goal with its progress, projection and shares")))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<Vec<Value>> {
    let goals = run(app.0, |app| app.records().goals()).await?;
    Ok(axum::Json(goals.iter().map(view).collect()))
}

/// The goal's projection with other numbers, saving nothing.
#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct WhatIf {
    /// Monthly amount, rupees.
    monthly: Option<f64>,
    /// Assumed yearly return, 0 to 30%.
    return_pct: Option<f64>,
}

#[utoipa::path(get, path = "/api/goals/{goal_id}", tag = "records",
    params(("goal_id" = i64, Path), WhatIf),
    responses((status = 200, description = "The goal; with both what-if numbers, `what_if` holds its projection with them"), (status = 404)))]
pub(crate) async fn get<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(w): Params<WhatIf>,
) -> Answer<Value> {
    let found = run(app.0, move |app| {
        let records = app.records();
        // The numbers are checked before the goal is looked up, as Python's query did.
        let what_if = match (w.monthly, w.return_pct) {
            (Some(monthly), Some(pct)) => Some(records.try_projection(id, monthly, pct)?),
            (None, None) => None,
            _ => {
                return Err(ServiceError::Invalid(
                    "query: give both monthly and return_pct for a what-if".into(),
                ));
            }
        };
        let mut out = view(&records.goal(id)?);
        if let (Some(p), Some(o)) = (what_if, out.as_object_mut()) {
            o.insert(
                "what_if".into(),
                serde_json::to_value(p).unwrap_or(Value::Null),
            );
        }
        Ok(out)
    })
    .await?;
    Ok(axum::Json(found))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub(crate) struct GoalBody {
    name: Option<String>,
    target_amount_inr: Option<f64>,
    #[schema(value_type = Option<String>, format = Date)]
    target_date: Option<Date>,
    monthly_contribution_inr: Option<f64>,
    assumed_return_pct: Option<f64>,
    notes: Option<String>,
}

impl From<GoalBody> for GoalInput {
    fn from(b: GoalBody) -> GoalInput {
        GoalInput {
            name: b.name,
            target_amount_inr: b.target_amount_inr,
            target_date: b.target_date,
            monthly_contribution_inr: b.monthly_contribution_inr,
            assumed_return_pct: b.assumed_return_pct,
            notes: b.notes,
        }
    }
}

fn shown_goal<S: Store + TrialCopy + 'static>(app: &App<S>, id: i64) -> ServiceResult<Value> {
    Ok(view(&app.records().goal(id)?))
}

#[utoipa::path(post, path = "/api/goals", tag = "records", request_body = GoalBody,
    responses((status = 201, description = "The goal made, with its progress"), (status = 422)))]
pub(crate) async fn create<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(b): Body<GoalBody>,
) -> Made<Value> {
    let input = GoalInput::from(b);
    let done = run(app.0, move |app| {
        let goal = app.store.write(|r| records::create_goal(r, &input))?;
        shown_goal(app, goal.id)
    })
    .await?;
    Ok(made(done))
}

#[utoipa::path(put, path = "/api/goals/{goal_id}", tag = "records", request_body = GoalBody,
    params(("goal_id" = i64, Path)), responses((status = 200), (status = 404), (status = 422)))]
pub(crate) async fn update<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Body(b): Body<GoalBody>,
) -> Answer<Value> {
    let input = GoalInput::from(b);
    let done = run(app.0, move |app| {
        app.store.write(|r| records::update_goal(r, id, &input))?;
        shown_goal(app, id)
    })
    .await?;
    Ok(axum::Json(done))
}

#[utoipa::path(delete, path = "/api/goals/{goal_id}", tag = "records",
    params(("goal_id" = i64, Path)), responses((status = 204), (status = 404)))]
pub(crate) async fn delete<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Done {
    run(app.0, move |app| {
        app.store.write(|r| records::delete_goal(r, id))
    })
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct HoldingSharesBody {
    asset_id: i64,
    /// Goal ID to percent: together 100, or none at all.
    shares: BTreeMap<i64, i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct ShareOut {
    /// A holding left out keeps its shares.
    holdings: Vec<HoldingSharesBody>,
}

#[utoipa::path(put, path = "/api/goals/allocations", tag = "records", request_body = ShareOut,
    responses((status = 200, description = "Every goal, after the change"), (status = 404), (status = 422)))]
pub(crate) async fn share_out<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(b): Body<ShareOut>,
) -> Answer<Vec<Value>> {
    let holdings: Vec<HoldingShares> = b
        .holdings
        .into_iter()
        .map(|h| HoldingShares {
            asset_id: h.asset_id,
            shares: h.shares,
        })
        .collect();
    let goals = run(app.0, move |app| {
        app.store.write(|r| records::share_out(r, &holdings))?;
        app.records().goals()
    })
    .await?;
    Ok(axum::Json(goals.iter().map(view).collect()))
}
