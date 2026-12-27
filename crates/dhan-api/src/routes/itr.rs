//! Income tax returns: prepared from the tracker, filled in, checked against the
//! department's figures, generated as the file to import into the Common Offline Utility,
//! and imported once filed.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use axum::extract::{FromRequest, FromRequestParts, Multipart, Request};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use dhan_ports::{ItrReturn, Store, Stored, TrialCopy};
use dhan_services::itr::{Checked, Readiness};
use dhan_services::{ServiceError, ServiceResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::imports::upload;
use super::{Answer, Shared, run};
use crate::ApiError;
use crate::extract::{Body, Ids, Params, py_bool};
use crate::views::when;

/// A return, without what it holds.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ReturnView {
    id: i64,
    member_id: i64,
    fy_label: String,
    ay_label: String,
    /// Above 0: a copy that revises a filed return.
    revision: i64,
    form_type: String,
    /// `draft`, `generated` or `filed`.
    status: String,
    schema_version: Option<String>,
    generated_at: Option<String>,
    created_at: String,
    updated_at: String,
}

impl From<&Stored<ItrReturn>> for ReturnView {
    fn from(r: &Stored<ItrReturn>) -> ReturnView {
        ReturnView {
            id: r.id,
            member_id: r.member_id,
            fy_label: r.fy_label.clone(),
            ay_label: r.ay_label.clone(),
            revision: r.revision,
            form_type: r.form_type.clone(),
            status: r.status.clone(),
            schema_version: r.schema_version.clone(),
            generated_at: r.generated_at.map(when),
            created_at: when(r.created_at),
            updated_at: when(r.updated_at),
        }
    }
}

/// A return's view with more beside it, flattened in.
fn with(r: &Stored<ItrReturn>, more: Value) -> Value {
    let mut v = json!(ReturnView::from(r));
    if let (Value::Object(o), Value::Object(m)) = (&mut v, more) {
        o.extend(m);
    }
    v
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Member {
    /// Returns are per PAN: one member's.
    member_id: i64,
}

#[utoipa::path(get, path = "/api/itr/returns", tag = "itr", params(Member),
    responses((status = 200, description = "`returns`: the member's, each without what it holds")))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(m): Params<Member>,
) -> Answer<Value> {
    let found = run(app.0, move |app| app.itr().list_for_member(m.member_id)).await?;
    let views: Vec<ReturnView> = found.iter().map(ReturnView::from).collect();
    Ok(axum::Json(json!({"returns": views})))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct Prepare {
    member_id: i64,
    /// The financial year, as 2025-26.
    fy: String,
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Whose {
    /// For a filed return sent as a file: the member it belongs to.
    member_id: Option<i64>,
}

#[utoipa::path(post, path = "/api/itr/returns", tag = "itr", params(Whose),
    request_body(content = Prepare, description = "JSON to prepare a new return; or a form with `file`, a filed return's JSON, to import it (`member_id` in the query)"),
    responses((status = 201, description = "The return prepared"), (status = 200, description = "The filed return imported, with `warnings`"),
              (status = 404), (status = 422)))]
pub(crate) async fn create<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    request: Request,
) -> Result<Response, ApiError> {
    let form = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.trim_start()
                .to_ascii_lowercase()
                .starts_with("multipart/form-data")
        });
    if form {
        // The query is read only for a file: JSON ignores it, as Python's route did.
        let (mut parts, body) = request.into_parts();
        let Params(whose) = Params::<Whose>::from_request_parts(&mut parts, &()).await?;
        let member_id = whose
            .member_id
            .ok_or_else(|| ApiError::invalid("query.member_id: Field required"))?;
        let form = Multipart::from_request(Request::from_parts(parts, body), &())
            .await
            .map_err(|_| ApiError::invalid("body.file: Field required"))?;
        let up = upload(form).await?;
        let (record, warnings) = run(app.0, move |app| {
            app.itr().import_filed(member_id, &up.file)
        })
        .await?;
        return Ok(axum::Json(with(&record, json!({"warnings": warnings}))).into_response());
    }
    let Body(p) = Body::<Prepare>::from_request(request, &()).await?;
    let record = run(app.0, move |app| app.itr().prepare(p.member_id, &p.fy)).await?;
    Ok((StatusCode::CREATED, axum::Json(ReturnView::from(&record))).into_response())
}

