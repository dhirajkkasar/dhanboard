//! `/api/demo`: a made-up household beside the real one, sharing nothing with it.
#![allow(clippy::unwrap_used)] // a test file

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, DemoMaker, HttpConfig, Options, Ports};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn clock() -> Arc<FixedClock> {
    Arc::new(FixedClock("2026-12-20T06:30:00Z".parse().unwrap()))
}

fn app(store: SqliteStore) -> App<SqliteStore> {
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
    App::new(Arc::new(store), ports, Options::default())
}

/// An empty app with the demo beside it.
fn router(token: Option<&str>) -> Router {
    let demo: DemoMaker<SqliteStore> =
        Arc::new(|| Ok(app(SqliteStore::demo(clock()).map_err(|e| e.to_string())?)));
    let own = SqliteStore::new(Database::open_in_memory().unwrap(), clock());
    let config = HttpConfig {
        token: token.map(str::to_owned),
        ..HttpConfig::default()
    };
    dhan_api::router(Arc::new(app(own).with_demo(demo)), &config)
}

async fn call(
    r: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    extra: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "localhost:8000")
        .header(header::CONTENT_TYPE, "application/json");
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let res = r.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn people(r: &Router, uri: &str) -> usize {
    let (s, body) = call(r, "GET", uri, None, &[]).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    body.as_array().unwrap().len()
}

#[tokio::test]
async fn the_demo_and_the_real_household_never_mix() {
    let r = router(None);
    assert_eq!(people(&r, "/api/members").await, 0);
    assert_eq!(people(&r, "/api/demo/members").await, 2);
    let asha = json!({"name": "Asha Example", "pan": "AAAPA0000A"});
    let (s, body) = call(&r, "POST", "/api/demo/members", Some(asha), &[]).await;
    assert!(s.is_success(), "{s} {body}");
    assert_eq!(people(&r, "/api/demo/members").await, 3);
    assert_eq!(people(&r, "/api/members").await, 0);
    let (s, body) = call(&r, "GET", "/api/demo/holdings?status=all", None, &[]).await;
    assert_eq!(s, StatusCode::OK);
    // A route with a value in its path.
    let id = body["holdings"][0]["asset_id"].as_i64().unwrap();
    let (s, one) = call(&r, "GET", &format!("/api/demo/assets/{id}"), None, &[]).await;
    assert_eq!(s, StatusCode::OK, "{one}");
    assert_eq!(one["id"], id);
    // Started again: what was changed in it is gone.
    let (s, _) = call(&r, "POST", "/api/demo", None, &[]).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(people(&r, "/api/demo/members").await, 2);
    // There is no demo inside the demo.
    let (s, _) = call(&r, "POST", "/api/demo/demo", None, &[]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_demo_is_behind_the_same_guards() {
    let r = router(Some("a-made-up-token-of-thirty-two-chars"));
    for (method, uri) in [("GET", "/api/demo/members"), ("POST", "/api/demo")] {
        let (s, _) = call(&r, method, uri, None, &[]).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    let r = router(None);
    for (method, uri) in [("GET", "/api/demo/members"), ("POST", "/api/demo")] {
        let from = [("origin", "https://elsewhere.example.com")];
        let (s, _) = call(&r, method, uri, None, &from).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}");
    }
}
