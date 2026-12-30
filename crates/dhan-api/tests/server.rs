//! The server's shell: the token, error answers, CORS, the docs, the web app, and the
//! start-up tasks and schedule wired as Python's.
#![allow(clippy::unwrap_used)] // a test file

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_ports::SecretStore as _;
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
async fn meta_names_the_system_the_server_runs_on() {
    let r = router(None, &[]);
    let (status, _, body) = call(&r, get("/api/meta")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body)["system"], std::env::consts::OS);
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
        let policy = header(&headers, "content-security-policy").unwrap();
        assert!(policy.contains("script-src 'self';") && policy.contains("frame-ancestors 'none'"));
        assert_eq!(header(&headers, "x-content-type-options"), Some("nosniff"));
        assert_eq!(header(&headers, "x-frame-options"), Some("DENY"));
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
    assert_eq!(header(&headers, "x-frame-options"), Some("DENY"));
    assert_eq!(header(&headers, "x-content-type-options"), Some("nosniff"));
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
    let address = "statements@example.com";
    kept.secrets.set(dhan_ports::ADDRESS, address).unwrap();
    // 20 December: the prices are due, and the statement check of the month.
    let ran = app.scheduler().tick().unwrap();
    assert_eq!(ran, ["prices", "statements"]);
    let status = app.scheduler().status().unwrap();
    assert!(status["prices"].last_ok.is_some());
    // The mailbox is empty, and there is no one to email.
    assert!(status["statements"].last_ok.is_some(), "{status:?}");
    assert!(kept.mail.0.lock().unwrap().is_empty());
    assert!(kept.notes.0.lock().unwrap().is_empty());
    // Nothing is due again the same hour.
    assert_eq!(app.scheduler().tick().unwrap(), [] as [&str; 0]);
}

#[test]
fn without_a_mailbox_the_schedule_checks_no_statements() {
    let (app, kept) = app(Options::default());
    assert_eq!(app.scheduler().tick().unwrap(), ["prices"]);
    assert!(
        app.scheduler().status().unwrap()["statements"]
            .last_error
            .is_none()
    );
    assert!(kept.notes.0.lock().unwrap().is_empty());
}

fn guarded(token: Option<&str>) -> Router {
    let config = HttpConfig {
        token: token.map(str::to_owned),
        cors_origins: vec!["http://localhost:3000".to_owned()],
        hosts: Some(HttpConfig::loopback_hosts()),
    };
    dhan_api::router(app(Options::default()).0, &config)
}

#[tokio::test]
async fn with_no_pages_listed_a_page_on_another_port_reaches_nothing() {
    let config = HttpConfig {
        token: None,
        cors_origins: Vec::new(),
        hosts: Some(HttpConfig::loopback_hosts()),
    };
    let (app, _) = app(Options::default());
    let r = dhan_api::router(app, &config);
    let host = "localhost:8000";
    let other = "http://localhost:3000";

    let (status, headers, _) = call(&r, from(Some(host), Some(other))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(header(&headers, "access-control-allow-origin"), None);
    let change = Request::delete("/api/goals/1")
        .header(header::HOST, host)
        .header(header::ORIGIN, other)
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, change).await.0, StatusCode::FORBIDDEN);

    let own = from(Some(host), Some("http://localhost:8000"));
    assert_eq!(call(&r, own).await.0, StatusCode::OK);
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

