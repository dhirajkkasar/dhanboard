//! The Google Drive backup against a stand-in for Google on this computer: the sign-in with
//! PKCE, the kept sign-in, the folder and the upload.
#![allow(clippy::unwrap_used)] // a test file

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use base64::Engine as _;
use dhan_adapters::{DRIVE_SIGN_IN, Endpoints, GoogleDrive, GoogleSettings};
use dhan_ports::{Clock, Offsite, OffsiteError, SecretError, SecretStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Memory(Mutex<HashMap<String, String>>);

impl SecretStore for Memory {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
}

struct NoKeychain;

impl SecretStore for NoKeychain {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError("No Keychain here.".into()))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError("No Keychain here.".into()))
    }
}

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> jiff::Timestamp {
        "2026-12-20T06:30:00Z".parse().unwrap()
    }
}

/// What the stand-in Google saw.
#[derive(Default)]
struct Google {
    challenge: String,
    folders: Vec<String>,
    uploads: Vec<(String, Vec<u8>)>,
    refreshes: usize,
    /// Access tokens Drive refuses from now on, as when Google ends them early.
    refused: Vec<String>,
    /// The client Google answers `invalid_client` for.
    bad_client: bool,
    /// Drive keeps only part of what is sent.
    cut_short: bool,
}

type Shared = Arc<Mutex<Google>>;

fn form(body: &[u8]) -> HashMap<String, String> {
    String::from_utf8_lossy(body)
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), decode(v)))
        .collect()
}

fn decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap(), 16).unwrap(),
            );
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

async fn token(State(g): State<Shared>, body: Bytes) -> (StatusCode, axum::Json<Value>) {
    let f = form(&body);
    let mut g = g.lock().unwrap();
    if g.bad_client {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"error": "invalid_client"})),
        );
    }
    match f["grant_type"].as_str() {
        "authorization_code" => {
            let verifier = &f["code_verifier"];
            let made = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(verifier.as_bytes()));
            if f["code"] != "made-up-code"
                || made != g.challenge
                || f["client_secret"] != "made-up-secret"
            {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(json!({"error": "invalid_grant"})),
                );
            }
            (
                StatusCode::OK,
                axum::Json(
                    json!({"access_token": "at-1", "expires_in": 3599, "refresh_token": "rt-1"}),
                ),
            )
        }
        "refresh_token" if f["refresh_token"] == "rt-1" => {
            g.refreshes += 1;
            (
                StatusCode::OK,
                axum::Json(
                    json!({"access_token": format!("at-r{}", g.refreshes), "expires_in": 3599}),
                ),
            )
        }
        _ => (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "invalid_grant"})),
        ),
    }
}

fn signed(g: &Shared, headers: &HeaderMap) -> bool {
    let refused = &g.lock().unwrap().refused;
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| t.starts_with("at-") && !refused.iter().any(|r| r == t))
}

async fn about(State(g): State<Shared>, headers: HeaderMap) -> (StatusCode, axum::Json<Value>) {
    if !signed(&g, &headers) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
    }
    (
        StatusCode::OK,
        axum::Json(json!({"user": {"emailAddress": "someone@example.com"}})),
    )
}

async fn files(
    State(g): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> (StatusCode, axum::Json<Value>) {
    if !signed(&g, &headers) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
    }
    let g = g.lock().unwrap();
    let wanted = q["q"].clone();
    let found: Vec<Value> = g
        .folders
        .iter()
        .enumerate()
        .filter(|(_, name)| wanted.starts_with(&format!("name='{}'", name.replace('\'', "\\'"))))
        .map(|(i, _)| json!({"id": format!("folder-{i}")}))
        .collect();
    (StatusCode::OK, axum::Json(json!({"files": found})))
}

async fn make_folder(
    State(g): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    if !signed(&g, &headers) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
    }
    let meta: Value = serde_json::from_slice(&body).unwrap();
    let mut g = g.lock().unwrap();
    g.folders.push(meta["name"].as_str().unwrap().to_owned());
    (
        StatusCode::OK,
        axum::Json(json!({"id": format!("folder-{}", g.folders.len() - 1)})),
    )
}

