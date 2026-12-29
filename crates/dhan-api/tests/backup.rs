//! The backup's routes and Google's return page, with a stand-in for Drive or a folder.
#![allow(clippy::unwrap_used)] // a test file

use std::sync::{Arc, Mutex};

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode, header};
use dhan_api::{App, BackupPlace, HttpConfig, Options, Ports};
use dhan_ports::{Offsite, OffsiteCopy, OffsiteError, OffsitePlace, OffsiteStatus};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// Drive as a list of what was asked of it.
#[derive(Default)]
struct Stand {
    place: OffsitePlace,
    signed_in: Mutex<bool>,
    asked: Mutex<Vec<String>>,
}

impl Offsite for Stand {
    fn status(&self) -> OffsiteStatus {
        OffsiteStatus {
            place: self.place,
            configured: true,
            signed_in: *self.signed_in.lock().unwrap(),
            message: None,
            folder: "made-up-folder".into(),
            account: None,
        }
    }
    fn sign_in_at(&self, return_to: &str) -> Result<String, OffsiteError> {
        if self.place == OffsitePlace::Folder {
            return Err(OffsiteError::NotSetUp("A folder needs no sign-in.".into()));
        }
        self.asked
            .lock()
            .unwrap()
            .push(format!("sign in, back to {return_to}"));
        Ok("https://accounts.example.com/auth?state=s1".into())
    }
    fn finish_sign_in(&self, state: &str, code: &str) -> Result<Option<String>, OffsiteError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("finish {state} {code}"));
        if state == "s1" {
            *self.signed_in.lock().unwrap() = true;
            Ok(Some("someone@example.com".into()))
        } else {
            Err(OffsiteError::Failed("Unknown <sign-in>.".into()))
        }
    }
    fn back_up(&self, folder: Option<&str>) -> Result<OffsiteCopy, OffsiteError> {
        if !*self.signed_in.lock().unwrap() {
            return Err(OffsiteError::SignInNeeded("Sign in first.".into()));
        }
        Ok(OffsiteCopy {
            place: self.place,
            name: "dhanboard_backup_x.db.gz".into(),
            folder: folder.unwrap_or("made-up-folder").into(),
            file_id: "file-1".into(),
        })
    }
}

fn router(stand: Option<Arc<Stand>>, token: Option<&str>) -> Router {
    router_from(stand, token, [127, 0, 0, 1])
}

/// The router, as reached from `peer`.
fn router_from(
    stand: Option<Arc<Stand>>,
    token: Option<&str>,
    peer: impl Into<std::net::IpAddr>,
) -> Router {
    router_with(stand, token, peer, Vec::new())
}

fn router_with(
    stand: Option<Arc<Stand>>,
    token: Option<&str>,
    peer: impl Into<std::net::IpAddr>,
    places: Vec<BackupPlace>,
) -> Router {
    let config = HttpConfig {
        token: token.map(str::to_owned),
        hosts: None,
        ..HttpConfig::default()
    };
    dhan_api::router(Arc::new(app_with(stand, places)), &config)
        .layer(MockConnectInfo(SocketAddr::new(peer.into(), 50_000)))
}

fn app_with(stand: Option<Arc<Stand>>, places: Vec<BackupPlace>) -> App<SqliteStore> {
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
    let mut app = App::new(store, ports, Options::default());
    if let Some(s) = stand {
        app = app.with_offsite(s);
    }
    app.with_backup_places(places)
}

