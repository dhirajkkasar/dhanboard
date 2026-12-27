//! The final ITR file from an assembled draft, checked before it is kept. Ported from
//! `app/services/itr_json_service.py`: nothing is written unless the document passes both
//! the official schema and the tie-outs, so a kept file is one the department's utility
//! can import.

use std::sync::Arc;

use dhan_itr::error::ItrError;
use dhan_itr::forms::get_builder;
use dhan_itr::validation::{ValidationReport, validate_itr_json};
use dhan_ports::{Clock, Store};
use dhan_pytext::{py_json_dumps_indent, py_repr, strip, upper};
use serde_json::Value;

use super::archive::ItrArchive;
use super::service::{ItrService, invalid, load_input, stored_draft};
use crate::{ServiceError, ServiceResult};

/// A return's file checked as it would be generated now. An issue's message can quote the
/// return's figures: for its owner, never a log.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct Checked {
    pub ok: bool,
    pub form: &'static str,
    pub schema_version: &'static str,
    pub issues: Vec<dhan_itr::validation::ValidationIssue>,
}

impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checked")
            .field("ok", &self.ok)
            .field("issues", &self.issues.len())
            .finish_non_exhaustive()
    }
}

/// A generated file and its check.
pub struct GenerateResult {
    pub document: Value,
    pub report: ValidationReport,
    pub schema_version: String,
    pub form: &'static str,
}

impl std::fmt::Debug for GenerateResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The document holds the PAN, the Aadhaar number and the bank accounts.
        f.debug_struct("GenerateResult")
            .field("form", &self.form)
            .field("schema_version", &self.schema_version)
            .finish_non_exhaustive()
    }
}

pub struct ItrJsonService<S> {
    itr: Arc<ItrService<S>>,
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    archive: ItrArchive,
}

impl<S> std::fmt::Debug for ItrJsonService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItrJsonService").finish_non_exhaustive()
    }
}

/// The form selector's name for a form, as the builders print it.
fn form_label(form_type: &str) -> ServiceResult<&'static str> {
    match form_type {
        "ITR2" => Ok("ITR-2"),
        "ITR1" => Ok("ITR-1"),
        other => Err(ServiceError::Invalid(format!(
            "Unknown form type {}",
            py_repr(other)
        ))),
    }
}

/// Whether two drafts have the same figures: the warnings, which depend on the day, left
/// out at the top, and numbers compared by value (Python writes `0` where Rust writes `0.0`).
fn same_figures(a: &Value, b: &Value, top: bool) -> bool {
    match (a, b) {
        #[allow(clippy::float_cmp)] // the same figure, not a close one
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_figures(p, q, false))
        }
        (Value::Object(x), Value::Object(y)) => {
            let kept = |k: &String| !(top && k == "warnings");
            x.keys().filter(|k| kept(k)).count() == y.keys().filter(|k| kept(k)).count()
                && x.iter()
                    .filter(|(k, _)| kept(k))
                    .all(|(k, v)| y.get(k).is_some_and(|w| same_figures(v, w, false)))
        }
        _ => a == b,
    }
}

impl<S: Store> ItrJsonService<S> {
    pub fn new(
        itr: Arc<ItrService<S>>,
        store: Arc<S>,
        clock: Arc<dyn Clock>,
        archive: ItrArchive,
    ) -> ItrJsonService<S> {
        ItrJsonService {
            itr,
            store,
            clock,
            archive,
        }
    }

