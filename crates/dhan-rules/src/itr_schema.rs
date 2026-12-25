//! The official ITR JSON schemas the CBDT publishes per assessment year and form, bundled
//! so the app never emits a return it has not validated. Ported from
//! `app/engine/itr/schema_loader.py`.

use std::sync::OnceLock;

use dhan_domain::Ay;

use crate::RulesError;

/// One bundled schema file.
#[derive(Debug)]
pub struct ItrSchema {
    ay: &'static str,
    form: &'static str,
    file_name: &'static str,
    text: &'static str,
    json: OnceLock<serde_json::Value>,
}

macro_rules! schema {
    ($ay:literal, $form:literal, $file:literal) => {
        ItrSchema {
            ay: $ay,
            form: $form,
            file_name: $file,
            text: include_str!(concat!("../data/itr_schemas/AY", $ay, "/", $file)),
            json: OnceLock::new(),
        }
    };
}

static BUNDLED: [ItrSchema; 2] = [
    schema!("2026-27", "ITR-1", "ITR-1_2026_Main_V1.1.json"),
    schema!("2026-27", "ITR-2", "ITR-2_2026_Main_V1.2.json"),
];

/// The newest bundled schema for `form` (`ITR-1`, `ITR-2`) in this assessment year.
pub fn itr_schema(ay: Ay, form: &str) -> Result<&'static ItrSchema, RulesError> {
    let label = ay.label();
    BUNDLED
        .iter()
        .filter(|s| s.ay == label && s.form == form)
        .max_by_key(|s| s.version_numbers())
        .ok_or_else(|| RulesError::MissingItrSchema {
            ay,
            form: dhan_domain::echo(form),
        })
}

impl ItrSchema {
    pub fn form(&self) -> &'static str {
        self.form
    }

    pub fn file_name(&self) -> &'static str {
        self.file_name
    }

    /// The pinned version from the file name, such as `V1.2`.
    pub fn version(&self) -> &'static str {
        let name = self.file_name;
        name.rfind("_V")
            .and_then(|i| name[i + 1..].strip_suffix(".json"))
            .unwrap_or("unknown")
    }

    fn version_numbers(&self) -> (u32, u32) {
        let v = self.version().trim_start_matches('V');
        let (major, minor) = v.split_once('.').unwrap_or(("0", "0"));
        (major.parse().unwrap_or(0), minor.parse().unwrap_or(0))
    }

    /// The schema document, parsed on first use.
    pub fn json(&self) -> &serde_json::Value {
        self.json.get_or_init(|| {
            serde_json::from_str(self.text).expect("bundled schema is JSON (checked by tests)")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ay(s: &str) -> Ay {
        s.parse().unwrap()
    }

    // Ported from tests/unit/test_schema_loader.py.
    #[test]
    fn schema_exists_for_ay_2026_27() {
        assert_eq!(
            itr_schema(ay("2026-27"), "ITR-2").unwrap().file_name(),
            "ITR-2_2026_Main_V1.2.json"
        );
    }

    #[test]
    fn schema_version_is_pinned() {
        assert_eq!(
            itr_schema(ay("2026-27"), "ITR-2").unwrap().version(),
            "V1.2"
        );
        assert_eq!(
            itr_schema(ay("2026-27"), "ITR-1").unwrap().version(),
            "V1.1"
        );
    }

    #[test]
    fn loads_draft4_schema_with_itr_root() {
        for s in &BUNDLED {
            let schema = s.json();
            assert_eq!(schema["$schema"], "http://json-schema.org/draft-04/schema#");
            assert!(schema["properties"].get("ITR").is_some());
            assert!(schema["definitions"].as_object().unwrap().len() > 100 || s.form == "ITR-1");
        }
    }

    #[test]
    fn missing_ay_or_form_is_refused() {
        assert!(matches!(
            itr_schema(ay("2030-31"), "ITR-2"),
            Err(RulesError::MissingItrSchema { .. })
        ));
        assert!(matches!(
            itr_schema(ay("2026-27"), "ITR-9"),
            Err(RulesError::MissingItrSchema { .. })
        ));
    }
}
