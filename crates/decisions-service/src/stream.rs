//! The change stream: `GET /api/v1/stream`, as server-sent events.
//!
//! A reader that names the last change it saw (`after`, or the
//! `Last-Event-ID` a browser sends by itself when it reconnects) first
//! gets what it missed, read from the file, and then changes as they
//! happen. A message says which decision changed and how, never what it
//! holds: the reader fetches that with its own sign-in.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use decisions_core::agent::check_call;
use decisions_core::api::routes::STREAM_EVENT_NAME;
use decisions_core::api::{ApiError, StreamQuery};
use decisions_core::ids::Login;
use decisions_core::port::{self, Endpoint};
use decisions_register::Change;
use futures_util::stream;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;

use crate::app::{AppState, refuse};

/// A comment line is sent this often when nothing changes, so that
/// whatever sits between the reader and the service keeps the line open.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// A stream is ended after this long. The reader connects again, and is
/// asked again who it is: a revoked token stops hearing of changes.
const MAX_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// How many changes are read from the file at a time when catching up.
const REPLAY_BATCH: u32 = 500;

/// One reader's place in the stream.
struct Feed {
    state: Arc<AppState>,
    reader: Login,
    live: broadcast::Receiver<Change>,
    /// Read from the file or received, not sent yet.
    waiting: VecDeque<Change>,
    /// The number of the last change dealt with.
    last: u64,
    /// True while there may be changes in the file after `last`.
    catching_up: bool,
    ends_at: Instant,
    /// Turns true when the service is shutting down.
    stopping: watch::Receiver<bool>,
}

impl Feed {
    /// The next message for this reader, or `None` when the stream ends.
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        loop {
            if let Some(change) = self.waiting.pop_front() {
                if change.seq() <= self.last {
                    continue;
                }
                self.last = change.seq();
                if !change.visible_to(&self.reader) {
                    continue;
                }
                let message = Event::default()
                    .event(STREAM_EVENT_NAME)
                    .id(change.seq().to_string())
                    .json_data(&change.event);
                match message {
                    Ok(message) => return Some((Ok(message), self)),
                    Err(_) => continue,
                }
            }
            if self.catching_up {
                let after = self.last;
                let read = self
                    .state
                    .run(move |register| register.changes_after(after, REPLAY_BATCH))
                    .await
                    .and_then(|read| read);
                match read {
                    Ok(batch) if batch.is_empty() => self.catching_up = false,
                    Ok(batch) => self.waiting.extend(batch),
                    // The reader connects again and picks up where it was.
                    Err(_) => return None,
                }
                continue;
            }
            if *self.stopping.borrow() {
                return None;
            }
            tokio::select! {
                () = tokio::time::sleep_until(self.ends_at) => return None,
                _ = self.stopping.changed() => return None,
                received = self.live.recv() => match received {
                    Ok(change) => self.waiting.push_back(change),
                    // Too far behind to be sent each change as it comes:
                    // back to the file for what was missed.
                    Err(RecvError::Lagged(_)) => self.catching_up = true,
                    Err(RecvError::Closed) => return None,
                },
            }
        }
    }
}

/// `GET /api/v1/stream`: the changes after `after`, then changes as they
/// happen. Without `after` it starts with what happens next.
pub async fn stream(State(state): State<Arc<AppState>>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let caller = match state.authenticate(&parts).await {
        Ok(caller) => caller,
        Err(error) => return refuse(error),
    };
    // The stream is the one call no engine method answers, so the kind of
    // device is checked here: a feed token reads the feed and nothing
    // else.
    if let Err(error) = check_call(caller.kind, port::ChangeStream::NAME) {
        return refuse(error);
    }
    let query: StreamQuery = match serde_urlencoded::from_str(parts.uri.query().unwrap_or("")) {
        Ok(query) => query,
        Err(error) => return refuse(ApiError::unreadable(error)),
    };
    let after = query.after.or_else(|| {
        parts
            .headers
            .get("last-event-id")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
    });
    // Listening starts before the file is read, so nothing falls between
    // the two.
    let live = state.subscribe();
    let last = match after {
        Some(seq) => seq,
        None => match state
            .run(|register| register.latest_seq())
            .await
            .and_then(|latest| latest)
        {
            Ok(latest) => latest,
            Err(error) => return refuse(error),
        },
    };
    let feed = Feed {
        stopping: state.stopping(),
        state,
        reader: caller.login,
        live,
        waiting: VecDeque::new(),
        last,
        catching_up: after.is_some(),
        ends_at: Instant::now() + MAX_LIFETIME,
    };
    Sse::new(stream::unfold(feed, Feed::next))
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE).text("keep-alive"))
        .into_response()
}
