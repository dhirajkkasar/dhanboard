//! `GET /api/events`: what changed, as it changes, for screens to load again (server-sent
//! events). Each event is `{"area": "prices"}` and the like.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use dhan_ports::{Store, TrialCopy};
use futures_util::stream::{self, Stream};
use tokio::sync::broadcast::error::RecvError;

use super::Shared;
use crate::ApiError;

#[utoipa::path(get, path = "/api/events", tag = "app",
    responses((status = 200, description = "A stream of `change` events, each `{\"area\": ...}`", content_type = "text/event-stream")))]
pub(crate) async fn events<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    // A few screens at a time; a page that opens many cannot starve the others.
    let slot = Arc::clone(&app.0.streams)
        .try_acquire_owned()
        .map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "TOO_MANY_STREAMS",
                "Too many screens are listening; close some tabs.",
            )
        })?;
    let state = (app.0.subscribe(), app.0.stopping(), slot);
    let stream = stream::unfold(state, |(mut changes, mut stopping, slot)| async move {
        let received = tokio::select! {
            r = changes.recv() => r,
            // The server is stopping: the stream ends, so it can.
            _ = stopping.wait_for(|stop| *stop) => return None,
        };
        let event = match received {
            Ok(change) => Event::default()
                .event("change")
                .json_data(&change)
                .unwrap_or_default(),
            // Missed some: every screen loads again.
            Err(RecvError::Lagged(_)) => Event::default().event("change").data(r#"{"area":"all"}"#),
            Err(RecvError::Closed) => return None,
        };
        Some((Ok(event), (changes, stopping, slot)))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
