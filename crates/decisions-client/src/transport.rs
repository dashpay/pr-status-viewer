//! The one door to the network. Everything above it builds and reads plain
//! values, so tests plug in a stand-in and never open a connection.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use decisions_core::port::Method;

/// One request answers within this, or counts as no answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// A connection is made within this, or counts as no answer.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// An open stream that sends nothing for this long counts as lost. The
/// service sends a keep-alive line every 15 seconds.
pub const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// An answer larger than this is cut off and treated as unreadable.
pub const MAX_BODY: usize = 8 * 1024 * 1024;

/// A boxed future, so the transport can be used as a trait object.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A request. Its `Debug` form shows the method and the address without
/// its query string: headers hold the token, a body or a query may hold
/// the text of a decision.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// The method.
    pub method: Method,
    /// The whole address, query string included.
    pub url: String,
    /// The headers, with lower-case names.
    pub headers: Vec<(&'static str, String)>,
    /// The body, for a call that sends JSON.
    pub body: Option<String>,
}

impl HttpRequest {
    /// A request with no headers and no body.
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    /// The value of header `name` (lower-case), if set.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(held, _)| *held == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sets header `name` (lower-case), replacing any earlier value.
    pub fn set_header(&mut self, name: &'static str, value: impl Into<String>) {
        self.headers.retain(|(held, _)| *held != name);
        self.headers.push((name, value.into()));
    }

    /// The path of the address, without origin and query string.
    pub fn path(&self) -> String {
        url::Url::parse(&self.url)
            .map(|url| url.path().to_owned())
            .unwrap_or_default()
    }

    /// The query string of the address, without the `?`. Empty when there
    /// is none.
    pub fn query(&self) -> String {
        url::Url::parse(&self.url)
            .ok()
            .and_then(|url| url.query().map(str::to_owned))
            .unwrap_or_default()
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = self.url.split(['?', '#']).next().unwrap_or_default();
        write!(f, "{} {shown}", self.method.as_str())
    }
}

/// A whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The status code.
    pub status: u16,
    /// The body, as text.
    pub body: String,
}

impl HttpResponse {
    /// An answer with this status and body.
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
        }
    }
}

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// No answer: no connection, no such host, refused, a failed
    /// handshake, a connection that closed before the answer began, or no
    /// answer in time.
    Unreachable(String),
    /// Anything else (a broken or oversized answer). Text for a log.
    Other(String),
}

/// The body of an answer that arrives in pieces.
pub trait Chunks: Send {
    /// The next piece, `None` when the other side ended the answer.
    fn next(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>>;
}

/// An answer whose body is still arriving.
pub struct Streaming {
    /// The status code.
    pub status: u16,
    /// The body, piece by piece.
    pub body: Box<dyn Chunks>,
}

impl fmt::Debug for Streaming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Streaming({})", self.status)
    }
}

/// How requests leave this computer. The real one is [`ReqwestTransport`];
/// tests use a stand-in.
pub trait Transport: Send + Sync + 'static {
    /// Sends a request and reads the whole answer, up to [`MAX_BODY`].
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>>;

    /// Sends a request and hands back the answer as it arrives, for the
    /// change stream. No limit on how long it lasts.
    fn open(&self, request: HttpRequest) -> BoxFuture<'_, Result<Streaming, TransportError>>;
}

/// The real transport. It follows no redirects, so a token is never
/// carried to an address the person did not give.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    /// For calls: the whole exchange has a time limit.
    calls: reqwest::Client,
    /// For the stream: only connecting and silence have one.
    streams: reqwest::Client,
}