    /// The document, its form and its assessment year; nothing is kept.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return, one not assembled, one with blockers, one
    /// changed since it was assembled, or a form the year has no builder for.
    pub fn build_document(&self, id: i64) -> ServiceResult<(Value, &'static str, String)> {
        let record = self
            .itr
            .get(id)?
            .ok_or_else(|| ServiceError::NotFound(format!("ITR return {id} not found")))?
            .row;
        if record.status == "filed" {
            return Err(ServiceError::Invalid(format!(
                "The AY {} return is already filed and is kept as filed",
                record.ay_label
            )));
        }
        let Some(stored) = stored_draft(&record)? else {
            return Err(ServiceError::Invalid(
                "Assemble the return (POST .../assemble) before generating the JSON".into(),
            ));
        };
        let blockers: Vec<String> = stored
            .get("blockers")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |b| {
                b.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        if !blockers.is_empty() {
            return Err(ServiceError::Invalid(format!(
                "Resolve these, then assemble again:\n{}",
                blockers.join("\n")
            )));
        }
        let form = form_label(&record.form_type)?;
        let builder = get_builder(form, &record.ay_label).map_err(invalid)?;
        let inp = load_input(&record)?;
        // Python builds from the draft as kept; here the draft is built again and must be the
        // same, so a file never mixes a stale draft with a newer input.
        let draft = self.itr.build_draft(&record, &inp)?;
        let fresh =
            serde_json::to_value(&draft).map_err(|e| ServiceError::Unworkable(e.to_string()))?;
        if !same_figures(&fresh, &stored, true) {
            return Err(ServiceError::Invalid(
                "The return has changed since it was assembled: assemble it again".into(),
            ));
        }
        let document = builder
            .build(&draft, &inp, self.clock.today())
            .map_err(|e| match e {
                ItrError::Rules(r) => ServiceError::Invalid(format!(
                    "No bundled {form} schema for AY {}, so the return cannot be generated offline. ({r})",
                    record.ay_label
                )),
                // For example a Schedule FA country with no code: a fixable input.
                ItrError::Refused(m) => ServiceError::Invalid(format!("Cannot generate {form}: {m}")),
            })?;
        Ok((document, form, record.ay_label))
    }

    /// # Errors
    /// As [`ItrJsonService::build_document`].
    pub fn validate(&self, id: i64) -> ServiceResult<ValidationReport> {
        let (doc, form, ay) = self.build_document(id)?;
        let ay = ay
            .parse()
            .map_err(|_| ServiceError::Invalid(format!("Invalid year label {ay}")))?;
        validate_itr_json(&doc, ay, form).map_err(invalid)
    }

    /// The check of the file as it would be generated now: the schema's and the tie-outs'
    /// issues, with the form and the schema's version.
    ///
    /// # Errors
    /// As [`ItrJsonService::build_document`]; `Unworkable` for a year without a schema.
    pub fn check(&self, id: i64) -> ServiceResult<Checked> {
        let (doc, form, ay_label) = self.build_document(id)?;
        let ay = ay_label
            .parse()
            .map_err(|_| ServiceError::Invalid(format!("Invalid year label {ay_label}")))?;
        let report = validate_itr_json(&doc, ay, form).map_err(invalid)?;
        let schema_version = dhan_rules::itr_schema(ay, form)
            .map_err(|e| ServiceError::Unworkable(e.to_string()))?
            .version();
        Ok(Checked {
            ok: report.ok(),
            form,
            schema_version,
            issues: report.issues,
        })
    }

    /// Generates, checks and keeps the file, then keeps the year's losses for next year.
    ///
    /// # Errors
    /// As [`ItrJsonService::build_document`]; `NeedsConfirmation` while figures that differ
    /// from the department's are undecided and not `confirmed`; `Invalid` when the document
    /// fails its checks (nothing is kept then).
    pub fn generate(&self, id: i64, confirmed: bool) -> ServiceResult<GenerateResult> {
        let (document, form, ay_label) = self.build_document(id)?;
        let record = self
            .itr
            .get(id)?
            .ok_or_else(|| ServiceError::NotFound(format!("ITR return {id} not found")))?
            .row;
        let undecided: Vec<String> = stored_draft(&record)?
            .and_then(|d| d.get("comparison").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter(|r| r.get("open").and_then(Value::as_bool) == Some(true))
            .filter_map(|r| r.get("label").and_then(Value::as_str).map(str::to_owned))
            .collect();
        if !undecided.is_empty() && !confirmed {
            return Err(ServiceError::NeedsConfirmation(format!(
                "These figures differ from the department's and you have not decided about them: {}. \
                 A difference can lead to a notice. Make the file anyway?",
                undecided.join(", ")
            )));
        }
        let ay = ay_label
            .parse()
            .map_err(|_| ServiceError::Invalid(format!("Invalid year label {ay_label}")))?;
        let report = validate_itr_json(&document, ay, form).map_err(invalid)?;
        if !report.ok() {
            return Err(ServiceError::Invalid(format!(
                "Generated {form} failed validation; nothing was written:\n{}",
                report.render()
            )));
        }
        let version = dhan_rules::itr_schema(ay, form)
            .map_err(|e| ServiceError::Unworkable(e.to_string()))?
            .version()
            .to_owned();
        let text = py_json_dumps_indent(&document, 2);
        self.store
            .write(|r| Ok::<_, ServiceError>(r.save_itr_output(id, &text, Some(&version))?))?;
        let pan = upper(strip(&load_input(&record)?.pan));
        self.archive
            .save(&pan, &ay_label, "generated", form, &text)
            .map_err(ServiceError::Failed)?;
        // A generated return is the year's record of its losses: kept so that next year can
        // bring them forward.
        self.itr.write_back_carryforwards(id, None)?;
        Ok(GenerateResult {
            document,
            report,
            schema_version: version,
            form,
        })
    }

    /// The generated file.
    ///
    /// # Errors
    /// `NotFound` for an unknown return or one not generated.
    pub fn output(&self, id: i64) -> ServiceResult<Value> {
        let record = self
            .itr
            .get(id)?
            .ok_or_else(|| ServiceError::NotFound(format!("ITR return {id} not found")))?
            .row;
        let Some(text) = record.output_json.filter(|o| !o.is_empty()) else {
            return Err(ServiceError::NotFound(format!(
                "ITR return {id} has no generated JSON — POST .../generate first"
            )));
        };
        serde_json::from_str(&text).map_err(|e| ServiceError::Unworkable(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::same_figures;

    #[test]
    fn drafts_are_the_same_whatever_the_number_type_and_the_warnings() {
        let a = json!({"x": 0, "y": [1.5, {"z": 2}], "warnings": ["today"]});
        let b = json!({"y": [1.5, {"z": 2.0}], "x": 0.0, "warnings": []});
        assert!(same_figures(&a, &b, true));
        assert!(!same_figures(
            &a,
            &json!({"x": 0, "y": [1.5, {"z": 3}]}),
            true
        ));
        assert!(!same_figures(
            &a,
            &json!({"x": 0, "y": [1.5, {"z": 2}], "w": 1}),
            true
        ));
        assert!(!same_figures(
            &json!({"warnings": [1]}),
            &json!({"warnings": [2]}),
            false
        ));
    }
}
