//! `GET /api/retirement`: the plan's starting money, its assumptions and what it comes to,
//! on the made-up demo household.
#![allow(clippy::unwrap_used)] // a test file

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use dhan_store::SqliteStore;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn get(uri: &str) -> (StatusCode, Value) {
    let router = common::router(SqliteStore::demo(common::clock()).unwrap(), false);
    let res = router
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn without_an_age_it_gives_the_money_and_the_defaults() {
    let (status, body) = get("/api/retirement").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["pots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["kind"] == "OTHER")
    );
    assert_eq!(body["assumptions"]["retire_at"], 60);
    assert_eq!(body["assumptions"]["plan_to"], 85);
    assert_eq!(body["assumptions"]["nps_annuity_pct"], 20.0);
    assert_eq!(body["plan"], Value::Null);
    assert_eq!(body["problem"], Value::Null);
}

#[tokio::test]
async fn with_an_age_and_spending_it_gives_the_plan() {
    let (status, body) =
        get("/api/retirement?age_now=40&monthly_spending=60000&retire_at=55&plan_to=90").await;
    assert_eq!(status, StatusCode::OK);
    let plan = &body["plan"];
    assert!(plan["at_retirement"].as_f64().unwrap() > 0.0);
    assert_eq!(plan["by_age"].as_array().unwrap().len(), 51);
    assert_eq!(plan["by_age"][0]["age"], 40);
    assert_eq!(body["assumptions"]["retire_at"], 55);
}

#[tokio::test]
async fn assumptions_that_make_no_sense_are_answered_with_why() {
    let (status, body) = get("/api/retirement?age_now=40&monthly_spending=60000&plan_to=50").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["plan"], Value::Null);
    assert_eq!(body["problem"], "Plan to an age after retirement");
    let (status, _) = get("/api/retirement?age_now=forty").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
