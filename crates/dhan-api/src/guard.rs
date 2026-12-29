//! Keeps other web pages away from a server on this computer. A page on another site can
//! point its own name at 127.0.0.1 (DNS rebinding), so requests naming another host are
//! refused; and with no token, a request a page from another origin sent is refused too,
//! since a form post needs no CORS approval.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::ApiError;

/// The host names a request may give, without the port; `None` takes any.
pub(crate) type Hosts = Option<Arc<[String]>>;

/// The name in a `Host` header, lower case, without the port.
fn host_name(value: &str) -> String {
    let v = value.trim().to_ascii_lowercase();
    if let Some(rest) = v.strip_prefix('[') {
        // [::1]:8000
        return rest
            .split(']')
            .next()
            .map_or(v.clone(), |h| format!("[{h}]"));
    }
    v.split(':').next().unwrap_or_default().to_owned()
}

pub(crate) async fn known_host(
    State(hosts): State<Hosts>,
    request: Request,
    next: Next,
) -> Response {
    if let Some(hosts) = hosts {
        let name = request
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                request
                    .uri()
                    .authority()
                    .map(axum::http::uri::Authority::as_str)
            })
            .map(host_name);
        if !name.is_some_and(|n| hosts.contains(&n)) {
            return ApiError::new(
                StatusCode::MISDIRECTED_REQUEST,
                "UNKNOWN_HOST",
                "This server answers only to the address it listens on.",
            )
            .into_response();
        }
    }
    next.run(request).await
}

/// With no token: a request that says it comes from a page must come from this server's own
/// pages (its origin names the host the request was sent to, which [`known_host`] checked)
/// or from a listed origin.
/// `None` when a token is set, which another site's page cannot send.
pub(crate) type Origins = Option<Arc<[String]>>;

/// A link followed from another site: the browser opens a page of the app in a tab. The site
/// that holds the link cannot read the page or send with it. Never the API, a frame, or a
/// file that a page loads.
fn opens_a_page(request: &Request) -> bool {
    let path = request.uri().path();
    let says = |name: &str, wanted: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case(wanted))
    };
    request.method() == axum::http::Method::GET
        && path != "/api"
        && !path.starts_with("/api/")
        && says("sec-fetch-mode", "navigate")
        && says("sec-fetch-dest", "document")
}

pub(crate) async fn known_origin(
    State(origins): State<Origins>,
    request: Request,
    next: Next,
) -> Response {
    // Google's sign-in sends the browser back here from its own site; the sign-in's `state`
    // is what proves the request, so the origin is not asked.
    let returning = request.method() == axum::http::Method::GET
        && request.uri().path() == crate::routes::backup::RETURN_PATH;
    if let Some(origins) = origins.filter(|_| !returning) {
        let headers = request.headers();
        let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
        let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
        let own = |o: &str| {
            host.is_some_and(|h| {
                o.strip_prefix("http://")
                    .or_else(|| o.strip_prefix("https://"))
                    .is_some_and(|rest| rest.eq_ignore_ascii_case(h))
            })
        };
        // A page elsewhere can load a URL with no Origin (an image, a script), but the
        // browser still says the request crosses sites.
        let cross_site = origin.is_none()
            && !opens_a_page(&request)
            && headers
                .get("sec-fetch-site")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("cross-site"));
        if cross_site
            || origin.is_some_and(|o| !own(o) && !origins.iter().any(|allowed| allowed == o))
        {
            return ApiError::new(
                StatusCode::FORBIDDEN,
                "UNKNOWN_ORIGIN",
                "Requests from this web page are not accepted. Add its address to CORS_ORIGINS, or set API_TOKEN.",
            )
            .into_response();
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::host_name;

    #[test]
    fn host_names_lose_their_port() {
        assert_eq!(host_name("localhost:8000"), "localhost");
        assert_eq!(host_name("127.0.0.1"), "127.0.0.1");
        assert_eq!(host_name("[::1]:8000"), "[::1]");
        assert_eq!(host_name("LocalHost"), "localhost");
        assert_eq!(host_name("evil.test:8000"), "evil.test");
    }
}
