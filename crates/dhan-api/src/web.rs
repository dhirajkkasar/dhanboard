//! The web app, built into the binary from `web/dist`. A path that is not a file is the
//! app's own route, so it gets `index.html`.

use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct WebApp;

/// What the web app's pages may load: only their own files, and calls to this server.
/// Inline script never runs, so text that slipped into a page cannot act as code.
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// The web app's policy on its own files. The docs page keeps without it: Swagger UI runs
/// inline script.
fn guarded(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(POLICY),
    );
    response
}

/// On every answer of the server: no other site may frame a page of it (a framed docs page
/// could be clicked into sending a call), no file is read as another type, and no address
/// leaves in a Referer.
pub(crate) async fn never_framed(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, header::HeaderValue::from_static(value));
    }
    response
}

const NOT_BUILT: &str = "<!doctype html><title>Dhanboard</title><p>The web app is not built into this server yet. The API is at <a href=\"/docs\">/docs</a>.</p>";

pub(crate) async fn serve(method: Method, uri: Uri) -> Response {
    guarded(file(&method, &uri))
}

fn file(method: &Method, uri: &Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") || path == "api" {
        return crate::ApiError::not_found("Not Found").into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return crate::ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "METHOD_NOT_ALLOWED",
            "Method Not Allowed",
        )
        .into_response();
    }
    if let Some(file) = WebApp::get(path).filter(|_| !path.is_empty()) {
        // Built files carry their content's hash in their names, so they never change.
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return (
            [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_owned()),
                (header::CACHE_CONTROL, cache.to_owned()),
            ],
            file.data,
        )
            .into_response();
    }
    match WebApp::get("index.html") {
        Some(index) => ([(header::CACHE_CONTROL, "no-cache")], Html(index.data)).into_response(),
        None => (StatusCode::OK, Html(NOT_BUILT)).into_response(),
    }
}
