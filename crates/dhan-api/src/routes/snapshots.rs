//! Net worth by day: the snapshot kept each day, with the money put in by then.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_ports::{Store, TrialCopy};
use dhan_services::records::NetWorthDay;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Shared, run};
use crate::extract::{Params, member_ids};
use crate::views::rupees;

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Range {
    #[param(value_type = Option<String>, format = Date)]
    from: Option<Date>,
    #[param(value_type = Option<String>, format = Date)]
    to: Option<Date>,
    /// Comma-separated member IDs.
    member_ids: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct Day {
    #[schema(value_type = String, format = Date)]
    date: Date,
    total_value_inr: f64,
    /// None while older holdings were still being entered.
    net_put_in_inr: Option<f64>,
}

impl From<&NetWorthDay> for Day {
    fn from(d: &NetWorthDay) -> Day {
        Day {
            date: d.date,
            total_value_inr: d.total_value_inr,
            net_put_in_inr: d.net_put_in_inr,
        }
    }
}

#[utoipa::path(get, path = "/api/snapshots", tag = "records", params(Range),
    responses((status = 200, body = Vec<Day>)))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<Range>,
) -> Answer<Vec<Day>> {
    let members = member_ids(q.member_ids.as_deref())?;
    let days = run(app.0, move |app| {
        app.records().net_worth(q.from, q.to, members.as_deref())
    })
    .await?;
    Ok(axum::Json(days.iter().map(Day::from).collect()))
}

#[utoipa::path(post, path = "/api/snapshots", tag = "records",
    responses((status = 200, description = "Today's totals, of each member, saved over any taken earlier today")))]
pub(crate) async fn take<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<Value> {
    let (rows, members) = run(app.0, |app| {
        let rows = app.records().take_snapshot()?;
        let members = app.store.read(|r| r.members())?;
        Ok((rows, members))
    })
    .await?;
    // With no members, the household's one total, as Python answered it.
    if let [s] = rows.as_slice()
        && s.member_id.is_none()
    {
        return Ok(axum::Json(json!({
            "date": s.date.to_string(),
            "total_value_inr": rupees(s.total_value),
        })));
    }
    let snapshots: Vec<Value> = rows
        .iter()
        .map(|s| {
            let name = members
                .iter()
                .find(|m| Some(m.id) == s.member_id)
                .map(|m| m.name.clone());
            json!({
                "member_id": s.member_id,
                "member_name": name,
                "date": s.date.to_string(),
                "total_value_inr": rupees(s.total_value),
            })
        })
        .collect();
    Ok(axum::Json(json!({ "snapshots": snapshots })))
}
