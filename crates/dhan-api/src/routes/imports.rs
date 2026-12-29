//! Statements read from a file: previewed (tried on a copy), saved, listed and undone.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use axum::extract::Multipart;
use axum::extract::multipart::MultipartRejection;
use dhan_ports::{ImportBatch, Store, Stored, TrialCopy};
use dhan_services::ServiceError;
use dhan_services::imports::{
    ChosenFile, ChosenPreview, Committed, FileToRead, ImportOptions, MAX_FILE_BYTES,
    MAX_USER_INPUTS, Preview,
};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Shared, run};
use crate::ApiError;
use crate::extract::{Ids, Params, member_ids, py_bool};
use crate::views::when;

/// The file's kind.
#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct FileKind {
    /// `zerodha`, `cas`, `nps`, `ppf`, `epf`, `fidelity_open`, `fidelity_closed`, `ibkr` and
    /// the others the app reads.
    source: String,
    /// `csv` or `pdf`.
    format: String,
    /// Whose holdings it adds to.
    member_id: Option<i64>,
}

/// The parts of the form: `file`, and `user_inputs` (JSON) where the source asks for it.
pub(crate) struct Upload {
    pub file: Vec<u8>,
    pub filename: String,
    pub user_inputs: Option<String>,
    /// Opens this file only; it is not kept.
    pub password: Option<String>,
    /// The share a file is about, where it does not say.
    pub share: Option<String>,
}

/// The most a form may carry: the file and a little more.
pub(crate) const MOST_FORM: usize = MAX_FILE_BYTES + (1 << 20);

/// A field's bytes, read a piece at a time and refused past `most`.
async fn read_field(
    mut field: axum::extract::multipart::Field<'_>,
    most: usize,
    too_large: &'static str,
) -> Result<Vec<u8>, ApiError> {
    let mut out = Vec::new();
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|_| ApiError::invalid("body: send the file as multipart/form-data"))?
    {
        if out.len() + chunk.len() > most {
            return Err(ApiError::invalid(too_large));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// A short field typed by the person; `None` when it is empty.
async fn read_text(
    field: axum::extract::multipart::Field<'_>,
    most: usize,
    too_long: &'static str,
) -> Result<Option<String>, ApiError> {
    let text = String::from_utf8(read_field(field, most, too_long).await?)
        .map_err(|_| ApiError::invalid("body: a field is not text"))?;
    Ok(Some(text).filter(|t| !t.is_empty()))
}

/// Reads the form, refusing what is too large; values are never quoted back.
pub(crate) async fn upload(mut form: Multipart) -> Result<Upload, ApiError> {
    let unreadable = || ApiError::invalid("body: send the file as multipart/form-data");
    let mut file = None;
    let mut user_inputs = None;
    let mut password = None;
    let mut share = None;
    while let Some(field) = form.next_field().await.map_err(|_| unreadable())? {
        match field.name() {
            Some("file") => {
                // As FastAPI: a part without a file name is not a file.
                let filename = field
                    .file_name()
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| ApiError::invalid("body.file: Expected UploadFile"))?
                    .to_owned();
                let bytes =
                    read_field(field, MAX_FILE_BYTES, "body.file: the file is too large").await?;
                file = Some((bytes, filename));
            }
            Some("user_inputs") => {
                let bytes =
                    read_field(field, MAX_USER_INPUTS, "body.user_inputs: too long").await?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| ApiError::invalid("body.user_inputs: not text"))?;
                user_inputs = Some(text).filter(|t| !t.is_empty());
            }
            Some("password") => {
                password = read_text(field, 128, "body.password: too long").await?;
            }
            Some("share") => share = read_text(field, 20, "body.share: too long").await?,
            _ => {}
        }
    }
    let (file, filename) = file.ok_or_else(|| ApiError::invalid("body.file: Field required"))?;
    Ok(Upload {
        file,
        filename,
        user_inputs,
        password,
        share,
    })
}

#[utoipa::path(post, path = "/api/imports/preview", tag = "imports", params(FileKind),
    request_body(content_type = "multipart/form-data", description = "`file`, and `user_inputs` (JSON) for Fidelity lots"),
    responses((status = 200, description = "What it would add, and the risks to accept before saving"),
              (status = 400, description = "No importer for the source and format"), (status = 422)))]
