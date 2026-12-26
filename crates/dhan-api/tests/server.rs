//! The server's shell: the token, error answers, CORS, the docs, the web app, and the
//! start-up tasks and schedule wired as Python's.
#![allow(clippy::unwrap_used)] // a test file

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use jiff::Timestamp;
use serde_json::{Value, json};
use tower::ServiceExt;

fn app(options: Options) -> (Arc<App<SqliteStore>>, Kept) {
    let now: Timestamp = "2026-12-20T06:30:00Z".parse().unwrap();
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
    (Arc::new(App::new(store, ports, options)), kept)
}

fn router(token: Option<&str>, origins: &[&str]) -> Router {
    let config = HttpConfig {
        token: token.map(str::to_owned),
        cors_origins: origins.iter().map(|o| (*o).to_owned()).collect(),
        hosts: None,
    };
    dhan_api::router(app(Options::default()).0, &config)
}

async fn call(
    router: &Router,
    request: Request<Body>,
) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_owned()))
        .collect();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, body)
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

#[tokio::test]
async fn health_needs_no_token() {
    let r = router(Some("s3cret"), &[]);
    let (status, _, body) = call(&r, get("/health")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body), json!({"status": "ok"}));
}

#[tokio::test]
async fn api_asks_for_the_token_either_way_python_took_it() {
    let r = router(Some("s3cret"), &[]);
    let (status, _, body) = call(&r, get("/api/meta")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(&body), json!({"detail": "Unauthorized"}));

    for (name, value) in [
        ("authorization", "Bearer s3cret"),
        ("authorization", "bearer s3cret"),
        ("x-api-token", "s3cret"),
    ] {
        let request = Request::get("/api/meta")
            .header(name, value)
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = call(&r, request).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        let meta = json_of(&body);
        assert_eq!(meta["version"], env!("CARGO_PKG_VERSION"));
        assert!(
            meta["fiscal_years"]
                .as_array()
                .unwrap()
                .contains(&json!("2025-26"))
        );
    }
    for (name, value) in [
        ("authorization", "Bearer s3cre"),
        ("authorization", "Bearer s3cret2"),
        ("authorization", "s3cret"),
        ("authorization", "Basic s3cret"),
        ("x-api-token", ""),
    ] {
        let request = Request::get("/api/meta")
            .header(name, value)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            call(&r, request).await.0,
            StatusCode::UNAUTHORIZED,
            "{name}: {value}"
        );
    }
}

#[tokio::test]
async fn no_token_or_changeme_lets_everyone_in() {
    for token in [None, Some(""), Some("changeme")] {
        let r = router(token, &[]);
        assert_eq!(
            call(&r, get("/api/meta")).await.0,
            StatusCode::OK,
            "{token:?}"
        );
    }
}

