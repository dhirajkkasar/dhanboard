//! `/api/demo/...`: the same routes over a made-up household, in an app of its own that
//! shares nothing with the real one. It is made when first asked for, kept until a new one is
//! asked for or the server stops, and sits behind the same guards as the rest of `/api`.

use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use dhan_ports::{Store, TrialCopy};
use tower::ServiceExt as _;

use super::blocking;
use crate::app::DemoMaker;
use crate::{ApiError, App};

struct Demo<S> {
    make: DemoMaker<S>,
    running: Mutex<Option<(Arc<App<S>>, Router)>>,
}

impl<S: Store + TrialCopy + 'static> Demo<S> {
    /// The demo's routes, over a new household when `anew` or when there is none yet.
    fn routes(&self, anew: bool) -> Result<Router, ApiError> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if !anew && let Some((_, routes)) = running.as_ref() {
            return Ok(routes.clone());
        }
        let app = Arc::new((self.make)().map_err(|e| {
            tracing::warn!(error = %e, "the demo could not be made");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DEMO_FAILED",
                "The demo could not be started.",
            )
        })?);
        let routes = super::api(Arc::clone(&app));
        if let Some((old, _)) = running.replace((app, routes.clone())) {
            // Its open event streams end.
            old.stop();
        }
        Ok(routes)
    }
}

/// The request as the demo's own routes take it: without `/demo`, and with nothing the
/// outer routes noted on it (a path's values, who asked).
fn inside(request: Request) -> Option<Request> {
    let (parts, body) = request.into_parts();
    let uri = parts.uri.path_and_query()?.as_str().strip_prefix("/demo")?;
    let mut inner = Request::builder().method(parts.method).uri(uri);
    *inner.headers_mut()? = parts.headers;
    inner.body(body).ok()
}

async fn start<S: Store + TrialCopy + 'static>(
    State(demo): State<Arc<Demo<S>>>,
) -> Result<StatusCode, ApiError> {
    blocking(move || Ok(demo.routes(true).map(|_| ()))).await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn pass_on<S: Store + TrialCopy + 'static>(
    State(demo): State<Arc<Demo<S>>>,
    request: Request,
) -> Response {
    let Some(request) = inside(request) else {
        return ApiError::new(StatusCode::NOT_FOUND, "NOT_FOUND", "Not Found").into_response();
    };
    match blocking(move || Ok(demo.routes(false))).await {
        Ok(Ok(routes)) => match routes.oneshot(request).await {
            Ok(answer) => answer,
            Err(never) => match never {},
        },
        Ok(Err(e)) | Err(e) => e.into_response(),
    }
}

/// `POST /demo` starts a new demo; anything under `/demo/` is its API.
pub(crate) fn router<S: Store + TrialCopy + 'static>(make: DemoMaker<S>) -> Router {
    let demo = Arc::new(Demo {
        make,
        running: Mutex::new(None),
    });
    Router::new()
        .route("/demo", post(start::<S>))
        .route("/demo/{*rest}", any(pass_on::<S>))
        .with_state(demo)
}
