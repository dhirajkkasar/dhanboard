//! The server's API as the command line calls it: JSON in and out, files as forms, the token
//! in a header, and the server's own refusals passed on in its words.

use std::fmt;
use std::fmt::Write as _;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

/// Why a command stopped, worded for the person at the terminal.
#[derive(Debug)]
pub enum Stop {
    /// The server refused the call; `message` is its own explanation.
    Api {
        status: u16,
        code: String,
        message: String,
    },
    /// Anything else.
    Say(String),
}

impl Stop {
    pub fn say(message: impl Into<String>) -> Stop {
        Stop::Say(message.into())
    }

    /// The server's reason when it wants a risk seen and accepted before it saves.
    pub fn needs_confirmation(&self) -> Option<&str> {
        match self {
            Stop::Api {
                status: 409,
                code,
                message,
            } if code == "CONFIRMATION_NEEDED" => Some(message),
            _ => None,
        }
    }

    /// Whether the server refused because the record is already there.
    pub fn is_duplicate(&self) -> bool {
        matches!(self, Stop::Api { status: 409, code, .. } if code == "DUPLICATE")
    }
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stop::Api { message, .. } | Stop::Say(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Stop {}

/// Imports and returns can take a while on a large file.
const TIMEOUT: Duration = Duration::from_secs(300);
/// The largest answer read: a return file or a long list of holdings is far below it.
const MAX_ANSWER: u64 = 64 * 1024 * 1024;

/// A file sent as part of a form.
#[derive(Debug)]
pub struct FilePart<'a> {
    pub name: &'a str,
    pub content_type: &'a str,
    pub bytes: &'a [u8],
}

/// The Dhanboard server at `base`.
pub struct Client {
    base: String,
    token: Option<String>,
    agent: ureq::Agent,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("token", &self.token.as_ref().map(|_| "set"))
            .finish_non_exhaustive()
    }
}

