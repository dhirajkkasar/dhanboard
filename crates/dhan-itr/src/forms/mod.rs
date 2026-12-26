//! The ITR-1 and ITR-2 files the department's utility imports, built from a return draft.
//! Ported from `app/engine/itr/builders/`.
//!
//! Each form is one builder; an assessment year only fixes its dates and versions, so a new
//! year is a row in [`BUILDERS`], not new code. A year whose official schema is not bundled
//! is listed but refuses to build, because no file goes out unchecked.

mod itr1;
mod itr2;
pub mod skeleton;

use dhan_domain::Ay;
use dhan_rules::{IncomeTax, Regime, itr_schema};
use jiff::civil::{Date, date};
use serde_json::{Map, Value, json};

use crate::deductions;
use crate::draft::ReturnDraft;
use crate::error::ItrError;
use crate::identity;
use crate::input::{Dict, ReturnInput};
use crate::text::{py_repr, thousands};

/// The two forms this app files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Itr1,
    Itr2,
}

/// One form for one assessment year.
#[derive(Debug)]
pub struct Builder {
    kind: Form,
    form: &'static str,
    ay_label: &'static str,
    /// `2026` for AY 2026-27, as the form states it.
    assessment_year: &'static str,
    filing_due_date: &'static str,
    /// The utility refuses a file made before the year opened.
    creation_floor: Date,
}

/// Software and schema versions, literal in the schemas.
const SW_CREATED_BY: &str = "SW00000000";
const FORM_VER: &str = "Ver1.0";

static BUILDERS: [Builder; 3] = [
    Builder {
        kind: Form::Itr1,
        form: "ITR-1",
        ay_label: "2026-27",
        assessment_year: "2026",
        filing_due_date: "2026-07-31",
        creation_floor: date(2026, 4, 1),
    },
    Builder {
        kind: Form::Itr2,
        form: "ITR-2",
        ay_label: "2025-26",
        assessment_year: "2025",
        filing_due_date: "2025-07-31",
        creation_floor: date(2025, 4, 1),
    },
    Builder {
        kind: Form::Itr2,
        form: "ITR-2",
        ay_label: "2026-27",
        assessment_year: "2026",
        filing_due_date: "2026-07-31",
        creation_floor: date(2026, 4, 1),
    },
];

/// The builder for `form` (`ITR-1`, `ITR-2`) and the assessment year.
pub fn get_builder(form: &str, ay_label: &str) -> Result<&'static Builder, ItrError> {
    BUILDERS
        .iter()
        .find(|b| b.form == form && b.ay_label == ay_label)
        .ok_or_else(|| {
            ItrError::Refused(format!(
                "No ITR builder for form {} AY {}",
                crate::text::quoted(form),
                crate::text::quoted(ay_label)
            ))
        })
}

/// Every `(form, assessment year)` with a builder, sorted.
pub fn supported_forms() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<_> = BUILDERS.iter().map(|b| (b.form, b.ay_label)).collect();
    out.sort_unstable();
    out
}

/// `(UsrDeductUndChapVIA, DeductUndChapVIA)`.
type ChapterVia = (Map<String, Value>, Map<String, Value>);

/// What every part of one build reads.
struct Ctx<'a> {
    year: &'a Builder,
    schema: &'static Value,
    rules: &'static IncomeTax,
    draft: &'a ReturnDraft,
    inp: &'a ReturnInput,
}

impl Builder {
    pub fn form(&self) -> &'static str {
        self.form
    }

    pub fn ay_label(&self) -> &'static str {
        self.ay_label
    }

    /// The last day to file on time, `YYYY-MM-DD`.
    pub fn filing_due_date(&self) -> &'static str {
        self.filing_due_date
    }

    /// The ITR document, `{"ITR": {...}}`, dated `generated_on` (no earlier than the year
    /// opened).
    pub fn build(
        &self,
        draft: &ReturnDraft,
        inp: &ReturnInput,
        generated_on: Date,
    ) -> Result<Value, ItrError> {
        if self.kind == Form::Itr1 {
            itr1::guard_eligibility(draft)?;
        }
        let ay: Ay = self.ay_label.parse().map_err(|_| {
            ItrError::Refused(format!("Invalid year label {}", py_repr(self.ay_label)))
        })?;
        let ctx = Ctx {
            year: self,
            schema: itr_schema(ay, self.form)?.json(),
            rules: crate::draft::rules_for(&inp.fy_label)?,
            draft,
            inp,
        };
        match self.kind {
            Form::Itr1 => itr1::build(&ctx, generated_on),
            Form::Itr2 => itr2::build(&ctx, generated_on),
        }
    }

    fn creation_info(&self, generated_on: Date) -> Value {
        let created = generated_on.max(self.creation_floor);
        json!({
            "SWVersionNo": "1.0",
            "SWCreatedBy": SW_CREATED_BY,
            "JSONCreatedBy": SW_CREATED_BY,
            "JSONCreationDate": created.to_string(),
            "IntermediaryCity": "NA",
            "Digest": "-",
        })
    }

    fn form_node(&self) -> Value {
        json!({
            "FormName": self.form,
            "Description": self.form,
            "AssessmentYear": self.assessment_year,
            "SchemaVer": FORM_VER,
            "FormVer": FORM_VER,
        })
    }
}

