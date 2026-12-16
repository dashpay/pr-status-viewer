//! A scripted stand-in for the network, for tests. It answers calls by
//! method and path, plays change streams from a script, and keeps every
//! request it was given.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use decisions_core::port::Method;

use crate::transport::{
    BoxFuture, Chunks, HttpRequest, HttpResponse, Streaming, Transport, TransportError,
};

type Handler = Arc<dyn Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + Send + Sync>;

/// One step of a scripted stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// These bytes arrive.
    Bytes(Vec<u8>),
    /// Nothing arrives for this long.
    Wait(Duration),
    /// The connection breaks.
    Fail(TransportError),
    /// Nothing more ever arrives, and the stream stays open.
    Hang,
}

impl Step {
    /// The bytes of `text`.
    pub fn text(text: &str) -> Self {
        Step::Bytes(text.as_bytes().to_vec())
    }
}

/// What one attempt to open the stream meets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    /// No connection.
    Refused(TransportError),
    /// An answer with this status, whose body arrives as scripted and then
    /// ends.
    Answer(u16, Vec<Step>),
}

/// The stand-in. A call nobody scripted gets a 404 with no body; a stream
/// nobody scripted stays open and silent.
#[derive(Default)]
pub struct FakeTransport {
    routes: Mutex<Vec<(Method, String, Handler)>>,
    streams: Mutex<VecDeque<Attempt>>,
    sent: Mutex<Vec<HttpRequest>>,
    opened: Mutex<Vec<HttpRequest>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeTransport {
    /// A stand-in with nothing scripted.
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers `method` on `path` (no origin, no query string). A later
    /// answer for the same pair wins.
    pub fn on(
        &self,
        method: Method,
        path: &str,
        handler: impl Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + Send + Sync + 'static,
    ) {
        lock(&self.routes).push((method, path.to_owned(), Arc::new(handler)));
    }

    /// Scripts the next attempt to open the stream. Attempts are met in
    /// the order they were scripted.
    pub fn stream(&self, attempt: Attempt) {
        lock(&self.streams).push_back(attempt);
    }

    /// Every call sent, in order.
    pub fn sent(&self) -> Vec<HttpRequest> {
        lock(&self.sent).clone()
    }

    /// Every attempt to open the stream, in order.
    pub fn opened(&self) -> Vec<HttpRequest> {
        lock(&self.opened).clone()
    }
}

struct Scripted(VecDeque<Step>);

impl Chunks for Scripted {
    fn next(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>> {
        Box::pin(async move {
            loop {
                match self.0.pop_front() {
                    Some(Step::Bytes(bytes)) => return Some(Ok(bytes)),
                    Some(Step::Wait(time)) => tokio::time::sleep(time).await,
                    Some(Step::Fail(error)) => return Some(Err(error)),
                    Some(Step::Hang) => std::future::pending::<()>().await,
                    None => return None,
                }
            }
        })
    }
}

impl Transport for FakeTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            lock(&self.sent).push(request.clone());
            let path = request.path();
            let handler = lock(&self.routes)
                .iter()
                .rev()
                .find(|(method, route, _)| *method == request.method && *route == path)
                .map(|(_, _, handler)| Arc::clone(handler));
            match handler {
                Some(handler) => handler(&request),
                None => Ok(HttpResponse::new(404, "")),
            }
        })
    }

    fn open(&self, request: HttpRequest) -> BoxFuture<'_, Result<Streaming, TransportError>> {
        Box::pin(async move {
            lock(&self.opened).push(request);
            let attempt = lock(&self.streams).pop_front();
            match attempt {
                Some(Attempt::Refused(error)) => Err(error),
                Some(Attempt::Answer(status, steps)) => Ok(Streaming {
                    status,
                    body: Box::new(Scripted(steps.into())),
                }),
                None => Ok(Streaming {
                    status: 200,
                    body: Box::new(Scripted(VecDeque::from([Step::Hang]))),
                }),
            }
        })
    }
}
