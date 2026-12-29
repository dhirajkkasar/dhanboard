//! Family information: cards of accounts, policies and documents, and the holdings no card
//! mentions yet.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_ports::{FamilyCategory, Store, TrialCopy};
use dhan_services::ServiceError;
use dhan_services::records::{self, CardChange, CardInput, CardView, Patch};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Done, Made, Shared, made, run};
use crate::extract::{Body, Ids, Params, member_ids};
use crate::views::shown;

fn view(c: &CardView) -> Value {
    shown(c, c.created_at)
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Filter {
    #[param(value_type = Option<String>)]
    category: Option<FamilyCategory>,
    /// Comma-separated member IDs.
    member_ids: Option<String>,
}

/// The cards, and the holdings no card of their member mentions.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct FamilyInfo {
    #[schema(value_type = Vec<Object>)]
    cards: Vec<Value>,
    #[schema(value_type = Vec<Object>)]
    gaps: Vec<Value>,
}

#[utoipa::path(get, path = "/api/family-info", tag = "records", params(Filter),
    responses((status = 200, body = FamilyInfo)))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(f): Params<Filter>,
) -> Answer<FamilyInfo> {
    let members = member_ids(f.member_ids.as_deref())?;
    let (cards, gaps) = run(app.0, move |app| {
        app.store.read(|r| {
            let cards = records::cards(r, f.category, members.as_deref())?;
            let mut gaps = records::missing(r)?;
            if let Some(ids) = &members {
                gaps.retain(|g| g.member_id.is_some_and(|m| ids.contains(&m)));
            }
            Ok((cards, gaps))
        })
    })
    .await?;
    Ok(axum::Json(FamilyInfo {
        cards: cards.iter().map(view).collect(),
        gaps: gaps
            .iter()
            .map(|g| {
                serde_json::json!({
                    "member_id": g.member_id, "category": g.category, "holding": g.holding,
                })
            })
            .collect(),
    }))
}

#[derive(Deserialize, ToSchema)]
pub(crate) struct CardBody {
    #[schema(value_type = String)]
    category: FamilyCategory,
    label: String,
    /// None: shared by the household.
    member_id: Option<i64>,
    #[schema(value_type = Option<Object>)]
    fields: Option<Map<String, Value>>,
    notes: Option<String>,
}

impl std::fmt::Debug for CardBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // What a card says can hold account and policy numbers.
        f.debug_struct("CardBody").finish_non_exhaustive()
    }
}

#[utoipa::path(post, path = "/api/family-info", tag = "records", request_body = CardBody,
    responses((status = 201, description = "The card made"), (status = 404), (status = 422)))]
pub(crate) async fn create<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(b): Body<CardBody>,
) -> Made<Value> {
    let input = CardInput {
        category: b.category,
        label: b.label,
        member_id: b.member_id,
        fields: b.fields,
        notes: b.notes,
    };
    let card = run(app.0, move |app| {
        app.store.write(|r| records::create_card(r, &input))
    })
    .await?;
    Ok(made(view(&card)))
}

/// A field of a change: left out keeps it, null empties it.
fn patch<T>(
    body: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<Patch<T>, ServiceError> {
    match body.get(key) {
        None => Ok(Patch::Keep),
        Some(Value::Null) => Ok(Patch::Clear),
        Some(v) => read(v).map(Patch::Set).ok_or_else(|| {
            ServiceError::Invalid(format!("body.{key}: missing or of the wrong type"))
        }),
    }
}

/// Only what is sent changes: null empties the notes and fields, and makes the card shared.
fn change(body: &Map<String, Value>) -> Result<CardChange, ServiceError> {
    let category = match patch(body, "category", |v| {
        serde_json::from_value::<FamilyCategory>(v.clone()).ok()
    })? {
        Patch::Keep => None,
        Patch::Clear => {
            return Err(ServiceError::Invalid(
                "body.category: a card needs a category".into(),
            ));
        }
        Patch::Set(c) => Some(c),
    };
    let label = match patch(body, "label", |v| v.as_str().map(str::to_owned))? {
        Patch::Keep => None,
        Patch::Clear => {
            return Err(ServiceError::Invalid(
                "body.label: a card needs a name".into(),
            ));
        }
        Patch::Set(l) => Some(l),
    };
    Ok(CardChange {
        category,
        label,
        member_id: patch(body, "member_id", Value::as_i64)?,
        fields: patch(body, "fields", |v| v.as_object().cloned())?,
        notes: patch(body, "notes", |v| v.as_str().map(str::to_owned))?,
    })
}

#[utoipa::path(put, path = "/api/family-info/{card_id}", tag = "records",
    request_body(content = Object, description = "Only what is sent changes: null empties the notes and fields, and makes the card shared"),
    params(("card_id" = i64, Path)), responses((status = 200), (status = 404), (status = 422)))]
pub(crate) async fn update<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Body(body): Body<Map<String, Value>>,
) -> Answer<Value> {
    let card = run(app.0, move |app| {
        let c = change(&body)?;
        app.store.write(|r| records::update_card(r, id, &c))
    })
    .await?;
    Ok(axum::Json(view(&card)))
}

#[utoipa::path(delete, path = "/api/family-info/{card_id}", tag = "records",
    params(("card_id" = i64, Path)), responses((status = 204), (status = 404)))]
pub(crate) async fn delete<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Done {
    run(app.0, move |app| {
        app.store.write(|r| records::delete_card(r, id))
    })
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// An open loan on the Family page, today.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct LoanView {
    /// The card it comes from.
    card_id: i64,
    member_id: Option<i64>,
    label: String,
    /// About what is owed today, in rupees: the card's balance brought to this month at its
    /// interest rate and EMI.
    owed: Option<f64>,
    /// The first day of the month its last EMI would be paid in, `YYYY-MM-DD`.
    #[schema(value_type = Option<String>)]
    paid_off: Option<jiff::civil::Date>,
    /// What the card lacks, or why there is no end.
    note: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct Loans {
    loans: Vec<LoanView>,
}

#[utoipa::path(get, path = "/api/loans", tag = "records",
    responses((status = 200, body = Loans, description = "The open loans on the Family page, in the order of their cards; closed, paid and repaid ones are left out")))]
pub(crate) async fn loans<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<Loans> {
    let rows = run(app.0, move |app| {
        let today = app.clock().today();
        app.store.read(|r| records::loans(r, today))
    })
    .await?;
    Ok(axum::Json(Loans {
        loans: rows
            .into_iter()
            .map(|l| LoanView {
                card_id: l.card_id,
                member_id: l.member_id,
                label: l.label,
                owed: l.owed,
                paid_off: l.paid_off,
                note: l.note,
            })
            .collect(),
    }))
}