pub(crate) async fn preview<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(source): Params<FileKind>,
    form: Result<Multipart, MultipartRejection>,
) -> Answer<Preview> {
    // No form at all is a missing file, as FastAPI says.
    let form = form.map_err(|_| ApiError::invalid("body.file: Field required"))?;
    let up = upload(form).await?;
    let preview = run(app.0, move |app| {
        app.imports().preview(&FileToRead {
            source: &source.source,
            format: &source.format,
            content: &up.file,
            member_id: source.member_id,
            options: ImportOptions {
                filename: up.filename,
                user_inputs: up.user_inputs,
            },
            subject: None,
        })
    })
    .await?;
    Ok(axum::Json(preview))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Owner {
    /// Whose statement it is.
    member_id: i64,
}

#[utoipa::path(post, path = "/api/imports/files", tag = "imports", params(Owner),
    request_body(content_type = "multipart/form-data", description = "`file`; `password` for a locked PDF (used once, not kept); `share` for Fidelity lots"),
    responses((status = 200, description = "What kind of statement it is, what it would add, and the risks to accept before saving"),
              (status = 404, description = "No such member"),
              (status = 409, description = "`PASSWORD_NEEDED` or `SHARE_NEEDED`: send it again with that"),
              (status = 422, description = "Not a statement the app reads, or someone else's")))]
pub(crate) async fn preview_file<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(owner): Params<Owner>,
    form: Result<Multipart, MultipartRejection>,
) -> Answer<ChosenPreview> {
    let form = form.map_err(|_| ApiError::invalid("body.file: Field required"))?;
    let up = upload(form).await?;
    let found = run(app.0, move |app| {
        app.imports().preview_chosen(&ChosenFile {
            filename: &up.filename,
            content: &up.file,
            member_id: owner.member_id,
            password: up.password.as_deref(),
            share: up.share.as_deref(),
        })
    })
    .await?;
    Ok(axum::Json(found))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Accept {
    /// Save although the preview listed risks.
    #[serde(default, deserialize_with = "py_bool")]
    accept_risks: bool,
}

#[utoipa::path(post, path = "/api/imports/{preview_id}/commit", tag = "imports",
    params(("preview_id" = String, Path), Accept),
    responses((status = 200, description = "What was saved"), (status = 404, description = "Unknown or expired"),
              (status = 409, description = "Risks not accepted")))]
pub(crate) async fn commit<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(preview_id): Ids<String>,
    Params(accept): Params<Accept>,
) -> Answer<Committed> {
    let done = run(app.0, move |app| {
        app.imports()
            .commit(&preview_id, accept.accept_risks)?
            .ok_or_else(|| ServiceError::NotFound("Preview not found or expired.".into()))
    })
    .await?;
    Ok(axum::Json(done))
}

/// A past import. `changes` counts the stored rows it touched; 0 means nothing to undo.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct BatchView {
    id: i64,
    source: String,
    filename: Option<String>,
    member_id: Option<i64>,
    #[schema(value_type = Option<String>, format = Date)]
    period_start: Option<Date>,
    #[schema(value_type = Option<String>, format = Date)]
    period_end: Option<Date>,
    inserted: i64,
    skipped: i64,
    pruned: i64,
    changes: i64,
    /// UTC, with its `Z`.
    created_at: String,
    undone_at: Option<String>,
}

impl From<&Stored<ImportBatch>> for BatchView {
    fn from(b: &Stored<ImportBatch>) -> BatchView {
        let utc = |t| format!("{}Z", when(t));
        BatchView {
            id: b.id,
            source: b.batch.source.clone(),
            filename: b.batch.filename.clone(),
            member_id: b.batch.member_id,
            period_start: b.batch.period_start,
            period_end: b.batch.period_end,
            inserted: b.batch.inserted,
            skipped: b.batch.skipped,
            pruned: b.batch.pruned,
            changes: b.change_count,
            created_at: utc(b.created_at),
            undone_at: b.undone_at.map(utc),
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Whose {
    /// Comma-separated member IDs.
    member_ids: Option<String>,
}

#[utoipa::path(get, path = "/api/imports/batches", tag = "imports", params(Whose),
    responses((status = 200, body = Vec<BatchView>, description = "Past imports, newest first")))]
pub(crate) async fn batches<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(whose): Params<Whose>,
) -> Answer<Vec<BatchView>> {
    let ids = member_ids(whose.member_ids.as_deref())?;
    let found = run(app.0, move |app| app.imports().batches(ids.as_deref())).await?;
    Ok(axum::Json(found.iter().map(BatchView::from).collect()))
}

#[utoipa::path(post, path = "/api/imports/batches/{batch_id}/undo", tag = "imports",
    params(("batch_id" = i64, Path)),
    responses((status = 200, body = BatchView), (status = 404),
              (status = 409, description = "Undone already, or later changes depend on it")))]
pub(crate) async fn undo<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Answer<BatchView> {
    let batch = run(app.0, move |app| app.imports().undo(id)).await?;
    Ok(axum::Json(BatchView::from(&batch)))
}
