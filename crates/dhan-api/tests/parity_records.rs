//! The records routes against Python's: the same calls on the same made-up household, as
//! `tools/parity/python/record_records_api.py` recorded them, give the same answers.
#![allow(clippy::unwrap_used)] // a test file

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use dhan_testkit::json_differences;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

const RECORDED: &str = include_str!("../../../tools/parity/reference/api/records.json");

fn router(manual_entry: bool) -> Router {
    let now = "2026-12-20T06:30:00Z".parse().unwrap();
    let clock = Arc::new(FixedClock(now));
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().unwrap(),
        clock.clone(),
    ));
    let kept = Kept::default();
    let ports = Ports {
        clock,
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
        Arc::new(App::new(store, ports, options)),
        &HttpConfig::default(),
    )
}

async fn call(router: &Router, request: &Value) -> (u16, Value) {
    let method = request[0].as_str().unwrap();
    let path = format!("/api{}", request[1].as_str().unwrap());
    let mut r = Request::builder().method(method).uri(path);
    let body = if request[2].is_null() {
        Body::empty()
    } else {
        r = r.header(header::CONTENT_TYPE, "application/json");
        Body::from(request[2].to_string())
    };
    let response = router.clone().oneshot(r.body(body).unwrap()).await.unwrap();
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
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

async fn scenario(name: &str, manual_entry: bool) -> Vec<String> {
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    let r = router(manual_entry);
    let mut problems = Vec::new();
    for step in recorded[name].as_array().unwrap() {
        let label = format!("{name} / {}", step["name"].as_str().unwrap());
        let (status, rust) = call(&r, &step["rust"]).await;
        for c in step["compare"].as_array().unwrap() {
            let python = &step["py_answers"][usize::try_from(c["py"].as_u64().unwrap()).unwrap()];
            let py_status = u16::try_from(python["status"].as_u64().unwrap()).unwrap();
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
            keys.extend(
                c["ignore"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| k.as_str().unwrap()),
            );
            let py_value = without(py_body, &keys);
            let mut rust_value = without(at(&rust, c["at"].as_str().unwrap()), &keys);
            if c["extra"].as_bool().unwrap()
                && let (Value::Object(ours), Value::Object(theirs)) = (&mut rust_value, &py_value)
            {
                ours.retain(|k, _| theirs.contains_key(k));
            }
            let mut out = Vec::new();
            json_differences(&label, &rust_value, &py_value, &mut out);
            problems.extend(out);
        }
    }
    problems
}

#[tokio::test]
async fn records_routes_answer_as_python_with_manual_entry() {
    let problems = scenario("manual", true).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[tokio::test]
async fn entry_rules_answer_as_python() {
    let problems = scenario("rules", false).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
