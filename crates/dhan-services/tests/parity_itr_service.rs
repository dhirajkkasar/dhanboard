//! The returns of the made-up household, prepared, filled, assembled, generated, imported as
//! filed and revised, against Python's `ItrService` and `ItrJsonService`
//! (`tools/parity/python/record_itr_service.py`), step by step on a copy of the same database
//! through `dhan migrate`, with today fixed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhan_ports::{Clock, ItrReturn, Store, Stored};
use dhan_services::ServiceError;
use dhan_services::itr::{ItrArchive, ItrJsonService, ItrService};
use dhan_store::{Database, SqliteStore, migrate_from_python};
use dhan_testkit::json_differences;
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::{Value, json};

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference")
}

struct Fixed(Date);

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
    fn today(&self) -> Date {
        self.0
    }
}

/// The return as the recorder writes it; an input that is not JSON fails, as `json.loads`.
fn record(r: &Stored<ItrReturn>) -> Result<Value, ServiceError> {
    let r = &r.row;
    let input = r
        .input_json
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()
        .map_err(|e| ServiceError::Unworkable(e.to_string()))?;
    Ok(json!({
        "id": r.id, "fy_label": r.fy_label, "ay_label": r.ay_label, "revision": r.revision,
        "status": r.status, "form_type": r.form_type, "input": input,
    }))
}

fn json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("json")
}

#[test]
#[allow(clippy::too_many_lines)] // one arm per step
fn the_returns_of_a_made_up_household_match_python() {
    let doc: Value = serde_json::from_str(
        &std::fs::read_to_string(reference().join("itr_service/steps.json")).expect("steps"),
    )
    .expect("json");
    let dir = std::env::temp_dir().join(format!("dhan-itr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    let source = dir.join("household.sqlite");
    std::fs::copy(reference().join("tax/household.sqlite"), &source).expect("copied");
    let target = dir.join("dhanboard.db");
    migrate_from_python(&source, &target).expect("migrated");
    let today: Date = doc["today"].as_str().expect("today").parse().expect("date");
    let clock = Arc::new(Fixed(today));
    let store = Arc::new(SqliteStore::new(
        Database::open(&target).expect("opened"),
        clock.clone(),
    ));
    let itr = Arc::new(ItrService::new(
        Arc::clone(&store),
        clock.clone(),
        None,
        ItrArchive::default(),
    ));
    let files = ItrJsonService::new(
        Arc::clone(&itr),
        Arc::clone(&store),
        clock,
        ItrArchive::default(),
    );
    assert_eq!(
        json(&ItrService::<SqliteStore>::available_fys()),
        doc["years"]
    );

    let mut found = Vec::new();
    let mut compared = 0;
    for (n, step) in doc["steps"].as_array().expect("steps").iter().enumerate() {
        let name = step["step"].as_str().expect("step");
        let member = step["member_id"].as_i64().expect("member");
        let fy = step["fy"].as_str().expect("fy");
        let id = step["return_id"].as_i64().unwrap_or(0);
        let here = format!("{n} {name} member {member} {fy}");
        let rust: Result<Value, ServiceError> = match name {
            "prepare" => itr.prepare(member, fy).and_then(|r| record(&r)),
            "update" => itr.update_input(id, &step["patch"]).map(|i| json(&i)),
            "readiness" => itr.readiness(id).map(|r| json(&r)),
            "assemble" => itr.assemble(id).map(|d| json(&d)),
            "generate" => files.generate(id, true).map(|g| g.document),
            "losses" => store
                .read(|r| r.losses(member))
                .map(|rows| {
                    let mut rows: Vec<Value> = rows
                        .into_iter()
                        .map(|l| {
                            let l = l.row;
                            json!({
                                "fy_label": l.fy_label, "loss_type": l.loss_type.as_str(),
                                "amount_inr": l.amount_inr, "remaining_inr": l.remaining_inr,
                                "expires_fy_label": l.expires_fy_label, "date_of_filing": l.date_of_filing,
                            })
                        })
                        .collect();
                    rows.sort_by_key(|l| (l["fy_label"].to_string(), l["loss_type"].to_string()));
                    Value::Array(rows)
                })
                .map_err(ServiceError::from),
            "import_filed" => {
                let text = serde_json::to_vec(&step["document"]).expect("document");
                itr.import_filed(member, &text).and_then(|(r, warnings)| {
                    let mut v = record(&r)?;
                    v["warnings"] = json(&warnings);
                    Ok(v)
                })
            }
            "revise" => itr.revise(id).and_then(|r| record(&r)),
            other => panic!("unknown step {other}"),
        };
        match (&rust, step.get("result"), step.get("error")) {
            (Ok(v), Some(python), _) => {
                compared += 1;
                json_differences(&here, v, python, &mut found);
            }
            (Err(e), None, Some(err)) => {
                let (kind, message) =
                    (err[0].as_str().unwrap_or(""), err[1].as_str().unwrap_or(""));
                // Pydantic's own messages, and those that name Python's paths, are not ported.
                let ours = kind == "ValidationError"
                    && !message.starts_with("1 validation error")
                    && !message.contains("app/config");
                if ours && e.to_string() != message {
                    found.push(format!("{here}: rust error {e:?}, python {message:?}"));
                }
            }
            (Ok(_), None, _) => found.push(format!("{here}: python failed with {}", step["error"])),
            (Err(e), Some(_), _) => found.push(format!("{here}: rust failed with {e:?}")),
            _ => found.push(format!("{here}: nothing recorded")),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(compared >= 40, "only {compared} steps compared");
    assert!(
        found.is_empty(),
        "{} differences:\n{}",
        found.len(),
        found
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
