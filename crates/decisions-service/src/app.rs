//! The HTTP service around a register: its state, who is calling, how a
//! refusal is answered, and the router.
//!
//! Nothing is public but the health call and the sign-in routes. Every
//! other call is answered only for a device token or a browser session,
//! and an unknown caller gets the same 401 whatever it asked for.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use decisions_core::api::{ApiError, ErrorCode, TYPES_HEADER, knows_restricted};
use decisions_register::{Caller, Change, Register};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use tokio::sync::{broadcast, watch};
use tower_http::timeout::TimeoutLayer;

use crate::auth::{self, SESSION_COOKIE, SignIn};
use crate::config::SignInConfig;
use crate::github::SignInApi;
use crate::limit::{Limiter, Rates, address_key};
use crate::routes::{self, Bucket};

/// The longest any request may take, its body's upload included. A change
/// stream is not cut by it: only the wait for its first bytes is.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// How many changes a slow reader of the stream may fall behind before it
/// is sent back to the file to catch up.
const CHANGE_BUFFER: usize = 1024;

/// What a service is run with, apart from sign-in.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The largest request body accepted, in bytes.
    pub body_limit: usize,
    /// True when `X-Forwarded-For` is set by a web server of ours and may
    /// be believed.
    pub trusted_proxy: bool,
    /// The rate limits.
    pub rates: Rates,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            body_limit: 2 * 1024 * 1024,
            trusted_proxy: false,
            rates: Rates::default(),
        }
    }
}

/// Everything the handlers share.
pub struct AppState {
    register: Arc<Register>,
    signin: Option<SignIn>,
    pub(crate) options: Options,
    pub(crate) sign_in_limit: Limiter,
    filing_limit: Limiter,
    draft_limit: Limiter,
    changes: broadcast::Sender<Change>,
    /// Set to true when the service is shutting down.
    stopping: watch::Sender<bool>,
    /// When the newest backup was made, once the service has looked.
    last_backup: Mutex<Option<DateTime<Utc>>>,
}

impl AppState {
    /// The state of a service over `register`, with sign-in off.
    ///
    /// The register's changes are carried to the streams by a thread of
    /// their own, which ends when the register is dropped.
    pub fn new(register: Register, options: Options) -> Self {
        let (changes, _) = broadcast::channel(CHANGE_BUFFER);
        let live = register.subscribe();
        let sender = changes.clone();
        let carried = std::thread::Builder::new()
            .name("decisions-changes".to_owned())
            .spawn(move || {
                for change in live {
                    // No stream is listening: that is fine.
                    let _ = sender.send(change);
                }
            });
        if let Err(error) = carried {
            tracing::error!(%error, "changes cannot be carried to streams; they will be read from the file only");
        }
        Self {
            register: Arc::new(register),
            signin: None,
            sign_in_limit: Limiter::new(options.rates.sign_in),
            filing_limit: Limiter::new(options.rates.filings),
            draft_limit: Limiter::new(options.rates.drafts),
            options,
            changes,
            stopping: watch::Sender::new(false),
            last_backup: Mutex::new(None),
        }
    }

