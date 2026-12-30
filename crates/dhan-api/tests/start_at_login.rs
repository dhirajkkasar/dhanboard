//! /api/start-at-login: the switch, only from this computer, and only where it can be had.
#![allow(clippy::unwrap_used)] // a test file

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_ports::{LoginStatus, StartAtLogin};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// A login item that is only a word in memory.
#[derive(Default)]
struct Stand(Mutex<bool>);

impl StartAtLogin for Stand {
    fn status(&self) -> LoginStatus {
        LoginStatus {
            available: true,
            on: *self.0.lock().unwrap(),
            note: None,
        }
    }
    fn set(&self, on: bool) -> Result<(), String> {
        if !on {
            return Err("No room.".into());
        }
        *self.0.lock().unwrap() = on;
        Ok(())
    }
}

fn router(login: Option<Arc<dyn StartAtLogin>>, peer: [u8; 4]) -> Router {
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
    let app = App::new(store, ports, Options::default()).with_start_at_login(login);
    dhan_api::router(Arc::new(app), &HttpConfig::default())
        .layer(MockConnectInfo(SocketAddr::from((peer, 50_000))))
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

const AT: &str = "/api/start-at-login";
const HERE: [u8; 4] = [127, 0, 0, 1];

#[tokio::test]
async fn it_is_turned_on_and_off_from_this_computer() {
    let r = router(Some(Arc::new(Stand::default())), HERE);
    let (s, body) = call(&r, "GET", AT, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, json!({"available": true, "on": false, "note": null}));
    let (s, body) = call(&r, "PUT", AT, Some(json!({"on": true}))).await;
    assert_eq!((s, &body["on"]), (StatusCode::OK, &json!(true)));
    let (s, body) = call(&r, "PUT", AT, Some(json!({"on": false}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        body["error"],
        json!({"code": "NOT_CHANGED", "message": "No room."})
    );
}

#[tokio::test]
async fn another_computer_cannot_change_it() {
    let stand = Arc::new(Stand::default());
    let r = router(Some(stand.clone()), [192, 168, 1, 9]);
    let (s, body) = call(&r, "PUT", AT, Some(json!({"on": true}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "NOT_ON_THIS_COMPUTER");
    assert!(!*stand.0.lock().unwrap());
}

#[tokio::test]
async fn outside_a_download_it_says_why_not() {
    let r = router(None, HERE);
    let (_, body) = call(&r, "GET", AT, None).await;
    assert_eq!(body["available"], false);
    assert!(body["note"].as_str().unwrap().contains("download"));
    let (s, body) = call(&r, "PUT", AT, Some(json!({"on": true}))).await;
    assert_eq!(
        (s, &body["error"]["code"]),
        (StatusCode::CONFLICT, &json!("NOT_AVAILABLE"))
    );
    // Nothing but on or off is taken: no path and no name.
    let odd = json!({"on": true, "script": "x"});
    assert_eq!(
        call(&r, "PUT", AT, Some(odd)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
