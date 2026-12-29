//! GET /api/loans: the open loans on the Family page, today.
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
async fn an_open_loan_says_what_is_owed_and_when_it_ends() {
    let r = router();
    let (s, _) = call(
        &r,
        "POST",
        "/api/members",
        Some(serde_json::json!({"pan": "ABCPE1234F", "name": "Asha"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, card) = call(&r, "POST", "/api/family-info", Some(serde_json::json!({
        "category": "LOAN", "label": "Home Loan", "member_id": 1,
        "fields": {"Balance Owed": "1,00,000", "Balance As Of": "05/12/2026", "Interest Rate": "12", "EMI": "10,000"}
    }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, body) = call(&r, "GET", "/api/loans", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["loans"].as_array().unwrap().len(), 1);
    let loan = &body["loans"][0];
    assert_eq!(loan["card_id"], card["id"]);
    assert_eq!(loan["member_id"], 1);
    assert_eq!(loan["label"], "Home Loan");
    assert_eq!(loan["owed"], 100_000.0);
    assert_eq!(loan["paid_off"], "2027-11-01");
    assert_eq!(loan["note"], Value::Null);
}

#[tokio::test]
async fn no_loans_is_an_empty_list() {
    let (s, body) = call(&router(), "GET", "/api/loans", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, serde_json::json!({"loans": []}));
}
