//! "Sign in with GitHub" and browser sessions: `/auth/login`,
//! `/auth/callback` and `/auth/logout`.
//!
//! Signing in tells the service who someone is, and nothing more: the
//! GitHub App behind it has no permissions, and the token GitHub hands
//! over is revoked as soon as the login has been read. Only a login on the
//! register's own list gets a session.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::TimeDelta;
use decisions_core::api::{ApiError, ErrorCode};
use decisions_core::ids::Login;
use decisions_register::{PRELOGIN_LIFETIME, PreLogin, SESSION_LIFETIME, is_random_id, random_id};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::app::{AppState, now, refuse};
use crate::config::SignInConfig;
use crate::github::{AUTHORIZE_URL, GithubUser, SignInApi};

/// Starts a sign-in.
pub const LOGIN_PATH: &str = "/auth/login";
/// Where GitHub sends the browser back to.
pub const CALLBACK_PATH: &str = "/auth/callback";
/// Ends this browser's session.
pub const LOGOUT_PATH: &str = "/auth/logout";

/// Holds the id of a sign-in under way. `__Host-`: only this exact host,
/// over HTTPS, can set it, not a sibling subdomain.
pub const PRELOGIN_COOKIE: &str = "__Host-decisions_prelogin";
/// Holds the id of a session.
pub const SESSION_COOKIE: &str = "__Host-decisions_session";

/// Where a finished sign-in ends. Fixed: no request can choose where the
/// browser is sent.
pub const SIGNED_IN: &str = "/";

/// Sign-in, when configured: its settings and GitHub.
pub struct SignIn {
    /// The checked configuration.
    pub config: SignInConfig,
    /// GitHub, or a stand-in for it.
    pub github: Arc<dyn SignInApi>,
}

/// A `__Host-` cookie: `Secure`, `Path=/` and no `Domain`, or browsers
/// refuse it. `HttpOnly` keeps it from the page's scripts. `SameSite=Lax`
/// still sends it on the way back from github.com, which `Strict` would
/// not.
fn set_cookie(name: &str, value: &str, max_age: TimeDelta) -> Option<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        max_age.num_seconds()
    ))
    .ok()
}

fn clear_cookie(name: &str) -> Option<HeaderValue> {
    set_cookie(name, "", TimeDelta::zero())
}

/// The id in cookie `name`, if the request carries one shaped like ours.
pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value)
        .filter(|value| is_random_id(value))
}

/// One `Origin` header, byte for byte the service's own. Browsers send it
/// on every POST, PUT, PATCH and DELETE; a request without one is not from
/// the page, and a page on any other site cannot fake it.
pub(crate) fn same_origin(signin: &SignIn, headers: &HeaderMap) -> Result<(), ApiError> {
    let mut values = headers.get_all(header::ORIGIN).iter();
    match (values.next(), values.next()) {
        (Some(origin), None) if origin.as_bytes() == signin.config.origin.as_bytes() => Ok(()),
        _ => Err(ApiError::new(
            ErrorCode::NotAllowed,
            "This request must come from the register's own page.",
        )),
    }
}