impl Ctx<'_> {
    fn regime(&self) -> Regime {
        self.draft.tax.regime
    }

    /// A definition of the schema, `$ref` and `allOf` resolved.
    fn def(&self, name: &str) -> Value {
        skeleton::deref(self.schema, &self.schema["definitions"][name])
    }

    /// Name, PAN, address, date of birth: the part both forms share.
    fn personal_info(&self, personal: &mut Map<String, Value>) -> Result<(), ItrError> {
        let inp = self.inp;
        let addr = &inp.address;
        personal.insert("AssesseeName".into(), identity::assessee_name(inp).into());
        let (extra_personal, extra_address) = identity::optional_cells(inp);
        skeleton::update(personal, extra_personal);
        personal.insert("PAN".into(), skeleton::safe_pan(&inp.pan).into());
        let mut address = Map::new();
        for (key, value) in [
            ("ResidenceNo", or_na(&addr.line1)),
            ("LocalityOrArea", or_na(&addr.line2)),
            ("CityOrTownOrDistrict", or_na(&addr.city)),
        ] {
            address.insert(key.into(), value.into());
        }
        address.insert(
            "StateCode".into(),
            skeleton::state_code(&addr.state_code)?.into(),
        );
        address.insert("CountryCode".into(), or(&addr.country_code, "91").into());
        address.insert("CountryCodeMobile".into(), 91.into());
        address.insert(
            "MobileNo".into(),
            skeleton::mobile(addr.mobile.as_deref())?.into(),
        );
        address.insert(
            "EmailAddress".into(),
            or(addr.email.as_deref().unwrap_or(""), "a@b.co").into(),
        );
        skeleton::update(&mut address, extra_address);
        personal.insert("Address".into(), address.into());
        let second = identity::same_second_address(personal);
        skeleton::update(personal, second);
        personal.insert(
            "DOB".into(),
            or(inp.dob.as_deref().unwrap_or(""), "1990-01-01").into(),
        );
        Ok(())
    }

    /// `(UsrDeductUndChapVIA, DeductUndChapVIA)`: what was claimed, and what is deductible
    /// within each section's limit and the income there is. The second must come to the
    /// deduction the tax used, or the return would contradict itself.
    fn chapter_via_blocks(
        &self,
        usr_node: &Value,
        allowed_node: &Value,
        applied: i64,
    ) -> Result<ChapterVia, ItrError> {
        let regime = self.regime();
        let within_limits = deductions::allowed_for(self.inp, regime, self.rules);
        let mut claimed = deductions::claims(self.inp);
        if regime == Regime::New {
            claimed.retain(|k, _| within_limits.contains_key(k));
        }
        #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
        let fitted: Dict<f64> = deductions::fit(&within_limits, applied as f64)
            .into_iter()
            .map(|(k, v)| (k, v as f64))
            .collect();
        let (usr, unknown_usr) = skeleton::chapter_via_block(self.schema, usr_node, &claimed);
        let (allowed, unknown_allowed) =
            skeleton::chapter_via_block(self.schema, allowed_node, &fitted);
        let mut unknown: Vec<String> = unknown_usr.into_iter().chain(unknown_allowed).collect();
        unknown.sort();
        unknown.dedup();
        if !unknown.is_empty() {
            return Err(ItrError::Refused(format!(
                "Unrecognised Chapter VI-A section name(s) for {}: {}",
                self.year.form,
                unknown.join(", ")
            )));
        }
        let total = allowed
            .get("TotalChapVIADeductions")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if total != applied {
            #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
            return Err(ItrError::Refused(format!(
                "Chapter VI-A deductions of Rs {} are allowable but the tax used Rs {} — assemble again",
                thousands(total as f64),
                thousands(applied as f64)
            )));
        }
        Ok((usr, allowed))
    }

    /// Python's `inp.verification.get(key) or default`.
    fn verification(&self, key: &str) -> Option<&str> {
        self.inp
            .verification
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }
}

/// Python's `text or default`.
fn or<'a>(text: &'a str, default: &'a str) -> &'a str {
    if text.is_empty() { default } else { text }
}

fn or_na(text: &str) -> &str {
    or(text, "NA")
}

/// The ITR file's object at `key`, as a map; see [`skeleton::node`].
fn at<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    skeleton::node(map, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_as_python() {
        assert_eq!(
            supported_forms(),
            vec![
                ("ITR-1", "2026-27"),
                ("ITR-2", "2025-26"),
                ("ITR-2", "2026-27")
            ]
        );
        assert_eq!(
            get_builder("ITR-2", "2025-26").unwrap().ay_label(),
            "2025-26"
        );
        assert_eq!(
            get_builder("ITR-3", "2026-27").unwrap_err().to_string(),
            "No ITR builder for form 'ITR-3' AY '2026-27'"
        );
    }
}
