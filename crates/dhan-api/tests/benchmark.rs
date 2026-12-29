//! GET /api/benchmark: the holdings beside a Nifty 50 index fund, or why they cannot be.
#![allow(clippy::unwrap_used)] // a test file

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

fn router() -> Router {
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
    dhan_api::router(Arc::new(app), &HttpConfig::default())
        .layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))))
}

async fn get(r: &Router, uri: &str) -> (StatusCode, Value) {
    let res = r
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(header::HOST, "localhost:8000")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn an_empty_household_is_told_there_is_nothing_to_compare() {
    let (status, body) = get(&router(), "/api/benchmark").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["fund"], "UTI Nifty 50 Index Fund, Direct Plan, Growth");
    assert_eq!(body["scheme_code"], "120716");
    assert_eq!(body["dividends_included"], true);
    assert_eq!(body["compared"], Value::Null);
    assert_eq!(body["message"], "There is nothing to compare yet.");
}

#[tokio::test]
async fn an_unknown_holding_or_a_bad_list_is_refused() {
    let r = router();
    let (status, body) = get(&r, "/api/benchmark?asset_id=99").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "NOT_FOUND");
    let (status, body) = get(&r, "/api/benchmark?member_ids=one").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");
}
