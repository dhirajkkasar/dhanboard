//! GET /api/inbox/summary-email: what came of the last summary email.
//! In a file of its own: one mailbox check runs at a time in a process, so another test's would refuse it.
#![allow(clippy::unwrap_used)] // a test file

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_ports::SecretStore;
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn router() -> (Router, Kept) {
    let clock = Arc::new(FixedClock("2026-12-20T06:30:00Z".parse().unwrap()));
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
    let app = App::new(store, ports, Options::default());
    let r = dhan_api::router(Arc::new(app), &HttpConfig::default())
        .layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    (r, kept)
}

async fn call(r: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "localhost:8000");
    if body.is_some() {
        req = req.header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let res = r.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn the_last_summary_email_says_what_came_of_it() {
    let (r, kept) = router();
    let last = || async {
        let (status, body) = call(&r, "GET", "/api/inbox/summary-email", None).await;
        assert_eq!(status, StatusCode::OK);
        body
    };
    assert_eq!(last().await, Value::Null);

    let address = "statements@example.com";
    kept.secrets.set(dhan_ports::ADDRESS, address).unwrap();
    let dry = call(&r, "POST", "/api/inbox/check?dry_run=true", None).await;
    assert_eq!(dry.0, StatusCode::OK);
    assert_eq!(last().await, Value::Null, "a dry run sends none");

    let done = call(&r, "POST", "/api/inbox/check", None).await;
    assert_eq!(done.0, StatusCode::OK);
    assert_eq!(last().await["outcome"], "no_address");

    let asha = json!({"pan": "ABCPE1234F", "name": "Asha"});
    let made = call(&r, "POST", "/api/members", Some(asha)).await;
    assert_eq!(made.0, StatusCode::CREATED);
    let theirs = json!({"member_addresses": {"1": ["asha@example.com"]}});
    let set = call(&r, "PUT", "/api/inbox/settings", Some(theirs)).await;
    assert_eq!(set.0, StatusCode::OK, "{}", set.1);
    let done = call(&r, "POST", "/api/inbox/check", None).await;
    assert_eq!(done.0, StatusCode::OK);
    let last = last().await;
    assert_eq!(last["outcome"]["sent_to"], "asha@example.com");
    assert!(last["at"].as_str().unwrap().starts_with("2026-12-2"));
    assert_eq!(kept.mail.0.lock().unwrap().len(), 1);
}
