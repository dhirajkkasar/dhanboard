//! The HTTP API: routes under `/api`, their errors and the token check, the API's own
//! description at `/docs`, and the web app served from the binary. Every route runs its
//! service off the async threads, since the store is SQLite and blocks.

mod app;
mod auth;
mod docs;
pub use docs::openapi_json;
mod error;
mod extract;
mod guard;
mod routes;
mod views;
mod web;

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, MatchedPath};
use axum::http::{HeaderValue, Method};
use dhan_ports::{Store, TrialCopy};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

pub use app::{App, BackupPlace, DemoMaker, Event, MAX_STREAMS, Options, Ports};
pub use error::ApiError;

/// The largest request taken: a statement or a return file.
pub const MAX_BODY: usize = 64 << 20;

/// How the API is reached.
#[derive(Clone, Default)]
pub struct HttpConfig {
    /// Asked for on every `/api` route when set.
    pub token: Option<String>,
    /// Origins of web pages that may call the API; `*` for any (then without credentials).
    pub cors_origins: Vec<String>,
    /// Host names requests may give; `None` takes any. A server on this computer lists its
    /// own names, so a page that points another name at it is refused.
    pub hosts: Option<Vec<String>>,
}

impl HttpConfig {
    /// The names this computer answers to, for a server listening on it alone.
    pub fn loopback_hosts() -> Vec<String> {
        ["localhost", "127.0.0.1", "[::1]"]
            .map(str::to_owned)
            .to_vec()
    }

    /// The token, unless it is empty or Python's `changeme`, which let every request in.
    pub fn real_token(&self) -> Option<&str> {
        self.token
            .as_deref()
            .filter(|t| !t.is_empty() && *t != "changeme")
    }
}

impl std::fmt::Debug for HttpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpConfig")
            .field("token", &self.token.as_ref().map(|_| "…"))
            .field("cors_origins", &self.cors_origins)
            .field("hosts", &self.hosts)
            .finish()
    }
}

/// As Python's `CORSMiddleware`: the listed origins with credentials, or any origin without.
fn cors(origins: &[String]) -> CorsLayer {
    let layer = CorsLayer::new()
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request());
    if origins.iter().any(|o| o == "*") {
        return layer.allow_origin(AllowOrigin::any());
    }
    let list: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    layer
        .allow_origin(AllowOrigin::list(list))
        .allow_credentials(true)
        .allow_methods(AllowMethods::list([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::PATCH,
            Method::OPTIONS,
            Method::HEAD,
        ]))
}

/// The whole app: `/health`, `/api/...` behind the token, `/docs`, and the web app.
pub fn router<S: Store + TrialCopy + 'static>(app: Arc<App<S>>, config: &HttpConfig) -> Router {
    let token: Option<Arc<str>> = config.real_token().map(Arc::from);
    let origins: guard::Origins = if token.is_none() {
        tracing::warn!(
            "API_TOKEN is not set: every request from this computer is allowed (development mode)"
        );
        Some(config.cors_origins.clone().into())
    } else {
        None
    };
    let hosts: guard::Hosts = config.hosts.clone().map(Into::into);
    let returned = routes::backup::return_router(Arc::clone(&app));
    let demo = app.demo().map(routes::demo::router);
    let api = routes::api(app).merge(demo.unwrap_or_default()).layer(
        axum::middleware::from_fn_with_state(token, auth::require_token),
    );
    Router::new()
        .route("/health", axum::routing::get(routes::health))
        .nest("/api", api)
        .merge(returned)
        .merge(docs::router())
        .fallback(web::serve)
        .layer(axum::middleware::from_fn_with_state(
            origins,
            guard::known_origin,
        ))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(RequestBodyLimitLayer::new(MAX_BODY))
        .layer(cors(&config.cors_origins))
        .layer(
            // The method and the route, never the address: a query can hold a PAN.
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
                let route = request
                    .extensions()
                    .get::<MatchedPath>()
                    .map_or("other", MatchedPath::as_str);
                tracing::debug_span!("request", method = %request.method(), route)
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            hosts,
            guard::known_host,
        ))
        // Outermost, so the guards' own refusals carry these headers too.
        .layer(axum::middleware::map_response(web::never_framed))
}