    /// When the newest backup was made. `None` until the first one.
    pub fn last_backup(&self) -> Option<DateTime<Utc>> {
        *self
            .last_backup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes when the newest backup was made.
    pub fn set_last_backup(&self, time: Option<DateTime<Utc>>) {
        *self
            .last_backup
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = time;
    }

    /// Ends every open change stream. Called when the service shuts down:
    /// a stream would otherwise hold its connection, and the shutdown,
    /// open for as long as its reader stays.
    pub fn end_streams(&self) {
        self.stopping.send_replace(true);
    }

    pub(crate) fn stopping(&self) -> watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    /// Turns on "Sign in with GitHub", against `github`.
    pub fn with_signin(mut self, config: SignInConfig, github: Arc<dyn SignInApi>) -> Self {
        self.signin = Some(SignIn { config, github });
        self
    }

    /// The register behind the service.
    pub fn register(&self) -> &Arc<Register> {
        &self.register
    }

    pub(crate) fn signin(&self) -> Option<&SignIn> {
        self.signin.as_ref()
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.changes.subscribe()
    }

    /// Runs a call on the register off the async runtime: the engine is
    /// synchronous and does file I/O.
    pub async fn run<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Register) -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        let register = self.register.clone();
        tokio::task::spawn_blocking(move || call(&register))
            .await
            .map_err(|error| {
                tracing::error!(%error, "a call on the register did not finish");
                unavailable()
            })
    }

    /// Who is calling: the owner of the device token in `Authorization`,
    /// or else of the browser session in the cookie. A browser session
    /// that changes something must come from the service's own page: its
    /// `Origin` has to be exactly the configured one. Anything else is the
    /// one 401.
    pub(crate) async fn authenticate(&self, parts: &Parts) -> Result<Caller, ApiError> {
        let now = now();
        if parts.headers.contains_key(header::AUTHORIZATION) {
            let token = bearer(&parts.headers).ok_or_else(unauthorized)?.to_owned();
            // A browser runs the page this service sent it. A program with
            // a token may be older than restricted decisions, and says so
            // by not naming them.
            let types = parts
                .headers
                .get(TYPES_HEADER)
                .and_then(|value| value.to_str().ok());
            let knows_restricted = knows_restricted(types);
            return self
                .run(move |register| register.authenticate_token(&token, now))
                .await?
                .map(|caller| caller.knowing_restricted(knows_restricted))
                .ok_or_else(unauthorized);
        }
        let signin = self.signin().ok_or_else(unauthorized)?;
        let session = auth::cookie(&parts.headers, SESSION_COOKIE)
            .ok_or_else(unauthorized)?
            .to_owned();
        let caller = self
            .run(move |register| register.authenticate_session(&session, now))
            .await?
            .ok_or_else(unauthorized)?;
        if !matches!(parts.method, Method::GET | Method::HEAD) {
            auth::same_origin(signin, &parts.headers)?;
        }
        Ok(caller)
    }

    /// Counts one call against a caller's limit.
    pub(crate) fn limit(&self, bucket: Bucket, caller: &Caller) -> Result<(), ApiError> {
        let key = match &caller.device {
            Some(device) => format!("device:{device}"),
            None => format!("person:{}", caller.login.as_str().to_ascii_lowercase()),
        };
        let limiter = match bucket {
            Bucket::Filing => &self.filing_limit,
            Bucket::Draft => &self.draft_limit,
        };
        limiter
            .check(&key, Instant::now())
            .map_err(ApiError::rate_limited)
    }

    /// The key a request's client is counted under for sign-in attempts:
    /// its address, as the web server in front reports it when that is
    /// trusted, otherwise as the connection has it.
    pub(crate) fn client_key(&self, parts: &Parts) -> String {
        let forwarded = self
            .options
            .trusted_proxy
            .then(|| {
                // The last entry is the one our own web server added.
                parts
                    .headers
                    .get_all("x-forwarded-for")
                    .iter()
                    .filter_map(|value| value.to_str().ok())
                    .flat_map(|value| value.split(','))
                    .filter_map(|entry| entry.trim().parse::<IpAddr>().ok())
                    .next_back()
            })
            .flatten();
        let connected = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(address)| address.ip());
        forwarded
            .or(connected)
            .map_or_else(|| "unknown".to_owned(), address_key)
    }
}

/// The current time. The only clock the service reads for the register.
pub(crate) fn now() -> DateTime<Utc> {
    Utc::now()
}

/// The one answer to a caller that is not signed in, whatever it asked.
pub(crate) fn unauthorized() -> ApiError {
    ApiError::new(ErrorCode::Unauthorized, "Sign in to use the register.")
}

fn unavailable() -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        "The register cannot answer right now.",
    )
}

/// The token of an `Authorization: Bearer` header, when there is exactly
/// one such header and it holds one.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| !token.is_empty())
}