/// The return, what it holds and its stored draft; with `checks`, also what is missing and
/// the check of its file, which build the draft again. Each part that cannot be made is
/// null, with its reason beside it, so the return can always be shown.
fn detail<S: Store + TrialCopy + 'static>(
    app: &crate::App<S>,
    id: i64,
    checks: bool,
) -> ServiceResult<Value> {
    fn part<T: Serialize>(made: ServiceResult<T>) -> ServiceResult<(Value, Value)> {
        match made {
            Ok(v) => Ok((json!(v), Value::Null)),
            Err(
                ServiceError::Invalid(m) | ServiceError::Unworkable(m) | ServiceError::NotFound(m),
            ) => Ok((Value::Null, json!(m))),
            Err(e) => Err(e),
        }
    }
    let itr = app.itr();
    let record = itr
        .get(id)?
        .ok_or_else(|| ServiceError::NotFound(format!("ITR return {id} not found")))?;
    let (input, input_message) = part(itr.input(id))?;
    let (draft, _) = part(itr.draft(id))?;
    let mut more = json!({
        "input": input,
        "input_message": input_message,
        "draft": draft,
    });
    if checks {
        let (readiness, readiness_message) = part::<Readiness>(itr.readiness(id))?;
        let (validation, validation_message) = part::<Checked>(app.itr_files().check(id))?;
        more["readiness"] = readiness;
        more["readiness_message"] = readiness_message;
        more["validation"] = validation;
        more["validation_message"] = validation_message;
    }
    Ok(with(&record, more))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Checks {
    /// Also what is missing (`readiness`) and the check of its file (`validation`): both
    /// build the draft again, so ask only where they are shown.
    #[serde(default, deserialize_with = "py_bool")]
    checks: bool,
}

#[utoipa::path(get, path = "/api/itr/returns/{return_id}", tag = "itr", params(("return_id" = i64, Path), Checks),
    responses((status = 200, description = "The return with its `input` and stored `draft`; with `checks`, its `readiness` and the `validation` of its file. A part that cannot be made is null with `{part}_message`"),
              (status = 404)))]
pub(crate) async fn get<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(c): Params<Checks>,
) -> Answer<Value> {
    Ok(axum::Json(
        run(app.0, move |app| detail(app, id, c.checks)).await?,
    ))
}

/// How deep an input's JSON may nest: the return's own layout needs a few levels.
const MOST_DEPTH: usize = 8;

fn depth(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        Value::Object(o) => 1 + o.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

#[utoipa::path(put, path = "/api/itr/returns/{return_id}/input", tag = "itr", params(("return_id" = i64, Path)),
    request_body(content = Object, description = "What to change: merged into what the return holds"),
    responses((status = 200, description = "The return, as GET answers it"), (status = 404), (status = 422)))]
pub(crate) async fn input<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Body(patch): Body<serde_json::Map<String, Value>>,
) -> Answer<Value> {
    let patch = Value::Object(patch);
    if depth(&patch) > MOST_DEPTH {
        return Err(ApiError::invalid("body: nested too deep"));
    }
    let page = run(app.0, move |app| {
        app.itr().update_input(id, &patch)?;
        detail(app, id, false)
    })
    .await?;
    Ok(axum::Json(page))
}

/// A paper for the return.
#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Document {
    /// `form16` (a Form 16 PDF), `tax-statement` (Form 26AS, AIS or a challan receipt) or
    /// `prefill` (the department's pre-filled JSON).
    kind: String,
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/documents", tag = "itr",
    params(("return_id" = i64, Path), Document),
    request_body(content_type = "multipart/form-data", description = "`file`"),
    responses((status = 200, description = "`input`: what the return holds now, and `warnings`"), (status = 404), (status = 422)))]
pub(crate) async fn document<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(d): Params<Document>,
    form: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Answer<Value> {
    if !matches!(d.kind.as_str(), "form16" | "tax-statement" | "prefill") {
        return Err(ApiError::invalid(
            "query.kind: form16, tax-statement or prefill",
        ));
    }
    let form = form.map_err(|_| ApiError::invalid("body.file: Field required"))?;
    let up = upload(form).await?;
    let (input, warnings) = run(app.0, move |app| {
        let itr = app.itr();
        match d.kind.as_str() {
            "form16" => itr.attach_form16(id, &up.file),
            "tax-statement" => itr.attach_tax_statement(id, &up.file),
            _ => itr.attach_prefill(id, &up.file),
        }
    })
    .await?;
    Ok(axum::Json(json!({"input": input, "warnings": warnings})))
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/foreign-values", tag = "itr",
    params(("return_id" = i64, Path)),
    responses((status = 200, description = "Schedule FA's peak and closing values filled from share prices and SBI's rates: `input` and `warnings`"),
              (status = 404), (status = 422)))]