fn with_cookies(
    mut response: Response,
    cookies: impl IntoIterator<Item = Option<HeaderValue>>,
) -> Response {
    for cookie in cookies.into_iter().flatten() {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

/// A page that stands by itself: no script, no style sheet, nothing loaded.
fn page(status: StatusCode, title: &str, text: &str) -> Response {
    let mut response = (
        status,
        Html(format!(
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title}</title><h1>{title}</h1><p>{text}</p></html>"
        )),
    )
        .into_response();
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    response
}

fn off() -> Response {
    refuse(ApiError::not_found("sign-in on this service"))
}

/// Counts a sign-in attempt against the client's address.
fn limited(state: &AppState, request: &Parts) -> Result<(), ApiError> {
    state
        .sign_in_limit
        .check(&state.client_key(request), Instant::now())
        .map_err(ApiError::rate_limited)
}

/// `GET /auth/login`: remember a fresh `state` and PKCE verifier under a
/// random id, hand the browser that id in a cookie, and send it to GitHub.
/// No scopes are asked for: a GitHub App's user token has none, and this
/// App has no permissions.
///
/// The state and verifier stay in the database, not in a signed cookie: a
/// row can be removed when it is used, which a cookie cannot, and there is
/// no signing key to keep.
pub async fn login(State(state): State<Arc<AppState>>, request: Request) -> Response {
    let Some(signin) = state.signin() else {
        return off();
    };
    let (parts, _) = request.into_parts();
    if let Err(error) = limited(&state, &parts) {
        return refuse(error);
    }
    let ids = random_id().and_then(|id| {
        Ok((
            id,
            PreLogin {
                state: random_id()?,
                verifier: random_id()?,
            },
        ))
    });
    let (id, prelogin) = match ids {
        Ok(ids) => ids,
        Err(error) => return refuse(error),
    };
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(prelogin.verifier.as_bytes()));
    let query = serde_urlencoded::to_string([
        ("client_id", signin.config.client_id.as_str()),
        ("redirect_uri", signin.config.redirect_uri().as_str()),
        ("state", prelogin.state.as_str()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ])
    .unwrap_or_default();
    let cookie = set_cookie(PRELOGIN_COOKIE, &id, PRELOGIN_LIFETIME);
    let begun = state
        .run(move |register| register.begin_sign_in(&id, &prelogin, now()))
        .await
        .and_then(|begun| begun);
    if let Err(error) = begun {
        return refuse(error);
    }
    with_cookies(
        Redirect::to(&format!("{AUTHORIZE_URL}?{query}")).into_response(),
        [cookie],
    )
}

/// What GitHub sends back. Anything else in the query, GitHub's own
/// `error` and `error_description` among it, is ignored and never echoed.
#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

/// How a callback ended, when it did not end in a session.
enum Stopped {
    /// GitHub knows the person, the list does not.
    NotOnTheList,
    /// Anything else. The reason is for the log only: it never quotes a
    /// code, a token, a cookie or GitHub's free text.
    Failed(String),
}

impl From<&str> for Stopped {
    fn from(reason: &str) -> Self {
        Stopped::Failed(reason.to_owned())
    }
}

impl From<ApiError> for Stopped {
    fn from(error: ApiError) -> Self {
        Stopped::Failed(format!("the register refused: {}", error.code))
    }
}

/// `GET /auth/callback`: finish the sign-in. The pre-login cookie is
/// cleared whatever happens. A person on the list gets a session and is
/// sent to the page; anyone else gets a plain page that tells them only
/// that.
pub async fn callback(
    State(state): State<Arc<AppState>>,
    query: Result<Query<CallbackQuery>, QueryRejection>,
    request: Request,
) -> Response {
    let Some(signin) = state.signin() else {
        return off();
    };
    let (parts, _) = request.into_parts();
    if let Err(error) = limited(&state, &parts) {
        return refuse(error);
    }
    let query = query.ok().map(|Query(query)| query);
    let clear = clear_cookie(PRELOGIN_COOKIE);
    match complete(&state, signin, &parts.headers, query).await {
        Ok(session_id) => {
            tracing::info!("signed in");
            let session = set_cookie(SESSION_COOKIE, &session_id, SESSION_LIFETIME);
            with_cookies(Redirect::to(SIGNED_IN).into_response(), [clear, session])
        }
        Err(Stopped::NotOnTheList) => {
            tracing::warn!("sign-in refused: the login is not on the list");
            with_cookies(
                page(
                    StatusCode::FORBIDDEN,
                    "Not on the list",
                    "This GitHub account is not on the list of people who may use this register. Ask whoever runs it to add you.",
                ),
                [clear],
            )
        }
        Err(Stopped::Failed(reason)) => {
            tracing::warn!(%reason, "sign-in failed");
            with_cookies(
                page(
                    StatusCode::BAD_REQUEST,
                    "Sign-in did not work",
                    "Nothing was changed. Go back and try signing in again.",
                ),
                [clear],
            )
        }
    }
}

/// The steps of a callback, in order. The new session's id when all pass.
async fn complete(
    state: &Arc<AppState>,
    signin: &SignIn,
    headers: &HeaderMap,
    query: Option<CallbackQuery>,
) -> Result<String, Stopped> {
    let id = cookie(headers, PRELOGIN_COOKIE)
        .ok_or("no pre-login cookie")?
        .to_owned();
    // Looked up with a read first: a made-up cookie must not cost a write.
    let lookup = id.clone();
    if !state
        .run(move |register| register.has_sign_in(&lookup))
        .await?
    {
        return Err("the pre-login is unknown, used or expired".into());
    }
    // Taken before anything else is checked, so each pre-login is tried
    // once, whatever this callback carries.
    let prelogin = state
        .run(move |register| register.take_sign_in(&id, now()))
        .await??
        .ok_or("the pre-login is unknown, used or expired")?;
    let query = query.ok_or("the callback's query is malformed")?;
    // A plain comparison is safe: a pre-login is gone after one try, so
    // there is no second guess to time.
    if query.state.as_deref() != Some(prelogin.state.as_str()) {
        return Err("state does not match the pre-login".into());
    }
    let code = query
        .code
        .filter(|code| is_code(code))
        .ok_or("no code, or not one GitHub would send")?;

    // A task of its own, so the token is revoked even if this request is
    // dropped meanwhile: the browser leaving, or the request timing out.
    let github = signin.github.clone();
    let user = tokio::spawn(async move { identify(&*github, &code, &prelogin.verifier).await })
        .await
        .map_err(|_| Stopped::from("the GitHub task did not finish"))??;
    if user.id <= 0 {
        return Err("GitHub's user has no usable id".into());
    }
    let login = Login::parse(&user.login).map_err(|_| "GitHub's user has no usable login")?;

    let session_id = random_id()?;
    let cookie_id = session_id.clone();
    let replacing = cookie(headers, SESSION_COOKIE).map(String::from);
    let on_the_list = state
        .run(move |register| {
            register.create_session(&cookie_id, &login, replacing.as_deref(), now())
        })
        .await??;
    match on_the_list {
        Some(_) => Ok(session_id),
        None => Err(Stopped::NotOnTheList),
    }
}

/// Exchange the code, read whose token it is, and revoke the token.
async fn identify(
    github: &dyn SignInApi,
    code: &str,
    verifier: &str,
) -> Result<GithubUser, Stopped> {
    let token = github
        .exchange(code, verifier)
        .await
        .map_err(|error| Stopped::Failed(format!("exchanging the code: {error}")))?;
    let user = github.user(&token).await;
    // Whether or not the user could be read, the token is not needed again.
    if let Err(error) = github.revoke(&token).await {
        tracing::warn!(%error, "revoking the sign-in token failed");
    }
    user.map_err(|error| Stopped::Failed(format!("reading the user: {error}")))
}

/// GitHub's codes are short and URL-safe. Anything else is not sent on.
fn is_code(text: &str) -> bool {
    (1..=256).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// `POST /auth/logout`: end this browser's session on the server, not only
/// its cookie. Being signed out already is fine.
pub async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let Some(signin) = state.signin() else {
        return off();
    };
    if let Err(error) = same_origin(signin, &headers) {
        return refuse(error);
    }
    if let Some(id) = cookie(&headers, SESSION_COOKIE).map(String::from) {
        let ended = state
            .run(move |register| register.end_session(&id))
            .await
            .and_then(|ended| ended);
        if let Err(error) = ended {
            return refuse(error);
        }
    }
    with_cookies(
        StatusCode::NO_CONTENT.into_response(),
        [clear_cookie(SESSION_COOKIE)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_only_a_cookie_shaped_like_an_id() {
        let id = random_id().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("other=1; {SESSION_COOKIE}={id}; more=2")).unwrap(),
        );
        assert_eq!(cookie(&headers, SESSION_COOKIE), Some(id.as_str()));
        assert_eq!(cookie(&headers, PRELOGIN_COOKIE), None);
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{SESSION_COOKIE}=short")).unwrap(),
        );
        assert_eq!(cookie(&headers, SESSION_COOKIE), None);
    }

    #[test]
    fn should_write_host_cookies_that_scripts_cannot_read() {
        let value = set_cookie(SESSION_COOKIE, "abc", SESSION_LIFETIME).unwrap();
        assert_eq!(
            value.to_str().unwrap(),
            "__Host-decisions_session=abc; Path=/; Max-Age=2592000; Secure; HttpOnly; SameSite=Lax"
        );
        let cleared = clear_cookie(PRELOGIN_COOKIE).unwrap();
        assert!(cleared.to_str().unwrap().contains("Max-Age=0"));
    }

    #[test]
    fn should_send_on_only_what_github_would_send_as_a_code() {
        assert!(is_code("0123abcDEF_-."));
        assert!(!is_code(""));
        assert!(!is_code("a b"));
        assert!(!is_code("a&client_secret=x"));
        assert!(!is_code(&"a".repeat(257)));
    }
}
