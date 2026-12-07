//! The one door to the network for talking to T3 Code on another computer.
//! Everything above it builds and parses plain values, so tests plug in a
//! fake and never open a connection.

use std::future::Future;
use std::time::Duration;

use crate::error::{AppError, AppResult};

/// One request answers within this, or counts as no answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// An answer larger than this is cut off and treated as unreadable.
const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Delete,
}

/// A request. Its `Debug` shows only the method and URL: headers may hold
/// the token and bodies the sign-in code.
#[derive(Clone)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    /// Lower-case names.
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<String>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::Get,
            url: url.into(),
            headers: vec![("accept", "application/json".into())],
            body: None,
        }
    }

    pub fn post(url: impl Into<String>, content_type: &str, body: String) -> Self {
        Self {
            method: Method::Post,
            url: url.into(),
            headers: vec![
                ("content-type", content_type.to_owned()),
                ("accept", "application/json".into()),
            ],
            body: Some(body),
        }
    }

    /// The value of header `name` (lower-case), if set.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Sets header `name` (lower-case), replacing any earlier value.
    pub fn set_header(&mut self, name: &'static str, value: String) {
        self.headers.retain(|(n, _)| *n != name);
        self.headers.push((name, value));
    }
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {}", self.method, self.url)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// No connection, no such host, or no answer in time.
    Unreachable(String),
    /// Anything else (TLS, a broken answer).
    Other(String),
}

pub trait RemoteHttp: Send + Sync + 'static {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, HttpError>> + Send;
}

/// The real thing. Follows no redirects: a token is never carried to an
/// address the user did not give.
#[derive(Debug, Clone)]
pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    pub fn new() -> AppResult<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("PR Status/", env!("CARGO_PKG_VERSION")))
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| AppError::Other(format!("Could not set up the network client: {e}")))?;
        Ok(Self { client })
    }
}

impl RemoteHttp for ReqwestHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let method = match request.method {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Delete => reqwest::Method::DELETE,
        };
        let mut builder = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let mut response = builder.send().await.map_err(classify)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let mut bytes: Vec<u8> = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(classify)? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(HttpError::Other("the answer is too large".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        let body = String::from_utf8(bytes)
            .map_err(|_| HttpError::Other("the answer is not UTF-8".into()))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn classify(e: reqwest::Error) -> HttpError {
    // `without_url`: the message is for the log, which needs no address.
    let unreachable = e.is_connect() || e.is_timeout();
    let text = e.without_url().to_string();
    if unreachable {
        HttpError::Unreachable(text)
    } else {
        HttpError::Other(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_headers_or_body() {
        let mut req = HttpRequest::post(
            "https://h/oauth/mcp/token",
            "application/x-www-form-urlencoded",
            "code=SECRET".into(),
        );
        req.set_header("authorization", "Bearer TOKEN".into());
        let shown = format!("{req:?}");
        assert_eq!(shown, "Post https://h/oauth/mcp/token");
        assert_eq!(req.header("authorization"), Some("Bearer TOKEN"));
        req.set_header("authorization", "Bearer OTHER".into());
        assert_eq!(
            req.headers
                .iter()
                .filter(|(n, _)| *n == "authorization")
                .count(),
            1
        );
    }

    #[test]
    fn response_headers_are_found_ignoring_case() {
        let res = HttpResponse {
            status: 200,
            headers: vec![("mcp-session-id".into(), "s1".into())],
            body: String::new(),
        };
        assert_eq!(res.header("Mcp-Session-Id"), Some("s1"));
        assert!(res.is_success());
    }
}