pub(crate) async fn foreign_values<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Answer<Value> {
    let (input, notes) = run(app.0, move |app| app.itr().fill_foreign_values(id)).await?;
    Ok(axum::Json(json!({"input": input, "warnings": notes})))
}

/// What to use for a figure that differs from the department's.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct Settle {
    /// `ours`, `theirs` or `typed`.
    #[serde(rename = "use")]
    using: Using,
    /// With `typed`.
    amount: Option<f64>,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Using {
    Ours,
    Theirs,
    Typed,
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/differences/{key}", tag = "itr",
    params(("return_id" = i64, Path), ("key" = String, Path)), request_body = Settle,
    responses((status = 200, description = "The return, as GET answers it; assemble it again"), (status = 404), (status = 422)))]
pub(crate) async fn settle<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((id, key)): Ids<(i64, String)>,
    Body(s): Body<Settle>,
) -> Answer<Value> {
    let using = match s.using {
        Using::Ours => "ours",
        Using::Theirs => "theirs",
        Using::Typed => "typed",
    };
    let page = run(app.0, move |app| {
        app.itr()
            .settle_difference(id, &key, using, s.amount, &s.reason)?;
        detail(app, id, false)
    })
    .await?;
    Ok(axum::Json(page))
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/revise", tag = "itr", params(("return_id" = i64, Path)),
    responses((status = 201, body = ReturnView, description = "A copy of the filed return to correct and file again"),
              (status = 404), (status = 422)))]
pub(crate) async fn revise<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Result<(StatusCode, axum::Json<ReturnView>), ApiError> {
    let copy = run(app.0, move |app| app.itr().revise(id)).await?;
    Ok((StatusCode::CREATED, axum::Json(ReturnView::from(&copy))))
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/assemble", tag = "itr", params(("return_id" = i64, Path)),
    responses((status = 200, description = "The draft: gains, income, tax and schedules, kept on the return"), (status = 404), (status = 422)))]
pub(crate) async fn assemble<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Answer<Value> {
    let draft = run(app.0, move |app| {
        let draft = app.itr().assemble(id)?;
        serde_json::to_value(&draft).map_err(|e| ServiceError::Failed(e.to_string()))
    })
    .await?;
    Ok(axum::Json(draft))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Confirm {
    /// Make the file although figures differ from the department's.
    #[serde(default, deserialize_with = "py_bool")]
    confirm: bool,
}

#[utoipa::path(post, path = "/api/itr/returns/{return_id}/generate", tag = "itr",
    params(("return_id" = i64, Path), Confirm),
    responses((status = 200, body = ReturnView, description = "The file made, checked and kept"), (status = 404),
              (status = 409, description = "Figures differ from the department's"), (status = 422, description = "Not ready, or the file fails its checks")))]
pub(crate) async fn generate<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(c): Params<Confirm>,
) -> Answer<ReturnView> {
    let record = run(app.0, move |app| {
        app.itr_files().generate(id, c.confirm)?;
        app.itr()
            .get(id)?
            .ok_or_else(|| ServiceError::NotFound(format!("ITR return {id} not found")))
    })
    .await?;
    Ok(axum::Json(ReturnView::from(&record)))
}

#[utoipa::path(get, path = "/api/itr/returns/{return_id}/json", tag = "itr", params(("return_id" = i64, Path)),
    responses((status = 200, description = "The generated file, to import into the Common Offline Utility"), (status = 404)))]
pub(crate) async fn file<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Result<Response, ApiError> {
    let (text, ay) = run(app.0, move |app| {
        let document = app.itr_files().output(id)?;
        let ay = app
            .itr()
            .get(id)?
            .map_or_else(String::new, |r| r.ay_label.clone());
        Ok((dhan_pytext::py_json_dumps_indent(&document, 2), ay))
    })
    .await?;
    // The year label is the app's own (`2026-27`), so it can go in the header as it is.
    let name = format!("attachment; filename=\"ITR-{ay}-{id}.json\"");
    let mut response = (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        text,
    )
        .into_response();
    if let Ok(v) = HeaderValue::from_str(&name) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, v);
    }
    response.headers_mut().insert(
        "x-import-with",
        HeaderValue::from_static("Common Offline Utility (offline import; not a portal upload)"),
    );
    Ok(response)
}
