//! Google Drive: the sign-in (OAuth for an installed app, with PKCE, the browser sent back to
//! this computer) and the copies of the database uploaded there, as Python's `backup.py`.
//! The lasting sign-in is kept in the Keychain, never in a file or the database.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use dhan_ports::{
    Clock, Offsite, OffsiteCopy, OffsiteError, OffsitePlace, OffsiteStatus, SecretStore,
};
use jiff::tz::TimeZone;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The Keychain entry that keeps the sign-in; empty once Google has withdrawn it.
pub const DRIVE_SIGN_IN: &str = "google-drive-refresh-token";
/// The Keychain entry naming the Google account signed in.
const DRIVE_ACCOUNT: &str = "google-drive-account";
/// Files this app makes, and nothing else in the Drive.
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// How long a sign-in started may take.
const SIGN_IN_FOR: Duration = Duration::from_secs(600);
/// Sign-ins under way at once; the oldest is dropped.
const MAX_PENDING: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(300);
/// The largest answer read from Google.
const MAX_ANSWER: u64 = 1024 * 1024;
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// Python's folder, so the copies stay where they were.
pub const DEFAULT_FOLDER: &str = "dhanboard-backup";

/// The app's Google client (`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`) and the folder.
#[derive(Clone)]
pub struct GoogleSettings {
    pub client_id: String,
    /// Google treats an installed app's secret as not confidential; it is kept out of logs all
    /// the same.
    pub client_secret: String,
    pub folder: String,
}

impl std::fmt::Debug for GoogleSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleSettings")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

/// Where Google answers; tests give their own.
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub files: String,
    pub upload: String,
    pub about: String,
}

impl Endpoints {
    pub fn google() -> Endpoints {
        Endpoints {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            files: "https://www.googleapis.com/drive/v3/files".into(),
            upload: "https://www.googleapis.com/upload/drive/v3/files".into(),
            about: "https://www.googleapis.com/drive/v3/about".into(),
        }
    }

    fn all_https(&self) -> bool {
        [
            &self.auth,
            &self.token,
            &self.files,
            &self.upload,
            &self.about,
        ]
        .iter()
        .all(|u| u.starts_with("https://"))
    }
}

/// The database as one file's bytes; `None` when it has no file.
pub type Snapshot = Arc<dyn Fn() -> Result<Option<Vec<u8>>, String> + Send + Sync>;

struct Pending {
    verifier: String,
    return_to: String,
    at: Instant,
}

/// Copies of the database in Google Drive.
pub struct GoogleDrive {
    settings: Option<GoogleSettings>,
    endpoints: Endpoints,
    secrets: Arc<dyn SecretStore>,
    snapshot: Snapshot,
    clock: Arc<dyn Clock>,
    agent: ureq::Agent,
    /// Sign-ins under way, by their `state`.
    pending: Mutex<HashMap<String, Pending>>,
    /// The short-lived access token and when it stops working.
    access: Mutex<Option<(String, Instant)>>,
}