impl ReqwestTransport {
    /// Sets the network client up. Fails only when the system's TLS
    /// cannot be set up; the text is for a log.
    pub fn new() -> Result<Self, String> {
        let agent = concat!("decisions-client/", env!("CARGO_PKG_VERSION"));
        let calls = reqwest::Client::builder()
            .user_agent(agent)
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("could not set up the network client: {error}"))?;
        let streams = reqwest::Client::builder()
            .user_agent(agent)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STREAM_IDLE_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("could not set up the network client: {error}"))?;
        Ok(Self { calls, streams })
    }

    fn build(client: &reqwest::Client, request: HttpRequest) -> reqwest::RequestBuilder {
        let method = match request.method {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Patch => reqwest::Method::PATCH,
            Method::Delete => reqwest::Method::DELETE,
        };
        let mut builder = client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        builder
    }
}

impl Transport for ReqwestTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let mut response = Self::build(&self.calls, request)
                .send()
                .await
                .map_err(no_answer)?;
            let status = response.status().as_u16();
            let mut bytes: Vec<u8> = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(broken_answer)? {
                if bytes.len() + chunk.len() > MAX_BODY {
                    return Err(TransportError::Other("the answer is too large".to_owned()));
                }
                bytes.extend_from_slice(&chunk);
            }
            let body = String::from_utf8(bytes)
                .map_err(|_| TransportError::Other("the answer is not UTF-8".to_owned()))?;
            Ok(HttpResponse { status, body })
        })
    }

    fn open(&self, request: HttpRequest) -> BoxFuture<'_, Result<Streaming, TransportError>> {
        Box::pin(async move {
            let response = Self::build(&self.streams, request)
                .send()
                .await
                .map_err(no_answer)?;
            Ok(Streaming {
                status: response.status().as_u16(),
                body: Box::new(ReqwestChunks(response)),
            })
        })
    }
}

struct ReqwestChunks(reqwest::Response);

impl Chunks for ReqwestChunks {
    fn next(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>> {
        Box::pin(async move {
            match self.0.chunk().await {
                Ok(Some(chunk)) => Some(Ok(chunk.to_vec())),
                Ok(None) => None,
                Err(error) => Some(Err(broken_answer(error))),
            }
        })
    }
}

/// Why a request got no answer at all. Whatever stops a request before
/// its answer begins is "no answer": no connection, no such host,
/// refused, a failed TLS handshake, a timeout, or a kept connection that
/// the other side had closed (as after the service restarts). Only a
/// request that could not even be built is something else.
fn no_answer(error: reqwest::Error) -> TransportError {
    let built = !error.is_builder();
    // `without_url`: the text is for a log, which needs no address.
    let text = error.without_url().to_string();
    if built {
        TransportError::Unreachable(text)
    } else {
        TransportError::Other(text)
    }
}

/// Why an answer that had begun could not be read to its end: no more of
/// it in time, or a broken one.
fn broken_answer(error: reqwest::Error) -> TransportError {
    let timed_out = error.is_timeout();
    let text = error.without_url().to_string();
    if timed_out {
        TransportError::Unreachable(text)
    } else {
        TransportError::Other(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_never_show_headers_a_body_or_a_query_in_debug() {
        let mut request = HttpRequest::new(
            Method::Get,
            "https://decisions.example.org/api/v1/decisions/find?text=the+secret+question",
        );
        request.set_header("authorization", "Bearer dcs_SECRET");
        request.body = Some("{\"question\":\"hidden\"}".to_owned());
        let shown = format!("{request:?}");
        assert_eq!(
            shown,
            "GET https://decisions.example.org/api/v1/decisions/find"
        );
        assert_eq!(request.header("authorization"), Some("Bearer dcs_SECRET"));
        request.set_header("authorization", "Bearer other");
        assert_eq!(
            request
                .headers
                .iter()
                .filter(|(name, _)| *name == "authorization")
                .count(),
            1
        );
        assert_eq!(request.path(), "/api/v1/decisions/find");
        assert_eq!(request.query(), "text=the+secret+question");
    }

    #[test]
    fn should_set_the_real_transport_up_without_a_connection() {
        // Building it opens nothing.
        let transport = ReqwestTransport::new().unwrap();
        assert!(format!("{transport:?}").contains("ReqwestTransport"));
    }
}