async fn upload(
    State(g): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    if !signed(&g, &headers) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
    }
    let kind = headers["content-type"].to_str().unwrap().to_owned();
    let boundary = kind.split("boundary=").nth(1).unwrap().to_owned();
    let text = body.to_vec();
    let parts: Vec<&[u8]> = split(&text, format!("--{boundary}").as_bytes());
    let meta_part = String::from_utf8_lossy(parts[1]);
    let meta: Value =
        serde_json::from_str(meta_part.split("\r\n\r\n").nth(1).unwrap().trim()).unwrap();
    let file_part = parts[2];
    let at = file_part.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let file = file_part[at..file_part.len() - 2].to_vec();
    let mut g = g.lock().unwrap();
    let size = if g.cut_short {
        file.len() - 1
    } else {
        file.len()
    };
    g.uploads.push((
        format!(
            "{}|{}",
            meta["name"].as_str().unwrap(),
            meta["parents"][0].as_str().unwrap()
        ),
        file,
    ));
    (
        StatusCode::OK,
        axum::Json(json!({"id": "file-1", "size": size.to_string()})),
    )
}

fn split<'a>(text: &'a [u8], by: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + by.len() <= text.len() {
        if &text[i..i + by.len()] == by {
            out.push(&text[start..i]);
            i += by.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&text[start..]);
    out
}

/// A stand-in Google on a free port.
fn google() -> (Shared, Endpoints) {
    let shared: Shared = Arc::default();
    let app = Router::new()
        .route("/auth", get(|| async { "" }))
        .route("/token", post(token))
        .route("/files", get(files).post(make_folder))
        .route("/upload", post(upload))
        .route("/about", get(about))
        .with_state(Arc::clone(&shared));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, app).await.unwrap();
            });
    });
    let endpoints = Endpoints {
        auth: format!("{base}/auth"),
        token: format!("{base}/token"),
        files: format!("{base}/files"),
        upload: format!("{base}/upload"),
        about: format!("{base}/about"),
    };
    (shared, endpoints)
}

fn settings() -> GoogleSettings {
    GoogleSettings {
        client_id: "made-up-id".into(),
        client_secret: "made-up-secret".into(),
        folder: "made-up folder's copies".into(),
    }
}

fn drive(secrets: Arc<dyn SecretStore>, endpoints: Endpoints) -> GoogleDrive {
    let snapshot: dhan_adapters::Snapshot =
        Arc::new(|| Ok(Some(b"SQLite format 3\0made-up".to_vec())));
    GoogleDrive::with_endpoints(
        Some(settings()),
        secrets,
        snapshot,
        Arc::new(Fixed),
        endpoints,
    )
}

fn param(url: &str, key: &str) -> String {
    let query = url.split_once('?').unwrap().1;
    decode(
        query
            .split('&')
            .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
            .unwrap(),
    )
}

#[test]
fn signs_in_keeps_the_sign_in_and_uploads_a_compressed_copy() {
    let (g, endpoints) = google();
    let secrets = Arc::new(Memory::default());
    let d = drive(secrets.clone(), endpoints);
    assert!(!d.status().signed_in);
    assert!(matches!(
        d.back_up(None),
        Err(OffsiteError::SignInNeeded(_))
    ));

    let url = d.sign_in_at("http://127.0.0.1:8000/oauth/google").unwrap();
    assert_eq!(
        param(&url, "redirect_uri"),
        "http://127.0.0.1:8000/oauth/google"
    );
    assert_eq!(param(&url, "code_challenge_method"), "S256");
    assert_eq!(
        param(&url, "scope"),
        "https://www.googleapis.com/auth/drive.file"
    );
    g.lock().unwrap().challenge = param(&url, "code_challenge");
    let state = param(&url, "state");
    // A wrong state is refused; the right one once only.
    assert!(d.finish_sign_in("made-up-state", "made-up-code").is_err());
    assert_eq!(
        d.finish_sign_in(&state, "made-up-code").unwrap().as_deref(),
        Some("someone@example.com")
    );
    assert!(d.finish_sign_in(&state, "made-up-code").is_err());
    assert_eq!(secrets.get(DRIVE_SIGN_IN).unwrap().as_deref(), Some("rt-1"));
    assert!(d.status().signed_in);
    assert_eq!(d.status().account.as_deref(), Some("someone@example.com"));

    let copy = d.back_up(None).unwrap();
    assert_eq!(copy.folder, "made-up folder's copies");
    assert_eq!(copy.file_id, "file-1");
    assert!(
        copy.name.starts_with("dhanboard_backup_2026-12-20T"),
        "{}",
        copy.name
    );
    let again = d.back_up(None).unwrap();
    assert_eq!(again.file_id, "file-1");
    let g = g.lock().unwrap();
    // The folder was made once and found the second time.
    assert_eq!(g.folders, ["made-up folder's copies"]);
    let (meta, packed) = &g.uploads[0];
    assert!(meta.ends_with("|folder-0"), "{meta}");
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(packed.as_slice())
        .read_to_end(&mut plain)
        .unwrap();
    assert_eq!(plain, b"SQLite format 3\0made-up");
}