async fn call(
    r: &Router,
    method: &str,
    uri: &str,
    host: &str,
    extra: &[(&str, &str)],
) -> (StatusCode, String) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, host);
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let res = r
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn a_server_without_drive_says_so() {
    let r = router(None, None);
    let (s, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json(&body)["configured"], false);
    assert_eq!(
        json(&body)["message"],
        "Backup is not set up on this server."
    );
    let (s, body) = call(&r, "POST", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(json(&body)["error"]["code"], "NOT_SET_UP");
}

#[tokio::test]
async fn a_backup_says_where_it_goes() {
    let folder = Arc::new(Stand {
        place: OffsitePlace::Folder,
        signed_in: Mutex::new(true),
        ..Stand::default()
    });
    let r = router(Some(folder), None);
    let (s, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json(&body)["place"], "folder");
    let (s, body) = call(&r, "POST", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(json(&body)["place"], "folder");
    // A folder has no sign-in, rather than one already kept.
    let (s, body) = call(&r, "POST", "/api/backup/sign-in", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(json(&body)["error"]["code"], "NOT_SET_UP");
    assert_eq!(
        json(&body)["error"]["message"],
        "A folder needs no sign-in."
    );
    let drive = Arc::new(Stand::default());
    let r = router(Some(drive), None);
    let (_, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(json(&body)["place"], "google_drive");
}

#[tokio::test]
async fn sign_in_then_back_up() {
    let stand = Arc::new(Stand::default());
    let r = router(Some(stand.clone()), None);
    let (s, body) = call(&r, "POST", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(
        (s, json(&body)["error"]["code"].clone()),
        (StatusCode::CONFLICT, "SIGN_IN_NEEDED".into())
    );
    // The browser comes back to the address the request came to, on this computer only.
    let (s, body) = call(&r, "POST", "/api/backup/sign-in", "127.0.0.1:8123", &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        json(&body)["url"],
        "https://accounts.example.com/auth?state=s1"
    );
    assert_eq!(
        stand.asked.lock().unwrap()[0],
        "sign in, back to http://127.0.0.1:8123/oauth/google"
    );
    let (s, body) = call(&r, "POST", "/api/backup/sign-in", "dhan.example.com", &[]).await;
    assert_eq!(
        (s, json(&body)["error"]["code"].clone()),
        (StatusCode::CONFLICT, "NOT_ON_THIS_COMPUTER".into())
    );
    // Google's return comes from its own site, with no Origin: the state proves it.
    let from_google = [("sec-fetch-site", "cross-site")];
    let (s, page) = call(
        &r,
        "GET",
        "/oauth/google?state=bad&code=c",
        "127.0.0.1:8123",
        &from_google,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("Unknown &lt;sign-in&gt;."), "{page}");
    let (s, page) = call(
        &r,
        "GET",
        "/oauth/google?error=access_denied",
        "127.0.0.1:8123",
        &from_google,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("Google did not give the sign-in."), "{page}");
    let (s, page) = call(
        &r,
        "GET",
        "/oauth/google?state=s1&code=made-up",
        "127.0.0.1:8123",
        &from_google,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert!(page.contains("Signed in to Google Drive"));
    assert!(
        page.contains("in the account someone@example.com"),
        "{page}"
    );
    // Signed in: another sign-in only when asked for.
    let (s, body) = call(&r, "POST", "/api/backup/sign-in", "127.0.0.1:8123", &[]).await;
    assert_eq!(
        (s, json(&body)["error"]["code"].clone()),
        (StatusCode::CONFLICT, "ALREADY_SIGNED_IN".into())
    );
    let (s, _) = call(
        &r,
        "POST",
        "/api/backup/sign-in?again=true",
        "127.0.0.1:8123",
        &[],
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(
        (s, json(&body)["signed_in"].clone()),
        (StatusCode::OK, true.into())
    );
    let (s, body) = call(
        &r,
        "POST",
        "/api/backup?folder=Other",
        "localhost:8000",
        &[],
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(json(&body)["folder"], "Other");
    assert_eq!(json(&body)["file_id"], "file-1");
    let (s, _) = call(
        &r,
        "POST",
        "/api/backup?folder=a%0Ab",
        "localhost:8000",
        &[],
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // Other cross-site requests are still refused.
    let (s, _) = call(&r, "GET", "/api/backup", "localhost:8000", &from_google).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_return_page_needs_no_token_but_the_api_does() {
    let stand = Arc::new(Stand::default());
    let r = router(Some(stand), Some("a-long-made-up-token-for-the-tests"));
    let (s, _) = call(&r, "POST", "/api/backup/sign-in", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, page) = call(
        &r,
        "GET",
        "/oauth/google?state=s1&code=c",
        "localhost:8000",
        &[],
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{page}");
}

#[tokio::test]
async fn another_computer_cannot_sign_in_whatever_its_host_says() {
    let stand = Arc::new(Stand::default());
    let r = router_from(Some(stand.clone()), None, [192, 168, 1, 20]);
    let (s, body) = call(&r, "POST", "/api/backup/sign-in", "localhost:8000", &[]).await;
    assert_eq!(
        (s, json(&body)["error"]["code"].clone()),
        (StatusCode::CONFLICT, "NOT_ON_THIS_COMPUTER".into())
    );
    let (s, page) = call(
        &r,
        "GET",
        "/oauth/google?state=s1&code=c",
        "localhost:8000",
        &[],
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        page.contains("on the computer the server runs on"),
        "{page}"
    );
    assert!(stand.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn this_computer_over_ipv6_is_this_computer() {
    let mapped: std::net::Ipv6Addr = "::ffff:127.0.0.1".parse().unwrap();
    for peer in [mapped, std::net::Ipv6Addr::LOCALHOST] {
        let r = router_from(Some(Arc::new(Stand::default())), None, peer);
        let (s, _) = call(&r, "POST", "/api/backup/sign-in", "localhost:8000", &[]).await;
        assert_eq!(s, StatusCode::OK, "{peer}");
    }
}

async fn choose(r: &Router, body: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("PUT")
        .uri("/api/backup/place")
        .header(header::HOST, "localhost:8000")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let res = r.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn a_place_is_chosen_by_its_key_never_by_a_path() {
    let folder = Arc::new(Stand {
        place: OffsitePlace::Folder,
        signed_in: Mutex::new(true),
        ..Stand::default()
    });
    let places = vec![BackupPlace {
        key: "documents",
        name: "Documents",
        offsite: folder,
    }];
    let drive = Some(Arc::new(Stand::default()));
    let r = router_with(drive.clone(), None, [127, 0, 0, 1], places);
    let (_, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    let before = json(&body);
    assert_eq!(before["place"], "google_drive");
    assert_eq!(before["places"][0]["key"], "documents");
    assert_eq!(before["places"][0]["folder"], "made-up-folder");
    assert!(before.get("chosen").is_none());

    for refused in ["/etc", "../documents", "", "dropbox"] {
        let (s, _) = choose(&r, &format!("{{\"place\":\"{refused}\"}}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{refused}");
    }
    let (_, body) = call(&r, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert!(json(&body).get("chosen").is_none());

    let (s, after) = choose(&r, r#"{"place":"documents"}"#).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (after["place"].as_str(), after["chosen"].as_str()),
        (Some("folder"), Some("documents"))
    );
    let (s, body) = call(&r, "POST", "/api/backup", "localhost:8000", &[]).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(json(&body)["place"], "folder");

    // The server's settings name the folder: nothing is offered, and nothing can be chosen.
    let fixed = router(drive, None);
    let (_, body) = call(&fixed, "GET", "/api/backup", "localhost:8000", &[]).await;
    assert!(json(&body).get("places").is_none());
    let (s, _) = choose(&fixed, r#"{"place":"documents"}"#).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[test]
fn the_schedule_backs_up_to_the_place_chosen() {
    let folder = Arc::new(Stand {
        place: OffsitePlace::Folder,
        signed_in: Mutex::new(true),
        ..Stand::default()
    });
    let places = vec![BackupPlace {
        key: "documents",
        name: "Documents",
        offsite: folder,
    }];
    // Google Drive is there, with no sign-in: nothing is backed up by itself yet.
    let app = Arc::new(app_with(Some(Arc::new(Stand::default())), places));
    assert!(app.scheduler().run("backup").is_err());
    app.choose_backup_place("documents").unwrap();
    assert_eq!(app.scheduler().run("backup").unwrap(), Ok(()));
}
