//! A member's tax for a year: the year's page (income, gains, interest, the estimate, losses
//! set off and carried), and, for the year under way, unrealised gains and what could still be
//! sold to save tax; and what is typed for the year: other income and tax payments.

use dhan_domain::Fy;
use dhan_ports::{Store, TrialCopy};
use dhan_services::ServiceError;
use dhan_services::tax::summary::{PaymentRow, TaxSummary, Unrealised};
use dhan_services::tax::{IncomeUpdate, NewPayment};
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::{Answer, Done, Made, Shared, made, run};
use crate::ApiError;
use crate::extract::{Body, Ids};

/// `all` (the household together) or a member's ID.
fn member(text: &str) -> Result<Option<i64>, ApiError> {
    if text == "all" {
        return Ok(None);
    }
    text.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .map(Some)
        .ok_or_else(|| {
            ApiError::from(ServiceError::Invalid(
                "path: give a member's ID or all".into(),
            ))
        })
}

/// A member's ID, for what is typed for one member.
fn one_member(text: &str) -> Result<i64, ApiError> {
    member(text)?.ok_or_else(|| {
        ApiError::from(ServiceError::Invalid(
            "path: income and payments are a member's".into(),
        ))
    })
}

/// The tax page of a year.
#[derive(Debug, Serialize)]
pub(crate) struct TaxPage {
    summary: TaxSummary,
    /// The open lots today and their gains; only for the year under way.
    unrealised: Option<Unrealised>,
    /// What could be sold before the year ends to save tax; only for the year under way.
    harvest: Option<Value>,
    /// Why `harvest` is missing in the year under way.
    harvest_message: Option<String>,
}

#[utoipa::path(get, path = "/api/tax/{member}/{fy}", tag = "tax",
    params(("member" = String, Path, description = "A member's ID, or `all`"),
           ("fy" = String, Path, description = "The year, as 2025-26")),
    responses((status = 200, description = "`summary` (the year's page); for the year under way, `unrealised` and `harvest` too"),
              (status = 422, description = "Not a year, or a year without tax rules")))]
pub(crate) async fn page<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((who, fy)): Ids<(String, String)>,
) -> Answer<TaxPage> {
    let who = member(&who)?;
    let page = run(app.0, move |app| {
        let tax = app.tax();
        let summary = tax.summary(&fy, who)?;
        let now = Fy::containing(app.clock().today()).map(Fy::label).ok();
        if now.as_deref() != Some(summary.fy.as_str()) {
            return Ok(TaxPage {
                summary,
                unrealised: None,
                harvest: None,
                harvest_message: None,
            });
        }
        let unrealised = tax.unrealised(who)?;
        let (harvest, harvest_message) = match tax.harvest(who) {
            // The year may have ended while the page was made: then nothing to sell for it.
            Ok(h) if h.fy != summary.fy => (None, None),
            Ok(h) => (Some(h.to_json()), None),
            Err(ServiceError::Unworkable(message)) => (None, Some(message)),
            Err(e) => return Err(e),
        };
        Ok(TaxPage {
            summary,
            unrealised: Some(unrealised),
            harvest,
            harvest_message,
        })
    })
    .await?;
    Ok(axum::Json(page))
}

/// The year's income from outside the tracker: by kind (an empty set clears it), or one
/// total that includes everything.
#[derive(Deserialize, ToSchema)]
pub(crate) struct Income {
    /// Rupees by kind: `SALARY`, `RENT`, `OTHER`.
    #[schema(value_type = Option<std::collections::BTreeMap<String, f64>>)]
    other_income: Option<IndexMap<String, f64>>,
    total_income_inr: Option<f64>,
}

#[utoipa::path(put, path = "/api/tax/{member}/{fy}/income", tag = "tax", request_body = Income,
    params(("member" = String, Path, description = "A member's ID"), ("fy" = String, Path)),
    responses((status = 200, description = "What was saved, the year as the app writes it"), (status = 404), (status = 422)))]
pub(crate) async fn income<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((who, fy)): Ids<(String, String)>,
    Body(body): Body<Income>,
) -> Answer<Value> {
    let member_id = one_member(&who)?;
    let update = IncomeUpdate {
        member_id,
        fy,
        other_income: body.other_income,
        total_income_inr: body.total_income_inr,
    };
    let saved = run(app.0, move |app| {
        let fy = app.tax().set_income(&update)?;
        let mut answer = json!({"member_id": member_id, "fy": fy});
        if let Some(amounts) = update.other_income {
            answer["other_income"] = json!(amounts);
        }
        if let Some(total) = update.total_income_inr {
            answer["total_income_inr"] = json!(total);
        }
        Ok(answer)
    })
    .await?;
    Ok(axum::Json(saved))
}

impl std::fmt::Debug for Income {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the amounts, should a body ever be logged.
        f.debug_struct("Income").finish_non_exhaustive()
    }
}

/// Tax deducted by others or paid by the member.
#[derive(Deserialize, ToSchema)]
pub(crate) struct Payment {
    /// `TDS`, `TCS`, `ADVANCE` or `SELF_ASSESSMENT`.
    kind: String,
    description: Option<String>,
    #[schema(value_type = Option<String>, format = Date)]
    paid_on: Option<Date>,
    /// The challan number.
    reference: Option<String>,
    amount_inr: f64,
}

impl std::fmt::Debug for Payment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Payment")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[utoipa::path(post, path = "/api/tax/{member}/{fy}/payments", tag = "tax", request_body = Payment,
    params(("member" = String, Path, description = "A member's ID"), ("fy" = String, Path)),
    responses((status = 201, description = "The payment"), (status = 404), (status = 422)))]
pub(crate) async fn add_payment<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((who, fy)): Ids<(String, String)>,
    Body(body): Body<Payment>,
) -> Made<PaymentRow> {
    let payment = NewPayment {
        member_id: one_member(&who)?,
        fy,
        kind: body.kind,
        description: body.description,
        paid_on: body.paid_on,
        reference: body.reference,
        amount_inr: body.amount_inr,
    };
    let row = run(app.0, move |app| app.tax().add_payment(&payment)).await?;
    Ok(made(row))
}

#[utoipa::path(delete, path = "/api/tax/payments/{payment_id}", tag = "tax",
    params(("payment_id" = i64, Path)), responses((status = 204), (status = 404)))]
pub(crate) async fn delete_payment<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Done {
    run(app.0, move |app| app.tax().delete_payment(id)).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
