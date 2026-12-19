//! Live events over Server-Sent Events: `GET /v1/events`.
//!
//! Each event carries its `events.id` as the SSE event id and the serialized [`LiveEvent`] as
//! its data. A client that reconnects with `Last-Event-ID` gets every event it missed; a new
//! client starts at the current head so it never replays history. Anonymous streams receive
//! public events only; signed-in streams also receive that account's notifications; staff
//! streams also receive queue updates. The audience is fixed when the stream opens.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use dusk_community::model::LiveEvent;
use dusk_community::store::User;
use futures_util::stream;
use futures_util::Stream;

use crate::{ApiError, AppState, MaybeUser};

/// Counts one open stream while it lives, so the dashboard's "live connections" is real.
struct LiveGuard(Arc<AtomicU32>);

impl LiveGuard {
    fn new(counter: Arc<AtomicU32>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        LiveGuard(counter)
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn sse_event(id: i64, event: &LiveEvent) -> Event {
    let value = serde_json::to_value(event).unwrap_or_default();
    let kind = value
        .get("kind")
        .and_then(|k| k.as_str())
        .unwrap_or("message")
        .to_string();
    let data = serde_json::to_string(event).unwrap_or_default();
    Event::default().id(id.to_string()).event(kind).data(data)
}

/// `GET /v1/events`
pub async fn events(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let resumed = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<i64>().ok());
    let start = match resumed {
        Some(id) => id.max(0),
        None => state.store.latest_event_id().unwrap_or(0),
    };
    let guard = Arc::new(LiveGuard::new(state.live.clone()));
    let initial = (state, user, start, guard, VecDeque::new());
    let stream = stream::unfold(
        initial,
        |(state, user, mut last, guard, mut pending): (
            AppState,
            Option<User>,
            i64,
            Arc<LiveGuard>,
            VecDeque<(i64, LiveEvent)>,
        )| async move {
            loop {
                if let Some((id, event)) = pending.pop_front() {
                    let item = sse_event(id, &event);
                    return Some((
                        Ok::<_, Infallible>(item),
                        (state, user, last, guard, pending),
                    ));
                }
                match state
                    .store
                    .events_after_optional(last, user.as_ref(), 100)
                {
                    Ok(events) if !events.is_empty() => {
                        for (id, event) in events {
                            if id > last {
                                last = id;
                            }
                            pending.push_back((id, event));
                        }
                    }
                    Ok(_) => {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    Err(e) => {
                        eprintln!("[dusk-community] event stream read failed: {e}");
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                    }
                }
            }
        },
    );
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}