#[test]
fn a_kept_sign_in_is_used_and_a_withdrawn_one_asks_for_another() {
    let (g, endpoints) = google();
    let secrets = Arc::new(Memory::default());
    secrets.set(DRIVE_SIGN_IN, "rt-1").unwrap();
    let d = drive(secrets.clone(), endpoints.clone());
    d.back_up(Some("Other")).unwrap();
    assert_eq!(g.lock().unwrap().refreshes, 1);
    // Google ends the access token early: it is renewed once and the copy goes through.
    let first = format!("at-r{}", g.lock().unwrap().refreshes);
    g.lock().unwrap().refused.push(first);
    d.back_up(None).unwrap();
    assert_eq!(g.lock().unwrap().refreshes, 2);
    // A withdrawn sign-in is forgotten, so the next run asks for another.
    secrets.set(DRIVE_SIGN_IN, "revoked").unwrap();
    let d = drive(secrets.clone(), endpoints);
    match d.back_up(None) {
        Err(OffsiteError::SignInNeeded(m)) => assert!(m.contains("dhan backup"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(secrets.get(DRIVE_SIGN_IN).unwrap().as_deref(), Some(""));
    assert!(!d.status().signed_in);
}

#[test]
fn a_copy_cut_short_is_not_a_copy() {
    let (g, endpoints) = google();
    g.lock().unwrap().cut_short = true;
    let secrets = Arc::new(Memory::default());
    secrets.set(DRIVE_SIGN_IN, "rt-1").unwrap();
    match drive(secrets, endpoints).back_up(None) {
        Err(OffsiteError::Failed(m)) => assert!(m.contains("another size"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_client_is_a_setting_to_fix_not_a_sign_in() {
    let (g, endpoints) = google();
    g.lock().unwrap().bad_client = true;
    let secrets = Arc::new(Memory::default());
    secrets.set(DRIVE_SIGN_IN, "rt-1").unwrap();
    let d = drive(secrets.clone(), endpoints);
    match d.back_up(None) {
        Err(OffsiteError::NotSetUp(m)) => assert!(m.contains("GOOGLE_CLIENT_SECRET"), "{m}"),
        other => panic!("{other:?}"),
    }
    // The sign-in is kept: it was not what Google refused.
    assert_eq!(secrets.get(DRIVE_SIGN_IN).unwrap().as_deref(), Some("rt-1"));
}

#[test]
fn without_settings_or_a_keychain_it_says_why() {
    let (_, endpoints) = google();
    let snapshot: dhan_adapters::Snapshot = Arc::new(|| Ok(None));
    let none = GoogleDrive::with_endpoints(
        None,
        Arc::new(Memory::default()),
        snapshot.clone(),
        Arc::new(Fixed),
        endpoints.clone(),
    );
    assert!(!none.status().configured);
    assert!(matches!(
        none.sign_in_at("http://127.0.0.1:8000/oauth/google"),
        Err(OffsiteError::NotSetUp(_))
    ));
    let no_keychain = GoogleDrive::with_endpoints(
        Some(settings()),
        Arc::new(NoKeychain),
        snapshot,
        Arc::new(Fixed),
        endpoints,
    );
    let why = no_keychain.status().message.unwrap();
    assert!(
        why == "No Keychain here." || why.contains("Keychain, which this machine lacks"),
        "{why}"
    );
    assert!(matches!(
        no_keychain.sign_in_at("http://127.0.0.1:8000/oauth/google"),
        Err(OffsiteError::NotSetUp(_))
    ));
}
