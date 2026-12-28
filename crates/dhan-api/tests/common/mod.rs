//! Replays the API calls a Python recorder made (`tools/parity/python/record_*_api.py`)
//! against the Rust API and lists every answer that differs.
#![allow(clippy::unwrap_used, dead_code, unreachable_pub)] // test support

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_store::SqliteStore;
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use dhan_testkit::json_differences;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// 2026-12-20, 12:00 in India: the day the recorders fix.
pub fn clock() -> Arc<FixedClock> {
    Arc::new(FixedClock("2026-12-20T06:30:00Z".parse().unwrap()))
}

/// The API over `store`, offline, with nothing in the Keychain.
pub fn router(store: SqliteStore, manual_entry: bool) -> Router {
    let kept = Kept::default();
    let ports = Ports {
        clock: clock(),
        web: Arc::new(NoWeb),
        secrets: kept.secrets.clone(),
        mailbox: Arc::new(EmptyMailbox),
        sender: kept.mail.clone(),
        notifier: kept.notes.clone(),
        backup: Arc::new(NoBackup),
    };
    let options = Options {
        allow_manual_entry: manual_entry,
        ..Options::default()
    };
    dhan_api::router(
        Arc::new(App::new(Arc::new(store), ports, options)),
        &HttpConfig::default(),
    )
}

/// A form with a file from `tools/parity/reference`, as `{"multipart": {"file": PATH,
/// "user_inputs": ...}}` names it.
fn multipart(form: &Value) -> (String, Vec<u8>) {
    let boundary = "dhanboard-parity-boundary";
    // A file under the reference folder, or text given inline with its name.
    let (name, file) = if let Some(text) = form["content"].as_str() {
        (form["filename"].as_str().unwrap(), text.as_bytes().to_vec())
    } else {
        let path = form["file"].as_str().unwrap();
        let file = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/parity/reference")
                .join(path),
        )
        .unwrap();
        (path.rsplit('/').next().unwrap(), file)
    };
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend(file);
    body.extend(b"\r\n");
    if let Some(inputs) = form["user_inputs"].as_str() {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"user_inputs\"\r\n\r\n{inputs}\r\n"
            )
            .into_bytes(),
        );
    }
    body.extend(format!("--{boundary}--\r\n").into_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

async fn call(router: &Router, request: &Value) -> (u16, Value) {
    let method = request[0].as_str().unwrap();
    let path = format!("/api{}", request[1].as_str().unwrap());
    let mut r = Request::builder().method(method).uri(path);
    let body = if request[2].is_null() {
        Body::empty()
    } else if let Some(form) = request[2].get("multipart") {
        let (kind, bytes) = multipart(form);
        r = r.header(header::CONTENT_TYPE, kind);
        Body::from(bytes)
    } else {
        r = r.header(header::CONTENT_TYPE, "application/json");
        Body::from(request[2].to_string())
    };
    let response = router.clone().oneshot(r.body(body).unwrap()).await.unwrap();
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The value at `a.b`, `""` being all of it.
fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.')
        .filter(|p| !p.is_empty())
        .fold(v, |v, key| &v[key])
}

/// Leaves out keys, at every depth.
fn without(v: &Value, keys: &[&str]) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| !keys.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), without(v, keys)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|v| without(v, keys)).collect()),
        other => other.clone(),
    }
}

/// `ours` cut to the keys `theirs` has, at every depth; a figure we leave out is Python's
/// null.
fn shaped(ours: &Value, theirs: &Value) -> Value {
    match (ours, theirs) {
        (Value::Object(o), Value::Object(t)) => Value::Object(
            t.iter()
                .filter_map(|(k, tv)| match o.get(k) {
                    Some(v) => Some((k.clone(), shaped(v, tv))),
                    None if tv.is_null() => Some((k.clone(), Value::Null)),
                    None => None,
                })
                .collect(),
        ),
        (Value::Array(o), Value::Array(t)) if o.len() == t.len() => {
            Value::Array(o.iter().zip(t).map(|(o, t)| shaped(o, t)).collect())
        }
        (o, _) => o.clone(),
    }
}

/// Every difference between the recorded answers and the Rust API's.
/// Answers that differ from the recording by the owner's decision, with the migration log's
/// item: the fields left out of the comparison there. Each is checked by a test of its own.
const DECIDED: &[(&str, &[&str], u8)] = &[
    // A typed transaction's ID follows a change to what it says.
    ("manual / changing the sale", &["txn_id"], 8),
];

pub async fn replay(router: &Router, name: &str, steps: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    // `{preview_id}` in a route is the last preview's.
    let mut preview_id = String::from("none");
    for step in steps.as_array().unwrap() {
        let label = format!("{name} / {}", step["name"].as_str().unwrap());
        let mut asked = step["rust"].clone();
        asked[1] = Value::from(
            asked[1]
                .as_str()
                .unwrap()
                .replace("{preview_id}", &preview_id),
        );
        let (status, rust) = call(router, &asked).await;
        if let Some(id) = rust["preview_id"].as_str() {
            id.clone_into(&mut preview_id);
        }
        // A difference kept on purpose: the step says why, and what Rust answers instead.
        if let Some(expected) = step["rust_status"].as_u64() {
            if u64::from(status) != expected || rust["error"]["code"] != step["rust_code"] {
                problems.push(format!(
                    "{label}: status {status}, expected {expected} {}: {rust}",
                    step["rust_code"]
                ));
            }
            continue;
        }
        for c in step["compare"].as_array().unwrap() {
            let python = &step["py_answers"][usize::try_from(c["py"].as_u64().unwrap()).unwrap()];
            let py_status = u16::try_from(python["status"].as_u64().unwrap()).unwrap();
            let path = c["at"].as_str().unwrap();
            // Python found nothing, or refused it: Rust answers the rest with null there, and
            // for a refusal its reason beside it.
            if c["absent"].as_bool() == Some(true) && matches!(py_status, 404 | 422) {
                if py_status == 422 && at(&rust, &format!("{path}_message")).is_null() {
                    problems.push(format!("{label}: no {path}_message"));
                }
                if status != 200 || !at(&rust, path).is_null() {
                    problems.push(format!(
                        "{label}: expected no {path}, got {status} {}",
                        at(&rust, path)
                    ));
                }
                continue;
            }
            if status != py_status {
                problems.push(format!(
                    "{label}: status {status}, Python {py_status}: {rust}"
                ));
                continue;
            }
            let py_body = &python["body"];
            if py_status >= 400 {
                // Messages differ on purpose (no values quoted); the code must not.
                let code = &py_body["error"]["code"];
                if !code.is_null() && *code != rust["error"]["code"] {
                    problems.push(format!(
                        "{label}: code {}, Python {code}",
                        rust["error"]["code"]
                    ));
                }
                continue;
            }
            let mut keys = vec!["created_at"];
            for (step, fields, _item) in DECIDED {
                if *step == label {
                    keys.extend(fields.iter().copied());
                }
            }
            keys.extend(
                c["ignore"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| k.as_str().unwrap()),
            );
            let py_value = without(py_body, &keys);
            let mut rust_value = without(at(&rust, path), &keys);
            if c["extra"].as_bool() == Some(true) {
                rust_value = shaped(&rust_value, &py_value);
            }
            let mut out = Vec::new();
            json_differences(&label, &rust_value, &py_value, &mut out);
            problems.extend(out);
        }
    }
    problems
}