#[tokio::test]
async fn unknown_api_paths_answer_in_the_error_shape() {
    let r = router(None, &[]);
    for path in ["/api/nope", "/api"] {
        let (status, _, body) = call(&r, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        let error = &json_of(&body)["error"];
        assert_eq!(error["code"], "NOT_FOUND");
        assert!(error["message"].is_string());
    }
}

#[tokio::test]
async fn the_web_app_answers_every_other_path() {
    let r = router(Some("s3cret"), &[]);
    for path in ["/", "/portfolio", "/assets/12"] {
        let (status, headers, body) = call(&r, get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(
            header(&headers, "content-type")
                .unwrap()
                .starts_with("text/html")
        );
        assert!(String::from_utf8(body).unwrap().contains("Dhanboard"));
    }
}

#[tokio::test]
async fn the_docs_describe_the_api() {
    let r = router(Some("s3cret"), &[]);
    let (status, _, body) = call(&r, get("/openapi.json")).await;
    assert_eq!(status, StatusCode::OK);
    let doc = json_of(&body);
    assert!(doc["paths"]["/api/meta"]["get"].is_object());
    assert!(doc["paths"]["/health"]["get"].is_object());
    let (status, headers, _) = call(&r, get("/docs/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        header(&headers, "content-type")
            .unwrap()
            .starts_with("text/html")
    );
}

#[tokio::test]
async fn cors_allows_the_listed_origins_with_credentials() {
    let r = router(Some("s3cret"), &["http://localhost:3000"]);
    let preflight = |origin: &str| {
        Request::builder()
            .method("OPTIONS")
            .uri("/api/meta")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "authorization")
            .body(Body::empty())
            .unwrap()
    };
    let (status, headers, _) = call(&r, preflight("http://localhost:3000")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header(&headers, "access-control-allow-origin"),
        Some("http://localhost:3000")
    );
    assert_eq!(
        header(&headers, "access-control-allow-credentials"),
        Some("true")
    );
    let (_, headers, _) = call(&r, preflight("http://evil.example")).await;
    assert_eq!(header(&headers, "access-control-allow-origin"), None);

    let any = router(None, &["*"]);
    let (_, headers, _) = call(&any, preflight("http://elsewhere.example")).await;
    assert_eq!(header(&headers, "access-control-allow-origin"), Some("*"));
    assert_eq!(header(&headers, "access-control-allow-credentials"), None);
}

#[tokio::test]
async fn a_body_too_large_is_refused() {
    let r = router(None, &[]);
    let big = vec![b' '; dhan_api::MAX_BODY + 1];
    let request = Request::post("/api/meta")
        .header(header::CONTENT_LENGTH, big.len())
        .body(Body::from(big))
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::PAYLOAD_TOO_LARGE);
}

#[test]
fn start_up_runs_without_a_household() {
    let (app, kept) = app(Options {
        epf_autofill: true,
        ..Options::default()
    });
    app.start_up();
    assert!(kept.notes.0.lock().unwrap().is_empty());
}

#[test]
fn the_schedule_runs_prices_then_the_statement_check() {
    let (app, kept) = app(Options::default());
    // 20 December: the prices are due, and the statement check of the month.
    let ran = app.scheduler().tick().unwrap();
    assert_eq!(ran, ["prices", "statements"]);
    let status = app.scheduler().status().unwrap();
    assert!(status["prices"].last_ok.is_some());
    // With no mailbox set up there is nothing to read, and no one to email.
    assert!(status["statements"].last_ok.is_some(), "{status:?}");
    assert!(kept.mail.0.lock().unwrap().is_empty());
    assert!(kept.notes.0.lock().unwrap().is_empty());
    // Nothing is due again the same hour.
    assert_eq!(app.scheduler().tick().unwrap(), [] as [&str; 0]);
}

fn guarded(token: Option<&str>) -> Router {
    let config = HttpConfig {
        token: token.map(str::to_owned),
        cors_origins: vec!["http://localhost:3000".to_owned()],
        hosts: Some(HttpConfig::loopback_hosts()),
    };
    dhan_api::router(app(Options::default()).0, &config)
}

fn from(host: Option<&str>, origin: Option<&str>) -> Request<Body> {
    let mut r = Request::get("/api/meta");
    if let Some(h) = host {
        r = r.header(header::HOST, h);
    }
    if let Some(o) = origin {
        r = r.header(header::ORIGIN, o);
    }
    r.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn another_name_pointed_at_this_computer_is_refused() {
    let r = guarded(None);
    for host in [
        "localhost:8000",
        "127.0.0.1:8000",
        "[::1]:8000",
        "LOCALHOST",
    ] {
        assert_eq!(
            call(&r, from(Some(host), None)).await.0,
            StatusCode::OK,
            "{host}"
        );
    }
    for host in [Some("evil.test:8000"), Some("localhost.evil.test"), None] {
        let (status, _, body) = call(&r, from(host, None)).await;
        assert_eq!(status, StatusCode::MISDIRECTED_REQUEST, "{host:?}");
        assert_eq!(json_of(&body)["error"]["code"], "UNKNOWN_HOST");
    }
    // The page and the health check too, not only the API.
    let request = Request::get("/health")
        .header(header::HOST, "evil.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::MISDIRECTED_REQUEST);
}

#[tokio::test]
async fn with_no_token_only_known_pages_reach_the_data() {
    let r = guarded(None);
    let ok = [
        None,
        Some("http://localhost:3000"),
        Some("http://localhost:8000"),
        Some("http://127.0.0.1:8000"),
    ];
    for origin in ok {
        let host = Some(if origin == Some("http://127.0.0.1:8000") {
            "127.0.0.1:8000"
        } else {
            "localhost:8000"
        });
        assert_eq!(
            call(&r, from(host, origin)).await.0,
            StatusCode::OK,
            "{origin:?}"
        );
    }
    for origin in [
        "http://evil.test",
        "null",
        "http://localhost:3001",
        "http://localhost:8000.evil.test",
    ] {
        let (status, _, body) = call(&r, from(Some("localhost:8000"), Some(origin))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin}");
        assert_eq!(json_of(&body)["error"]["code"], "UNKNOWN_ORIGIN");
    }
    // A form posted from another site is refused before any route runs.
    let post = Request::post("/api/meta")
        .header(header::HOST, "localhost:8000")
        .header(header::ORIGIN, "http://evil.test")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("a=1"))
        .unwrap();
    assert_eq!(call(&r, post).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn with_a_token_the_token_decides() {
    let r = guarded(Some("s3cret-but-long-enough-for-a-test"));
    let request = Request::get("/api/meta")
        .header(header::HOST, "localhost:8000")
        .header(header::ORIGIN, "http://elsewhere.example")
        .header("x-api-token", "s3cret-but-long-enough-for-a-test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::OK);
    assert_eq!(
        call(&r, from(Some("localhost:8000"), None)).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn only_get_reaches_the_web_app() {
    let r = router(None, &[]);
    let request = Request::post("/portfolio").body(Body::empty()).unwrap();
    let (status, _, body) = call(&r, request).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(json_of(&body)["error"]["code"], "METHOD_NOT_ALLOWED");
}