/// A refusal as the contract writes it: the error body, with the HTTP
/// status of its code. What went wrong inside is logged, not sent.
pub(crate) fn refuse(error: ApiError) -> Response {
    let error = if error.code == ErrorCode::Unavailable {
        tracing::error!(reason = %error.message, "the register could not answer");
        unavailable()
    } else {
        error
    };
    let status =
        StatusCode::from_u16(error.code.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = (status, Json(&error)).into_response();
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    if let Some(seconds) = error.retry_after_seconds {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    response
}

/// Reads a request body, up to the limit.
pub(crate) async fn read_body(
    headers: &HeaderMap,
    body: Body,
    limit: usize,
) -> Result<Bytes, ApiError> {
    let too_large = || {
        ApiError::new(
            ErrorCode::InvalidInput,
            format!("The request is larger than {limit} bytes."),
        )
    };
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit as u64) {
        return Err(too_large());
    }
    match Limited::new(body, limit).collect().await {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(error) if error.downcast_ref::<LengthLimitError>().is_some() => Err(too_large()),
        Err(_) => Err(ApiError::new(
            ErrorCode::InvalidInput,
            "The request could not be read.",
        )),
    }
}

/// The service's router: every call of the contract, the change stream,
/// and the sign-in routes. A static site, when there is one, is added by
/// the caller as the fallback ([`crate::site::site`]).
pub fn router(state: Arc<AppState>) -> Router {
    let (api, _) = routes::api();
    Router::new()
        .merge(api)
        // Whatever else is asked under these, a caller that is not signed
        // in learns nothing: not even which paths exist.
        .route("/api", any(nothing_here))
        .route("/api/{*rest}", any(nothing_here))
        .method_not_allowed_fallback(nothing_here)
        .route(auth::LOGIN_PATH, get(auth::login))
        .route(auth::CALLBACK_PATH, get(auth::callback))
        .route(auth::LOGOUT_PATH, post(auth::logout))
        .layer(middleware::map_response(private_headers))
        .layer(middleware::from_fn(log_request))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .with_state(state)
}

/// Anything under `/api` that is not a call: 401 for a caller that is not
/// signed in, as for every call, and "not found" only for one that is.
async fn nothing_here(State(state): State<Arc<AppState>>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    match state.authenticate(&parts).await {
        Ok(_) => refuse(ApiError::not_found("such call")),
        Err(error) => refuse(error),
    }
}

/// Headers on every answer of the API and the sign-in routes: never
/// stored by a browser or a cache, and never guessed at.
async fn private_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::VARY,
        HeaderValue::from_static("Authorization, Cookie"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // The callback's address carries GitHub's code; no page reached from
    // here is told it.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

/// One line per request: method, path, status, time. Never a header (they
/// carry tokens and cookies), never the query string (the sign-in callback
/// carries its code there), never the client's address.
async fn log_request(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path: String = request.uri().path().chars().take(200).collect();
    let start = Instant::now();
    let response = next.run(request).await;
    tracing::info!(
        %method,
        %path,
        status = response.status().as_u16(),
        ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        "request"
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    fn state(trusted_proxy: bool) -> AppState {
        let register = Register::new(
            decisions_register::SqliteStore::in_memory().unwrap(),
            decisions_core::StoreKind::Service,
        )
        .unwrap();
        AppState::new(
            register,
            Options {
                trusted_proxy,
                ..Options::default()
            },
        )
    }

    fn parts(forwarded: &[&str], connected: Option<&str>) -> Parts {
        let mut request = axum::http::Request::builder().uri("/auth/login");
        for value in forwarded {
            request = request.header("x-forwarded-for", *value);
        }
        let (mut parts, ()) = request.body(()).unwrap().into_parts();
        if let Some(address) = connected {
            parts
                .extensions
                .insert(ConnectInfo(address.parse::<SocketAddr>().unwrap()));
        }
        parts
    }

    #[test]
    fn should_believe_the_forwarded_address_only_behind_a_trusted_proxy() {
        let direct = state(false);
        let behind = state(true);
        let spoofed = parts(&["198.51.100.7"], Some("203.0.113.9:4000"));
        // Anyone can send the header: without a trusted proxy it is not
        // read, and the connection's own address counts.
        assert_eq!(direct.client_key(&spoofed), "203.0.113.9");
        // Behind our own web server, the last entry is the one it added.
        let proxied = parts(&["198.51.100.7, 192.0.2.44"], Some("127.0.0.1:4000"));
        assert_eq!(behind.client_key(&proxied), "192.0.2.44");
        let two_headers = parts(&["198.51.100.7", "192.0.2.44"], Some("127.0.0.1:4000"));
        assert_eq!(behind.client_key(&two_headers), "192.0.2.44");
        // No usable header: back to the connection, and failing that, one
        // shared count.
        let garbage = parts(&["not an address"], Some("127.0.0.1:4000"));
        assert_eq!(behind.client_key(&garbage), "127.0.0.1");
        assert_eq!(behind.client_key(&parts(&[], None)), "unknown");
        assert_eq!(
            direct.client_key(&parts(&["198.51.100.7"], None)),
            "unknown"
        );
    }

    #[test]
    fn should_read_one_bearer_token_and_nothing_else() {
        assert_eq!(bearer(&headers(&["Bearer abc"])), Some("abc"));
        assert_eq!(bearer(&headers(&["bearer  abc "])), Some("abc"));
        assert_eq!(bearer(&headers(&["Basic abc"])), None);
        assert_eq!(bearer(&headers(&["Bearer"])), None);
        assert_eq!(bearer(&headers(&["Bearer "])), None);
        assert_eq!(bearer(&headers(&["Bearer a", "Bearer b"])), None);
        assert_eq!(bearer(&headers(&[])), None);
    }
}