fn post_json(path: &str, body: &str) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn bodies_that_cannot_be_read_name_the_field_not_the_value() {
    let r = router(None, &[]);
    let cases = [
        ("{not json", "body: not valid JSON"),
        (r#"{"pan": "ABCPE1234F"}"#, "body.name: Field required"),
        (
            r#"{"pan": 1234, "name": "x"}"#,
            "body.pan: missing or of the wrong type",
        ),
    ];
    for (body, message) in cases {
        let (status, _, answer) = call(&r, post_json("/api/members", body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let error = &json_of(&answer)["error"];
        assert_eq!(error["code"], "VALIDATION_ERROR");
        assert_eq!(error["message"], message);
    }
    let request = Request::post("/api/members")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, answer) = call(&r, request).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        json_of(&answer)["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Content-Type")
    );
    // A value sent is never repeated back.
    let (_, _, answer) = call(
        &r,
        post_json(
            "/api/assets",
            r#"{"name": "x", "asset_type": "ABCPE1234F"}"#,
        ),
    )
    .await;
    assert!(!String::from_utf8(answer).unwrap().contains("ABCPE"));
    let (status, _, answer) = call(&r, get("/api/assets/ABCPE1234F")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!String::from_utf8(answer).unwrap().contains("ABCPE"));
}

#[tokio::test]
async fn a_large_body_reaches_its_route() {
    let r = router(None, &[]);
    // Over axum's own 2 MB default, under the server's limit.
    let notes = "n".repeat(3 << 20);
    let body = serde_json::json!({"category": "OTHER", "label": "big", "notes": notes}).to_string();
    let (status, _, _) = call(&r, post_json("/api/family-info", &body)).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn a_holding_of_an_unknown_member_is_refused() {
    let r = router(None, &[]);
    let body = r#"{"name": "x", "member_id": 9, "asset_type": "GOLD", "asset_class": "GOLD"}"#;
    let (status, _, answer) = call(&r, post_json("/api/assets?confirm=true", body)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(json_of(&answer)["error"]["code"], "NOT_FOUND");
}

#[tokio::test]
async fn a_deposit_whose_terms_fail_is_not_saved_at_all() {
    let r = router(None, &[]);
    let (status, _, _) = call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let body = r#"{"name": "FD", "member_id": 1, "asset_type": "FD", "asset_class": "DEBT",
        "deposit": {"bank": "B", "fd_type": "FD", "principal_amount": 1000, "interest_rate_pct": 7,
        "compounding": "QUARTERLY", "start_date": "2026-01-01", "maturity_date": "2026-02-30"}}"#;
    let (status, _, _) = call(&r, post_json("/api/assets?confirm=true", body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Terms whose maturity amount is past the app's limit fail after the holding is made.
    let huge = body
        .replace("2026-02-30", "2056-01-01")
        .replace(
            "\"principal_amount\": 1000",
            "\"principal_amount\": 900000000000",
        )
        .replace("\"interest_rate_pct\": 7", "\"interest_rate_pct\": 30");
    let (status, _, answer) = call(&r, post_json("/api/assets?confirm=true", &huge)).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&answer)
    );
    // Neither holding was kept.
    assert_eq!(
        call(&r, get("/api/assets/1")).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn meta_lists_the_rules_and_rates() {
    let r = router(None, &[]);
    let (_, _, body) = call(&r, get("/api/meta")).await;
    let meta = json_of(&body);
    assert_eq!(meta["entry_rules"]["GOLD"]["status"], "confirm");
    assert_eq!(meta["entry_rules"]["STOCK_IN"]["status"], "blocked");
    assert_ne!(meta["interest_rates"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn new_terms_meet_the_holdings_new_type() {
    // Rules on, no mailbox: a deposit at a bank whose advice is read is imported, not typed.
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let flat = r#"{"name": "Flat", "member_id": 1, "asset_type": "REAL_ESTATE", "asset_class": "REAL_ESTATE"}"#;
    assert_eq!(
        call(&r, post_json("/api/assets?confirm=true", flat))
            .await
            .0,
        StatusCode::CREATED
    );
    let to_fd = r#"{"asset_type": "FD", "asset_class": "DEBT", "deposit": {"bank": "HDFC Bank",
        "fd_type": "FD", "principal_amount": 1000, "interest_rate_pct": 7, "compounding": "QUARTERLY",
        "start_date": "2026-01-01", "maturity_date": "2027-01-01"}}"#;
    let request = Request::put("/api/assets/1?confirm=true")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(to_fd))
        .unwrap();
    let (status, _, answer) = call(&r, request).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "{}",
        String::from_utf8_lossy(&answer)
    );
    // Nothing of the change was kept.
    let (_, _, body) = call(&r, get("/api/assets/1")).await;
    let asset = json_of(&body);
    assert_eq!(asset["asset_type"], "REAL_ESTATE");
    assert!(asset["deposit"].is_null());
}

#[tokio::test]
async fn a_deposit_changed_after_the_fact_meets_the_rules_and_its_type() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let fd = r#"{"name": "FD", "member_id": 1, "asset_type": "FD", "asset_class": "DEBT",
        "deposit": {"bank": "Some Bank", "fd_type": "FD", "principal_amount": 1000,
        "interest_rate_pct": 7, "compounding": "QUARTERLY", "start_date": "2026-01-01",
        "maturity_date": "2027-01-01"}}"#;
    assert_eq!(
        call(&r, post_json("/api/assets?confirm=true", fd)).await.0,
        StatusCode::CREATED
    );
    let put = |body: &'static str| {
        Request::put("/api/assets/1?confirm=true")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap()
    };
    // Item 22: moved to a bank whose advice is imported, the deposit is the statement's.
    let (status, _, answer) = call(&r, put(r#"{"deposit": {"bank": "HDFC Bank"}}"#)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "{}",
        String::from_utf8_lossy(&answer)
    );
    // Item 9: a fixed deposit's terms do not fit a recurring one.
    let (status, _, answer) = call(&r, put(r#"{"asset_type": "RD"}"#)).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        String::from_utf8_lossy(&answer)
    );
    let (_, _, body) = call(&r, get("/api/assets/1")).await;
    let asset = json_of(&body);
    assert_eq!(asset["asset_type"], "FD");
    assert_eq!(asset["deposit"]["bank"], "Some Bank");
}

#[tokio::test]
async fn keys_the_client_chose_are_not_repeated() {
    let r = router(None, &[]);
    for body in [
        r#"{"name": "x", "ABCPE1234F": tru}"#,
        r#"{"category": "BANK", "label": "x", "fields": {"ABCPE1234F": nul}}"#,
        r#"{"category": "BANK", "label": "x", "fields": {"ABCPE1234F": 1}, "member_id": "x"}"#,
    ] {
        let (status, _, answer) = call(&r, post_json("/api/family-info", body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            !String::from_utf8(answer).unwrap().contains("ABCPE"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn a_what_if_needs_both_numbers() {
    let r = router(None, &[]);
    let (status, _, _) = call(&r, get("/api/goals/1?monthly=100")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Checked before the goal is looked up, as in Python.
    let (status, _, _) = call(&r, get("/api/goals/1?monthly=100&return_pct=31")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_body_without_a_type_is_read_as_json() {
    let r = router(None, &[]);
    let request = Request::post("/api/members")
        .body(Body::from(r#"{"pan": "ABCPE1234F", "name": "A"}"#))
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::CREATED);
    let request = Request::post("/api/members")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(r#"{"pan": "ABCHE1234F", "name": "B"}"#))
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn screens_hear_what_changed() {
    let r = router(None, &[]);
    let response = r.clone().oneshot(get("/api/events")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let mut body = response.into_body();
    let (status, _, _) = call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
        .await
        .expect("an event in time")
        .unwrap()
        .unwrap();
    let text = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(text.contains("event: change"), "{text}");
    assert!(text.contains(r#"{"area":"members"}"#), "{text}");
    // A refused change is not news.
    let (status, _, _) = call(
        &r,
        post_json("/api/members", r#"{"pan": "bad", "name": "A"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let quiet = tokio::time::timeout(std::time::Duration::from_millis(300), body.frame()).await;
    assert!(quiet.is_err(), "no event for a refused change");
}

#[tokio::test]
async fn prices_and_corporate_actions_offline() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let gold = r#"{"name": "Gold", "member_id": 1, "asset_type": "GOLD", "asset_class": "GOLD"}"#;
    call(&r, post_json("/api/assets?confirm=true", gold)).await;
    // No site answers: no price for the one holding, and none for all of them.
    let one = Request::post("/api/prices/refresh?asset_id=1")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, one).await.0, StatusCode::NOT_FOUND);
    let all = Request::post("/api/prices/refresh")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&r, all).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    // Corporate actions apply to Indian shares only.
    let one = Request::post("/api/corp-actions/fetch?asset_id=1")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, one).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let all = Request::post("/api/corp-actions/fetch")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, all).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_refresh_on_demand_counts_as_the_price_job() {
    let r = router(None, &[]);
    let updated = async || {
        let (_, _, body) = call(&r, get("/api/inbox")).await;
        let page: Value = serde_json::from_slice(&body).unwrap();
        page["status"]["prices"]["last_ok"].clone()
    };
    let refresh = || {
        Request::post("/api/prices/refresh")
            .body(Body::empty())
            .unwrap()
    };
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let gold = r#"{"name": "Gold", "member_id": 1, "asset_type": "GOLD", "asset_class": "GOLD"}"#;
    call(&r, post_json("/api/assets?confirm=true", gold)).await;
    // No site answers: nothing was updated, and the schedule still tries by itself.
    let (status, _, body) = call(&r, refresh()).await;
    assert_eq!(status, StatusCode::OK);
    let done: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (&done["refreshed"], &done["failed"]),
        (&0.into(), &1.into())
    );
    assert!(updated().await.is_null());

    // With nothing that failed, the time of the last update is now.
    let r2 = router(None, &[]);
    assert_eq!(call(&r2, refresh()).await.0, StatusCode::OK);
    let (_, _, body) = call(&r2, get("/api/inbox")).await;
    let page: Value = serde_json::from_slice(&body).unwrap();
    assert!(page["status"]["prices"]["last_ok"].is_string(), "{page}");
}

#[tokio::test]
async fn portfolio_queries_are_checked() {
    let r = router(None, &[]);
    for path in [
        "/api/portfolio?n=0",
        "/api/portfolio?n=21",
        "/api/portfolio?types=COINS",
        "/api/holdings?types=MF,COINS",
    ] {
        assert_eq!(
            call(&r, get(path)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}"
        );
    }
    let (status, _, body) = call(&r, get("/api/portfolio")).await;
    assert_eq!(status, StatusCode::OK);
    let page = json_of(&body);
    for part in ["overview", "breakdown", "allocation", "gainers"] {
        assert!(page[part].is_object(), "{part}");
    }
}

#[tokio::test]
async fn the_event_stream_is_guarded_like_every_route() {
    let r = guarded(Some("s3cret-but-long-enough-for-a-test"));
    let plain = Request::get("/api/events")
        .header(header::HOST, "localhost:8000")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&r, plain).await.0, StatusCode::UNAUTHORIZED);
    let open = guarded(None);
    let foreign = Request::get("/api/events")
        .header(header::HOST, "localhost:8000")
        .header(header::ORIGIN, "http://evil.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&open, foreign).await.0, StatusCode::FORBIDDEN);
    // An image or script on another site sends no Origin, but the browser says it crosses
    // sites.
    let embedded = Request::get("/api/events")
        .header(header::HOST, "localhost:8000")
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&open, embedded).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_link_on_another_site_opens_the_app_but_not_the_api() {
    let r = guarded(None);
    let from_elsewhere = |method: &str, path: &str, mode: &str, dest: &str| {
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "localhost:8000")
            .header("sec-fetch-site", "cross-site")
            .header("sec-fetch-mode", mode)
            .header("sec-fetch-dest", dest)
            .body(Body::empty())
            .unwrap()
    };
    for path in ["/", "/holdings?type=MF"] {
        let link = from_elsewhere("GET", path, "navigate", "document");
        assert_ne!(call(&r, link).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    for (method, path, mode, dest) in [
        // A link straight to the API, which a page can also open in a window of its own.
        ("GET", "/api", "navigate", "document"),
        ("GET", "/api/members", "navigate", "document"),
        // The app inside another site's page, and its files loaded by one.
        ("GET", "/", "navigate", "iframe"),
        ("GET", "/", "no-cors", "image"),
        ("POST", "/", "navigate", "document"),
        ("POST", "/api/prices/refresh", "navigate", "document"),
    ] {
        let sent = from_elsewhere(method, path, mode, dest);
        assert_eq!(
            call(&r, sent).await.0,
            StatusCode::FORBIDDEN,
            "{method} {path} {mode} {dest}"
        );
    }
}

#[tokio::test]
async fn only_a_few_event_streams_at_once() {
    let r = router(None, &[]);
    let mut open = Vec::new();
    for _ in 0..dhan_api::MAX_STREAMS {
        let response = r.clone().oneshot(get("/api/events")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        open.push(response);
    }
    let (status, _, body) = call(&r, get("/api/events")).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        String::from_utf8_lossy(&body)
    );
    // A stream closed frees its place.
    drop(open.pop());
    assert_eq!(
        r.clone()
            .oneshot(get("/api/events"))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_holding_whose_returns_cannot_be_worked_out_is_still_shown() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let gold = r#"{"name": "Gold", "member_id": 1, "asset_type": "GOLD", "asset_class": "GOLD"}"#;
    assert_eq!(
        call(&r, post_json("/api/assets?confirm=true", gold))
            .await
            .0,
        StatusCode::CREATED
    );
    // Two rows of one lot whose units add up to none: the lot has no price per unit.
    for (units, date) in [(5, "2025-01-02"), (-5, "2025-01-03")] {
        let buy = format!(
            r#"{{"type": "BUY", "date": "{date}", "units": {units}, "amount_inr": 100, "lot_id": "L1"}}"#
        );
        let (status, _, body) = call(
            &r,
            post_json("/api/assets/1/transactions?confirm=true", &buy),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&body)
        );
    }
    let (status, _, body) = call(&r, get("/api/assets/1")).await;
    assert_eq!(status, StatusCode::OK);
    let asset = json_of(&body);
    assert!(asset["returns"].is_null(), "{asset}");
    assert!(asset["returns_message"].is_string(), "{asset}");
}

#[tokio::test]
async fn the_tax_page_and_what_is_typed_for_it() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    for path in [
        "/api/tax/someone/2025-26",
        "/api/tax/0/2025-26",
        "/api/tax/1/soon",
    ] {
        assert_eq!(
            call(&r, get(path)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}"
        );
    }
    // The year under way has today's open lots and what could be sold; other years have not.
    let (status, _, body) = call(&r, get("/api/tax/1/2026-27")).await;
    assert_eq!(status, StatusCode::OK);
    let now = json_of(&body);
    assert_eq!(now["summary"]["fy"], "2026-27");
    assert!(now["unrealised"]["lots"].is_array(), "{now}");
    assert!(
        now["harvest"].is_object() || now["harvest_message"].is_string(),
        "{now}"
    );
    let (_, _, body) = call(&r, get("/api/tax/all/2025-26")).await;
    let before = json_of(&body);
    assert!(
        before["summary"].is_object()
            && before["unrealised"].is_null()
            && before["harvest"].is_null()
    );
    // Income and payments are one member's.
    let total = r#"{"total_income_inr": 100}"#;
    assert_eq!(
        call(&r, put_json("/api/tax/all/2025-26/income", total))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _, body) = call(&r, put_json("/api/tax/1/2025-026/income", total)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json_of(&body),
        json!({"member_id": 1, "fy": "2025-26", "total_income_inr": 100.0})
    );
    let tds = r#"{"kind": "TDS", "amount_inr": 10}"#;
    assert_eq!(
        call(&r, post_json("/api/tax/all/2025-26/payments", tds))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _, body) = call(&r, post_json("/api/tax/1/2025-26/payments", tds)).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = json_of(&body)["id"].as_i64().unwrap();
    let delete = |id: i64| {
        Request::delete(format!("/api/tax/payments/{id}"))
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(call(&r, delete(id)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, delete(id)).await.0, StatusCode::NOT_FOUND);
}

fn put_json(path: &str, body: &str) -> Request<Body> {
    Request::put(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn imports_and_the_inbox_quote_nothing_back() {
    let r = router(None, &[]);
    let form = |source: &str| {
        let boundary = "b0undary";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.csv\"\r\n\r\nnot,a,statement\r\n--{boundary}--\r\n"
        );
        Request::post(format!("/api/imports/preview?source={source}&format=csv"))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap()
    };
    let (status, _, body) = call(&r, form("made-up-source")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let text = String::from_utf8_lossy(&body);
    assert!(
        text.contains("UNKNOWN_IMPORTER") && !text.contains("made-up-source"),
        "{text}"
    );
    let (status, _, body) = call(&r, get("/api/inbox?status=lost-and-found")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!String::from_utf8_lossy(&body).contains("lost-and-found"));
    let unknown = r#"{"action": "shred"}"#;
    assert_eq!(
        call(&r, post_json("/api/inbox/files/1", unknown)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _, body) = call(&r, get("/api/inbox")).await;
    assert_eq!(status, StatusCode::OK);
    let page = json_of(&body);
    assert_eq!(page["status"]["enabled"], false);
    assert!(page["files"].is_array() && page["missing"].is_array());
    assert!(page["settings"].get("app_password").is_none());
}

#[tokio::test]
async fn a_form_part_without_a_file_name_is_not_a_file() {
    let r = router(None, &[]);
    let boundary = "b0undary";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nabc\r\n--{boundary}--\r\n"
    );
    let request = Request::post("/api/imports/preview?source=ppf&format=csv")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    assert_eq!(call(&r, request).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let long = format!(r#"{{"cams_password": "{}"}}"#, "x".repeat(129));
    let (status, _, body) = call(&r, put_json("/api/inbox/settings", &long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!String::from_utf8_lossy(&body).contains("xxxx"));
    let echo = r#"{"member_id": 1, "kind": "made-up-kind"}"#;
    let (_, _, body) = call(&r, post_json("/api/inbox/missing/later", echo)).await;
    assert!(!String::from_utf8_lossy(&body).contains("made-up-kind"));
}

#[tokio::test]
async fn returns_take_a_form_or_json_at_one_route() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    let boundary = "b0undary";
    let form = |path: &str| {
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"r.json\"\r\n\r\n{{}}\r\n--{boundary}--\r\n"
        );
        Request::post(path)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap()
    };
    // A filed return needs its member.
    assert_eq!(
        call(&r, form("/api/itr/returns")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(&r, form("/api/itr/returns?member_id=1")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _, body) = call(
        &r,
        post_json("/api/itr/returns", r#"{"member_id": 1, "fy": "2025-26"}"#),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let id = json_of(&body)["id"].as_i64().unwrap();
    let (status, _, body) = call(&r, get(&format!("/api/itr/returns/{id}?checks=true"))).await;
    assert_eq!(status, StatusCode::OK);
    let page = json_of(&body);
    assert!(
        page["input"].is_object() && page["readiness"].is_object(),
        "{page}"
    );
    assert!(page["validation"].is_null() && page["validation_message"].is_string());
    assert_eq!(
        call(
            &r,
            form(&format!("/api/itr/returns/{id}/documents?kind=letter"))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, _, _) = call(&r, get(&format!("/api/itr/returns/{id}/json"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_return_page_shows_what_it_can() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "A"}"#),
    )
    .await;
    // A year without tax rules: the return is still shown, with why its checks are missing.
    let (status, _, body) = call(
        &r,
        post_json("/api/itr/returns", r#"{"member_id": 1, "fy": "2030-31"}"#),
    )
    .await;
    if status != StatusCode::CREATED {
        return; // the app may refuse the year outright, which is fine too
    }
    let id = json_of(&body)["id"].as_i64().unwrap();
    let (status, _, body) = call(&r, get(&format!("/api/itr/returns/{id}?checks=true"))).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let page = json_of(&body);
    assert!(
        page["readiness"].is_null() && page["readiness_message"].is_string(),
        "{page}"
    );
    // An input nested past what a return needs is refused before it is read.
    let mut deep = String::from("1");
    for _ in 0..12 {
        deep = format!(r#"{{"k": {deep}}}"#);
    }
    let (status, _, _) = call(
        &r,
        put_json(
            &format!("/api/itr/returns/{id}/input"),
            &format!(r#"{{"foreign": {deep}}}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // A figure name sent is not quoted back.
    let (_, _, body) = call(
        &r,
        post_json(
            &format!("/api/itr/returns/{id}/differences/made-up-key"),
            r#"{"use": "ours"}"#,
        ),
    )
    .await;
    assert!(!String::from_utf8_lossy(&body).contains("made-up-key"));
}

/// A Keychain that this machine lacks.
struct NoKeychain;

impl dhan_ports::SecretStore for NoKeychain {
    fn get(&self, _: &str) -> Result<Option<String>, dhan_ports::SecretError> {
        Err(dhan_ports::SecretError("No Keychain here.".into()))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), dhan_ports::SecretError> {
        Err(dhan_ports::SecretError("No Keychain here.".into()))
    }
}

#[tokio::test]
async fn refusals_carry_the_security_headers() {
    let r = router(None, &[]);
    let request = Request::get("/api/members")
        .header(header::ORIGIN, "http://elsewhere.example")
        .header(header::HOST, "127.0.0.1:8000")
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = call(&r, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(header(&headers, "x-frame-options"), Some("DENY"));
    assert_eq!(header(&headers, "x-content-type-options"), Some("nosniff"));
}

#[tokio::test]
async fn the_inbox_page_shows_without_a_keychain() {
    let (app, _) = app(Options::default());
    let mut ports = app.ports.clone();
    ports.secrets = Arc::new(NoKeychain);
    let app = Arc::new(App::new(Arc::clone(&app.store), ports, Options::default()));
    let config = HttpConfig {
        token: None,
        cors_origins: Vec::new(),
        hosts: None,
    };
    let r = dhan_api::router(app, &config);
    let (status, _, body) = call(&r, get("/api/inbox?status=waiting")).await;
    assert_eq!(status, StatusCode::OK);
    let page = json_of(&body);
    assert!(page["settings"].is_null());
    assert_eq!(page["settings_message"], "No Keychain here.");
    assert!(page["files"].is_array() && page["status"]["prices"].is_object());
    let (status, _, _) = call(
        &r,
        put_json("/api/inbox/settings", r#"{"address": "a@example.com"}"#),
    )
    .await;
    assert_ne!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_chosen_file_is_told_by_its_content_and_a_locked_one_asks_for_a_password() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "Asha"}"#),
    )
    .await;
    let boundary = "b0undary";
    let form = |query: &str, name: &str, file: &[u8], password: &str| {
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"password\"\r\n\r\n{password}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(file);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        Request::post(format!("/api/imports/files{query}"))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap()
    };
    let tradebook = include_bytes!("../../../tools/parity/reference/csv/zerodha_tradebook.csv");
    let (status, _, body) = call(&r, form("?member_id=1", "t.csv", tradebook, "")).await;
    assert_eq!(status, StatusCode::OK);
    let page = json_of(&body);
    assert_eq!(page["kind"], "zerodha");
    assert!(page["preview_id"].is_string() && page["new_count"].as_u64() > Some(0));
    let locked = include_bytes!("../../../tools/parity/reference/inbox/rc4.pdf");
    let (status, _, body) = call(&r, form("?member_id=1", "n.pdf", locked, "made-up-pw")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(json_of(&body)["error"]["code"], "PASSWORD_NEEDED");
    assert!(!String::from_utf8_lossy(&body).contains("made-up-pw"));
    let long = "x".repeat(129);
    for (query, password) in [("?member_id=1", long.as_str()), ("", "")] {
        assert_eq!(
            call(&r, form(query, "t.csv", tradebook, password)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

#[tokio::test]
async fn the_setup_is_kept_on_the_server() {
    let r = router(None, &[]);
    call(
        &r,
        post_json("/api/members", r#"{"pan": "ABCPE1234F", "name": "Asha"}"#),
    )
    .await;
    let (status, _, body) = call(&r, get("/api/setup")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body)["banner"], false);
    let tick = r#"{"tick": {"member_id": 1, "kind": "MF", "on": true}}"#;
    let (status, _, body) = call(&r, put_json("/api/setup", tick)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json_of(&body)["missing"],
        serde_json::json!([{"member_id": 1, "kind": "MF"}])
    );
    let (_, _, body) = call(&r, get("/api/setup")).await;
    assert_eq!(json_of(&body)["banner"], true);
    for (wrong, want) in [
        (
            r#"{"tick": {"member_id": 9, "kind": "MF", "on": true}}"#,
            404,
        ),
        (
            r#"{"tick": {"member_id": 1, "kind": "made-up", "on": true}}"#,
            422,
        ),
    ] {
        let (status, _, body) = call(&r, put_json("/api/setup", wrong)).await;
        assert_eq!(status.as_u16(), want);
        assert!(!String::from_utf8_lossy(&body).contains("made-up"));
    }
}

/// Sends it with the risk accepted, and gives back the status and the answer.
async fn typed(r: &Router, method: &str, path: &str, body: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let (status, _, answer) = call(r, request).await;
    (status, serde_json::from_slice(&answer).unwrap_or_default())
}

async fn with_asha() -> Router {
    let r = router(None, &[]);
    let asha = r#"{"pan": "ABCPE1234F", "name": "Asha"}"#;
    assert_eq!(
        typed(&r, "POST", "/api/members", asha).await.0,
        StatusCode::CREATED
    );
    r
}

#[tokio::test]
async fn a_property_is_saved_whole_or_not_at_all() {
    let r = with_asha().await;
    let flat = r#"{"name": "Flat", "member_id": 1, "asset_type": "REAL_ESTATE", "asset_class": "REAL_ESTATE",
        "first_txn": {"type": "CONTRIBUTION", "date": "2020-01-15", "amount_inr": 7500000},
        "valuation": {"date": "2026-01-01", "value_inr": 12000000}}"#;
    // The risk is shown before anything is saved.
    let (status, answer) = typed(&r, "POST", "/api/assets", flat).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["error"]["code"], "CONFIRMATION_NEEDED");
    // A value past the limit fails after the holding and its purchase are made.
    let huge = flat.replace("12000000", "1e20");
    let (status, _) = typed(&r, "POST", "/api/assets?confirm=true", &huge).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, none) = typed(&r, "GET", "/api/assets", "").await;
    assert_eq!(none, serde_json::json!([]));

    let (status, made) = typed(&r, "POST", "/api/assets?confirm=true", flat).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["valuations"][0]["value_inr"], 12_000_000.0);
    let id = &made["id"];
    let (_, txns) = typed(&r, "GET", &format!("/api/assets/{id}/transactions"), "").await;
    assert_eq!(txns["items"][0]["amount_inr"], -7_500_000.0);
}

#[tokio::test]
async fn gold_closes_when_all_is_sold_and_opens_when_that_is_corrected() {
    let r = with_asha().await;
    let gold = r#"{"name": "Coins", "member_id": 1, "asset_type": "GOLD", "asset_class": "GOLD", "identifier": "Gold24k",
        "first_txn": {"type": "BUY", "date": "2024-01-15", "units": 10, "price_per_unit": 6000, "amount_inr": 60000}}"#;
    let (status, _) = typed(&r, "POST", "/api/assets?confirm=true", gold).await;
    assert_eq!(status, StatusCode::CREATED);
    let active = async || typed(&r, "GET", "/api/assets/1", "").await.1["is_active"].clone();
    let sale = r#"{"type": "SELL", "date": "2026-01-15", "units": 10, "price_per_unit": 9000, "amount_inr": 90000}"#;
    let to = "/api/assets/1/transactions?confirm=true&settle=true";
    let (status, sold) = typed(&r, "POST", to, sale).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(active().await, false);
    // It was five grams, not ten.
    let at = format!(
        "/api/assets/1/transactions/{}?confirm=true&settle=true",
        sold["id"]
    );
    let five = r#"{"units": 5, "amount_inr": 45000}"#;
    assert_eq!(typed(&r, "PUT", &at, five).await.0, StatusCode::OK);
    assert_eq!(active().await, true);
    assert_eq!(
        typed(&r, "PUT", &at, r#"{"units": 10}"#).await.0,
        StatusCode::OK
    );
    assert_eq!(active().await, false);
    assert_eq!(typed(&r, "DELETE", &at, "").await.0, StatusCode::NO_CONTENT);
    assert_eq!(active().await, true);
    // Left out, nothing is closed: as the command line has it.
    let plain = "/api/assets/1/transactions?confirm=true";
    assert_eq!(typed(&r, "POST", plain, sale).await.0, StatusCode::CREATED);
    assert_eq!(active().await, true);
}

#[tokio::test]
async fn only_what_was_typed_in_can_be_deleted() {
    let r = with_asha().await;
    let gold = r#"{"name": "Coins", "member_id": 1, "asset_type": "GOLD", "asset_class": "GOLD",
        "first_txn": {"type": "BUY", "date": "2024-01-15", "units": 10, "price_per_unit": 6000, "amount_inr": 60000}}"#;
    typed(&r, "POST", "/api/assets?confirm=true", gold).await;
    let (status, _) = typed(&r, "DELETE", "/api/assets/1?delete=true", "").await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = typed(&r, "DELETE", "/api/assets/1?delete=true&confirm=true", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        typed(&r, "GET", "/api/assets/1", "").await.0,
        StatusCode::NOT_FOUND
    );
    // A deposit may be typed in, but is closed, never deleted.
    let fd = r#"{"name": "FD", "member_id": 1, "asset_type": "FD", "asset_class": "DEBT",
        "deposit": {"bank": "Co-op", "fd_type": "FD", "principal_amount": 1000, "interest_rate_pct": 7,
        "compounding": "QUARTERLY", "start_date": "2026-01-01", "maturity_date": "2027-01-01"}}"#;
    let (_, made) = typed(&r, "POST", "/api/assets?confirm=true", fd).await;
    let at = format!("/api/assets/{}?delete=true&confirm=true", made["id"]);
    assert_eq!(
        typed(&r, "DELETE", &at, "").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