impl std::fmt::Debug for GoogleDrive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleDrive")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl GoogleDrive {
    /// `settings` is `None` where `GOOGLE_CLIENT_ID` or `GOOGLE_CLIENT_SECRET` is not set.
    pub fn new(
        settings: Option<GoogleSettings>,
        secrets: Arc<dyn SecretStore>,
        snapshot: Snapshot,
        clock: Arc<dyn Clock>,
    ) -> GoogleDrive {
        GoogleDrive::with_endpoints(settings, secrets, snapshot, clock, Endpoints::google())
    }

    pub fn with_endpoints(
        settings: Option<GoogleSettings>,
        secrets: Arc<dyn SecretStore>,
        snapshot: Snapshot,
        clock: Arc<dyn Clock>,
        endpoints: Endpoints,
    ) -> GoogleDrive {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .https_only(endpoints.all_https())
            .max_redirects(0)
            .timeout_global(Some(TIMEOUT))
            .proxy(ureq::Proxy::try_from_env())
            .build();
        GoogleDrive {
            settings,
            endpoints,
            secrets,
            snapshot,
            clock,
            agent: ureq::Agent::new_with_config(config),
            pending: Mutex::new(HashMap::new()),
            access: Mutex::new(None),
        }
    }

    fn folder(&self) -> String {
        self.settings
            .as_ref()
            .map_or_else(|| DEFAULT_FOLDER.to_owned(), |s| s.folder.clone())
    }

    fn settings(&self) -> Result<&GoogleSettings, OffsiteError> {
        self.settings
            .as_ref()
            .ok_or_else(|| OffsiteError::NotSetUp(not_set_up()))
    }

    /// An access token: the one held while it lasts, or a new one from the kept sign-in.
    fn access_token(&self) -> Result<String, OffsiteError> {
        let mut held = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, until)) = held.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let s = self.settings()?;
        let refresh = self
            .kept(DRIVE_SIGN_IN)
            .map_err(|e| OffsiteError::NotSetUp(e.0))?
            .ok_or_else(|| OffsiteError::SignInNeeded(sign_in_needed()))?;
        let answer = self
            .token_call(&[
                ("client_id", s.client_id.as_str()),
                ("client_secret", s.client_secret.as_str()),
                ("refresh_token", refresh.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .map_err(|(_, error)| match error.as_str() {
                // The sign-in has expired or was withdrawn: forget it, as Python removed its
                // token file, so the next run asks for a new one.
                "invalid_grant" => {
                    // Unless a new sign-in has just replaced this one.
                    if self.kept(DRIVE_SIGN_IN).ok().flatten().as_deref() == Some(refresh.as_str())
                    {
                        let _ = self.secrets.set(DRIVE_SIGN_IN, "");
                        let _ = self.secrets.set(DRIVE_ACCOUNT, "");
                    }
                    OffsiteError::SignInNeeded(
                        "The Google sign-in has expired or was withdrawn. Run: dhan backup".into(),
                    )
                }
                "invalid_client" | "unauthorized_client" | "deleted_client" => OffsiteError::NotSetUp(format!(
                    "Google refused this app's client ({error}): check GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET in .env."
                )),
                _ => OffsiteError::Failed(format!("Google did not give a sign-in ({error}).")),
            })?;
        let (token, until) = access_of(&answer)?;
        *held = Some((token.clone(), until));
        Ok(token)
    }

    /// A form sent to Google's token address: its JSON, or the status and Google's error code.
    fn token_call(&self, form: &[(&str, &str)]) -> Result<Value, (u16, String)> {
        let body = form
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let request = ureq::http::Request::post(&self.endpoints.token)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body.into_bytes())
            .map_err(|_| (0, "bad request".to_owned()))?;
        let (status, answer) = self.run(request).map_err(|e| (0, e))?;
        if (200..300).contains(&status) {
            return Ok(answer);
        }
        let code = answer["error"].as_str().unwrap_or("no reason given");
        Err((status, code.to_owned()))
    }

    /// Calls Google; the status and the JSON answer (null when it is not JSON).
    fn run(&self, request: ureq::http::Request<Vec<u8>>) -> Result<(u16, Value), String> {
        let mut answer = self
            .agent
            .run(request)
            .map_err(|_| "Google did not answer.".to_owned())?;
        let status = answer.status().as_u16();
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER)
            .read_to_vec()
            .map_err(|_| "Google's answer could not be read.".to_owned())?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// A Drive call with the access token; its JSON. A refused token is renewed once.
    fn drive(&self, call: &Call<'_>) -> Result<Value, OffsiteError> {
        let mut tries = 0;
        let (status, answer) = loop {
            tries += 1;
            let token = self.access_token()?;
            let mut request = ureq::http::Request::builder()
                .method(call.method)
                .uri(&call.url)
                .header("Authorization", format!("Bearer {token}"));
            if let Some(kind) = &call.kind {
                request = request.header("Content-Type", kind);
            }
            let request = request
                .body(call.body.to_vec())
                .map_err(|_| OffsiteError::Failed("The Drive request could not be made.".into()))?;
            let (status, answer) = self.run(request).map_err(OffsiteError::Failed)?;
            if status == 401 {
                *self.access.lock().unwrap_or_else(PoisonError::into_inner) = None;
                if tries < 2 {
                    continue;
                }
            }
            break (status, answer);
        };
        match status {
            200..300 => Ok(answer),
            401 => Err(OffsiteError::SignInNeeded(
                "Google Drive refused the sign-in. Run: dhan backup".into(),
            )),
            _ => {
                let reason = answer["error"]["message"]
                    .as_str()
                    .unwrap_or("no reason given");
                Err(OffsiteError::Failed(format!(
                    "Google Drive refused the copy ({status}: {reason})."
                )))
            }
        }
    }

    /// The folder's ID, made when there is none.
    fn folder_id(&self, name: &str) -> Result<String, OffsiteError> {
        let quoted = name.replace('\\', "\\\\").replace('\'', "\\'");
        let query = format!("name='{quoted}' and mimeType='{FOLDER_MIME}' and trashed=false");
        let url = format!(
            "{}?q={}&spaces=drive&fields={}",
            self.endpoints.files,
            encode(&query),
            encode("files(id, name)")
        );
        let found = self.drive(&Call::new("GET", url))?;
        if let Some(id) = found["files"][0]["id"].as_str() {
            return Ok(id.to_owned());
        }
        let made = self.drive(&Call {
            kind: Some("application/json".into()),
            body: &serde_json::to_vec(&serde_json::json!({"name": name, "mimeType": FOLDER_MIME}))
                .unwrap_or_default(),
            ..Call::new("POST", format!("{}?fields=id", self.endpoints.files))
        })?;
        made["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| OffsiteError::Failed("Google Drive made no folder.".into()))
    }

    fn upload(&self, folder_id: &str, name: &str, bytes: &[u8]) -> Result<String, OffsiteError> {
        let boundary = format!("dhanboard-{}", random_hex());
        let meta = serde_json::json!({"name": name, "parents": [folder_id]});
        let mut body = Vec::with_capacity(bytes.len() + 512);
        let _ = write!(
            body,
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/gzip\r\n\r\n"
        );
        body.extend_from_slice(bytes);
        let _ = write!(body, "\r\n--{boundary}--\r\n");
        let made = self.drive(&Call {
            kind: Some(format!("multipart/related; boundary={boundary}")),
            body: &body,
            ..Call::new(
                "POST",
                format!(
                    "{}?uploadType=multipart&fields=id,size",
                    self.endpoints.upload
                ),
            )
        })?;
        // Drive gives the size as a string; a copy cut short is not a copy.
        if made["size"].as_str() != Some(bytes.len().to_string().as_str()) {
            return Err(OffsiteError::Failed(
                "Google Drive kept a copy of another size.".into(),
            ));
        }
        made["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| OffsiteError::Failed("Google Drive kept no file.".into()))
    }

    /// A kept secret; an empty one is none.
    fn kept(&self, name: &str) -> Result<Option<String>, dhan_ports::SecretError> {
        Ok(self.secrets.get(name)?.filter(|v| !v.is_empty()))
    }

    /// The Google account's address, asked of Drive; none when it does not say.
    fn account(&self) -> Option<String> {
        let about = self
            .drive(&Call::new(
                "GET",
                format!(
                    "{}?fields={}",
                    self.endpoints.about,
                    encode("user(emailAddress)")
                ),
            ))
            .ok()?;
        about["user"]["emailAddress"]
            .as_str()
            .filter(|a| a.len() <= 254 && !a.chars().any(char::is_control))
            .map(str::to_owned)
    }
}

impl Offsite for GoogleDrive {
    fn status(&self) -> OffsiteStatus {
        let folder = self.folder();
        if self.settings.is_none() {
            return OffsiteStatus {
                place: OffsitePlace::GoogleDrive,
                configured: false,
                signed_in: false,
                message: Some(not_set_up()),
                folder,
                account: None,
            };
        }
        let (signed_in, message) = match self.kept(DRIVE_SIGN_IN) {
            Ok(Some(_)) => (true, None),
            Ok(None) => (false, Some(sign_in_needed())),
            Err(e) => (false, Some(no_keychain(e))),
        };
        OffsiteStatus {
            place: OffsitePlace::GoogleDrive,
            configured: true,
            signed_in,
            message,
            folder,
            account: signed_in
                .then(|| self.kept(DRIVE_ACCOUNT).ok().flatten())
                .flatten(),
        }
    }

    fn sign_in_at(&self, return_to: &str) -> Result<String, OffsiteError> {
        let s = self.settings()?;
        // Nowhere to keep the sign-in: say so before the person signs in for nothing.
        self.secrets
            .get(DRIVE_SIGN_IN)
            .map_err(|e| OffsiteError::NotSetUp(no_keychain(e)))?;
        let state = random_hex();
        let verifier = random_hex();
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            pending.retain(|_, p| p.at.elapsed() < SIGN_IN_FOR);
            while pending.len() >= MAX_PENDING {
                let oldest = pending
                    .iter()
                    .min_by_key(|(_, p)| p.at)
                    .map(|(k, _)| k.clone());
                match oldest {
                    Some(k) => pending.remove(&k),
                    None => break,
                };
            }
            pending.insert(
                state.clone(),
                Pending {
                    verifier,
                    return_to: return_to.to_owned(),
                    at: Instant::now(),
                },
            );
        }
        let params = [
            ("client_id", s.client_id.as_str()),
            ("redirect_uri", return_to),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("state", state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ];
        let query: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{k}={}", encode(v)))
            .collect();
        Ok(format!("{}?{}", self.endpoints.auth, query.join("&")))
    }

    fn finish_sign_in(&self, state: &str, code: &str) -> Result<Option<String>, OffsiteError> {
        let s = self.settings()?;
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(state)
            .filter(|p| p.at.elapsed() < SIGN_IN_FOR)
            .ok_or_else(|| {
                OffsiteError::Failed(
                    "This sign-in is unknown or has expired. Start it again: dhan backup".into(),
                )
            })?;
        let answer = self
            .token_call(&[
                ("code", code),
                ("client_id", s.client_id.as_str()),
                ("client_secret", s.client_secret.as_str()),
                ("redirect_uri", pending.return_to.as_str()),
                ("grant_type", "authorization_code"),
                ("code_verifier", pending.verifier.as_str()),
            ])
            .map_err(|(_, error)| {
                OffsiteError::Failed(format!("Google refused the sign-in ({error})."))
            })?;
        let refresh = answer["refresh_token"].as_str().ok_or_else(|| {
            OffsiteError::Failed("Google gave no lasting sign-in. Try again.".into())
        })?;
        self.secrets
            .set(DRIVE_SIGN_IN, refresh)
            .map_err(|e| OffsiteError::NotSetUp(e.0))?;
        let (token, until) = access_of(&answer)?;
        *self.access.lock().unwrap_or_else(PoisonError::into_inner) = Some((token, until));
        let account = self.account();
        let _ = self
            .secrets
            .set(DRIVE_ACCOUNT, account.as_deref().unwrap_or(""));
        Ok(account)
    }

    fn back_up(&self, folder: Option<&str>) -> Result<OffsiteCopy, OffsiteError> {
        self.settings()?;
        let file = (self.snapshot)()
            .map_err(|e| OffsiteError::Failed(format!("The database could not be copied: {e}")))?
            .ok_or_else(|| {
                OffsiteError::Failed("A database kept in memory has no file to copy.".into())
            })?;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&file)
            .map_err(|e| OffsiteError::Failed(format!("The copy could not be compressed: {e}")))?;
        let packed = gz
            .finish()
            .map_err(|e| OffsiteError::Failed(format!("The copy could not be compressed: {e}")))?;
        let folder = folder
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map_or_else(|| self.folder(), str::to_owned);
        let folder_id = self.folder_id(&folder)?;
        let stamp = self
            .clock
            .now()
            .to_zoned_datetime(TimeZone::system())
            .strftime("%Y-%m-%dT%H-%M-%S")
            .to_string();
        let name = format!("dhanboard_backup_{stamp}.db.gz");
        let file_id = self.upload(&folder_id, &name, &packed)?;
        Ok(OffsiteCopy {
            place: OffsitePlace::GoogleDrive,
            name,
            folder,
            file_id,
        })
    }
}

fn not_set_up() -> String {
    "Google Drive backup is not set up: put GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET in .env (see the README).".into()
}

/// Why the sign-in cannot be kept: the Keychain's own reason on a Mac; elsewhere there is none.
fn no_keychain(e: dhan_ports::SecretError) -> String {
    if cfg!(target_os = "macos") {
        e.0
    } else {
        "Google Drive backup keeps its sign-in in the macOS Keychain, which this machine lacks."
            .into()
    }
}

fn sign_in_needed() -> String {
    "Sign in to Google Drive first. Run: dhan backup".into()
}

/// The access token of a token answer and when to stop using it (a minute early).
fn access_of(answer: &Value) -> Result<(String, Instant), OffsiteError> {
    let token = answer["access_token"]
        .as_str()
        .ok_or_else(|| OffsiteError::Failed("Google gave no access token.".into()))?;
    let lasts = answer["expires_in"]
        .as_u64()
        .unwrap_or(3600)
        .saturating_sub(60);
    Ok((
        token.to_owned(),
        Instant::now() + Duration::from_secs(lasts),
    ))
}

/// One call to Drive, made again when the token is renewed.
struct Call<'a> {
    method: &'static str,
    url: String,
    kind: Option<String>,
    body: &'a [u8],
}

impl Call<'_> {
    fn new(method: &'static str, url: String) -> Call<'static> {
        Call {
            method,
            url,
            kind: None,
            body: &[],
        }
    }
}

/// 244 random bits (two version 4 UUIDs) as hex: a sign-in's `state` and PKCE verifier.
fn random_hex() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Percent-encodes everything but the unreserved characters.
fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_stay_out_of_debug_output() {
        let s = GoogleSettings {
            client_id: "made-up-id".into(),
            client_secret: "made-up-secret".into(),
            folder: "f".into(),
        };
        assert!(!format!("{s:?}").contains("made-up-secret"));
    }

    #[test]
    fn random_values_are_long_and_differ() {
        let (a, b) = (random_hex(), random_hex());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