impl Client {
    /// `token` is sent on every call when set, as the server's `API_TOKEN` asks.
    pub fn new(base: &str, token: Option<String>) -> Client {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .max_redirects(0)
            // A proxy from the environment would carry the token and passwords meant for this
            // computer to another one, in plain text.
            .proxy(None)
            .build();
        Client {
            base: base.trim().trim_end_matches('/').to_owned(),
            token: token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
            agent: ureq::Agent::new_with_config(config),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Whether what is sent stays on this computer or is encrypted on its way: the test
    /// before a password or the token is sent.
    pub fn private_line(&self) -> bool {
        let Ok(uri) = self.base.parse::<ureq::http::Uri>() else {
            return false;
        };
        if has_userinfo(&uri) {
            return false;
        }
        let host = uri
            .host()
            .unwrap_or("")
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        match uri.scheme_str() {
            Some("https") => true,
            Some("http") => matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1"),
            _ => false,
        }
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, Stop> {
        self.json("GET", path, query, None)
    }

    pub fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<T, Stop> {
        self.json("POST", path, query, body)
    }

    pub fn put<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T, Stop> {
        self.json("PUT", path, &[], Some(body))
    }

    pub fn delete(&self, path: &str, query: &[(&str, &str)]) -> Result<(), Stop> {
        self.send("DELETE", path, query, None, Vec::new()).map(drop)
    }

    /// A form with one file and some text fields.
    pub fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        file: &FilePart<'_>,
        fields: &[(&str, &str)],
    ) -> Result<T, Stop> {
        let (content_type, body) = form(file, fields);
        decode(&self.send("POST", path, query, Some(&content_type), body)?)
    }

    /// The bytes of a file the server makes.
    pub fn download(&self, path: &str) -> Result<Vec<u8>, Stop> {
        self.send("GET", path, &[], None, Vec::new())
    }

    fn json<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<T, Stop> {
        let (content_type, bytes) = match body {
            Some(v) => (
                Some("application/json".to_owned()),
                serde_json::to_vec(v)
                    .map_err(|_| Stop::say("The request could not be written."))?,
            ),
            None => (None, Vec::new()),
        };
        decode(&self.send(method, path, query, content_type.as_deref(), bytes)?)
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, Stop> {
        if self
            .base
            .parse::<ureq::http::Uri>()
            .is_ok_and(|u| has_userinfo(&u))
        {
            return Err(Stop::say(
                "DHANBOARD_API must not hold a user name or password.",
            ));
        }
        if self.token.is_some() && !self.private_line() {
            return Err(Stop::say(
                "API_TOKEN is sent only to this computer or over https, and DHANBOARD_API is neither.",
            ));
        }
        let mut url = format!("{}/api{path}", self.base);
        for (i, (key, value)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(&encode(key));
            url.push('=');
            url.push_str(&encode(value));
        }
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(&url)
            .header("Accept", "application/json");
        if let Some(t) = &self.token {
            request = request.header("Authorization", format!("Bearer {t}"));
        }
        if let Some(c) = content_type {
            request = request.header("Content-Type", c);
        }
        let request = request
            .body(body)
            .map_err(|_| Stop::say(format!("{} is not a server address.", self.base)))?;
        let mut answer = self.agent.run(request).map_err(|e| match e {
            ureq::Error::Timeout(_) => Stop::say(format!("{} did not answer in time.", self.base)),
            _ => Stop::say(format!(
                "Cannot connect to {}. Is the server running?",
                self.base
            )),
        })?;
        let status = answer.status().as_u16();
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER)
            .read_to_vec()
            .map_err(|_| Stop::say("The server's answer could not be read."))?;
        if (200..300).contains(&status) {
            return Ok(bytes);
        }
        Err(refusal(status, &bytes))
    }
}

/// `user:password@` before the host: refused, since the address is printed in messages.
fn has_userinfo(uri: &ureq::http::Uri) -> bool {
    uri.authority().is_some_and(|a| a.as_str().contains('@'))
}

/// The server's `{"error": {"code", "message"}}`, or a plain line where there is none.
fn refusal(status: u16, bytes: &[u8]) -> Stop {
    let error = serde_json::from_slice::<Value>(bytes).ok();
    let error = error.as_ref().and_then(|v| v.get("error"));
    let text = |key: &str| {
        error
            .and_then(|e| e.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Stop::Api {
        status,
        code: text("code").unwrap_or_default(),
        message: text("message").unwrap_or_else(|| match status {
            401 => "The server wants its API token: set API_TOKEN to the server's.".into(),
            _ => format!("The server refused the request ({status})."),
        }),
    }
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Stop> {
    let value: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(bytes)
            .map_err(|_| Stop::say("The server's answer is not what this command expects."))?
    };
    serde_json::from_value(value)
        .map_err(|_| Stop::say("The server's answer is not what this command expects."))
}

/// Percent-encodes everything but the unreserved characters.
fn encode(text: &str) -> String {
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

/// A `multipart/form-data` body.
fn form(file: &FilePart<'_>, fields: &[(&str, &str)]) -> (String, Vec<u8>) {
    let mut boundary = String::from("dhan-form-boundary-4b1d9c7e2f");
    while file
        .bytes
        .windows(boundary.len())
        .any(|w| w == boundary.as_bytes())
        || fields.iter().any(|(_, v)| v.contains(&boundary))
    {
        boundary.push('x');
    }
    // A name is written between quotes: quotes and line breaks in it would end the header.
    let name: String = file
        .name
        .chars()
        .map(|c| {
            if matches!(c, '"' | '\r' | '\n' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut body = Vec::with_capacity(file.bytes.len() + 512);
    for (key, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",
            file.content_type
        )
        .as_bytes(),
    );
    body.extend_from_slice(file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_go_only_to_this_computer_or_over_https() {
        let private = |base: &str| Client::new(base, None).private_line();
        assert!(private("http://localhost:8000"));
        assert!(private("http://127.0.0.1:8000/"));
        assert!(private("http://[::1]:8000"));
        assert!(private("https://dhan.example.com"));
        assert!(!private("http://192.0.2.10:8000"));
        assert!(!private("http://localhost.example.com"));
        assert!(!private("localhost:8000"));
        assert!(!private("http://localhost:x@example.com:8000"));
        assert!(!private("http://user@localhost:8000"));
    }

    #[test]
    fn the_token_goes_only_where_passwords_may() {
        let far = Client::new("http://192.0.2.1:8000", Some("made-up".into()));
        let e = far.get::<Value>("/members", &[]).unwrap_err().to_string();
        assert!(
            e.starts_with("API_TOKEN is sent only to this computer"),
            "{e}"
        );
        let odd = Client::new("http://u:p@localhost:8000", None);
        let e = odd.get::<Value>("/members", &[]).unwrap_err().to_string();
        assert_eq!(e, "DHANBOARD_API must not hold a user name or password.");
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("2025-26"), "2025-26");
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn a_file_name_cannot_break_the_form() {
        let file = FilePart {
            name: "a\"\r\nb.csv",
            content_type: "text/csv",
            bytes: b"x,y",
        };
        let (kind, body) = form(&file, &[("user_inputs", "{}")]);
        let body = String::from_utf8(body).unwrap();
        assert!(kind.starts_with("multipart/form-data; boundary="));
        assert!(body.contains("filename=\"a___b.csv\""));
        assert!(body.contains("name=\"user_inputs\"\r\n\r\n{}\r\n"));
    }

    #[test]
    fn the_servers_refusal_is_passed_on() {
        let stop = refusal(
            409,
            br#"{"error":{"code":"CONFIRMATION_NEEDED","message":"Risky."}}"#,
        );
        assert_eq!(stop.needs_confirmation(), Some("Risky."));
        assert_eq!(
            refusal(502, b"<html>").to_string(),
            "The server refused the request (502)."
        );
        assert!(refusal(401, b"").to_string().contains("API_TOKEN"));
    }
}
