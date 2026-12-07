//! GitHub's OAuth device flow, as plain values: the requests to send and
//! what GitHub's answers mean. No network here; [`super::flow`] sends them.
//!
//! 1. `POST https://github.com/login/device/code` (`client_id`, `scope`)
//!    gives a `device_code` (secret), a `user_code` (shown), a
//!    `verification_uri`, `expires_in` and `interval`.
//! 2. `POST https://github.com/login/oauth/access_token` (`client_id`,
//!    `device_code`, `grant_type`) no faster than `interval`, until it gives
//!    a token or an error other than `authorization_pending`/`slow_down`.
//!    GitHub answers HTTP 200 either way.
//!
//! Answers are parsed tolerantly: unknown fields are ignored, and anything
//! unexpected is a failure with one plain sentence.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

use crate::error::{AppError, AppResult};
use crate::secrets::Secret;
use crate::t3::remote::http::{HttpRequest, HttpResponse};

/// The client id of PR Status's GitHub OAuth App. Public, not a secret.
///
/// PUT THE CLIENT ID HERE once the OAuth App is registered at GitHub
/// (Settings → Developer settings → OAuth Apps, with "Enable Device Flow"
/// ticked), e.g. `"Ov23li..."`. While it is empty, "Sign in with GitHub" is
/// not offered (`AppInfo::github_sign_in` is false). A build can also set
/// it without editing this file: `PR_STATUS_GITHUB_CLIENT_ID=<id>` in the
/// environment of `cargo build` / `tauri build` wins over this constant.
pub const CLIENT_ID: &str = "";

pub const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
pub const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
/// Used to check a new token works before it is kept.
pub const USER_URL: &str = "https://api.github.com/user";
const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The scope asked for: the app merges and comments as the user, and may
/// track private repositories.
pub const SCOPE: &str = "repo";

/// GitHub's own minimum when it names none.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);
/// What `slow_down` adds to the interval when it names no new one.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);
/// Never wait longer than this between polls, whatever GitHub says.
const MAX_INTERVAL: Duration = Duration::from_secs(60);
/// A code is never kept longer than this, whatever GitHub says.
const MAX_EXPIRES_IN: Duration = Duration::from_secs(30 * 60);

pub const MSG_NOT_SET_UP: &str = "Sign in with GitHub is not set up in this build of PR Status.";
pub const MSG_EXPIRED: &str =
    "The sign-in code ran out before it was approved. Start again to get a new code.";
pub const MSG_DENIED: &str =
    "The sign-in was refused at GitHub. Start again if that was a mistake.";
pub const MSG_FLOW_DISABLED: &str = "GitHub does not allow this app to sign in with a code. \
     Turn on \"Enable Device Flow\" in the OAuth App's settings at GitHub.";
pub const MSG_BAD_CLIENT: &str = "GitHub does not recognise this build's client id. \
     Check the OAuth App's client id this build was made with.";
pub const MSG_UNEXPECTED: &str =
    "GitHub gave an answer PR Status does not understand. Try signing in again.";
pub const MSG_BAD_PAGE: &str = "GitHub sent PR Status to a page that is not on github.com, so the sign-in was stopped. Try again.";
pub const MSG_NO_REPO_SCOPE: &str = "GitHub granted less access than PR Status needs (the repo \
     scope), so the sign-in was not kept. Sign in again and approve the access it asks for.";
pub const MSG_TOKEN_REFUSED: &str =
    "GitHub did not accept the new sign-in, so it was not kept. Try signing in again.";
pub const MSG_UNREACHABLE: &str =
    "GitHub could not be reached. Check your connection and try again.";

/// The effective client id: the build's `PR_STATUS_GITHUB_CLIENT_ID` when
/// set and not blank, else [`CLIENT_ID`]; `None` when both are blank.
pub fn client_id() -> Option<&'static str> {
    pick_client_id(option_env!("PR_STATUS_GITHUB_CLIENT_ID"), CLIENT_ID)
}

fn pick_client_id(
    from_build: Option<&'static str>,
    constant: &'static str,
) -> Option<&'static str> {
    from_build
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .or_else(|| Some(constant.trim()).filter(|id| !id.is_empty()))
}

fn form_post(url: &str, fields: &[(&str, &str)]) -> HttpRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    HttpRequest::post(url, "application/x-www-form-urlencoded", body)
}

/// Step 1: ask for a code.
pub fn device_code_request(client_id: &str) -> HttpRequest {
    form_post(
        DEVICE_CODE_URL,
        &[("client_id", client_id), ("scope", SCOPE)],
    )
}

/// Step 2: ask whether the user has approved. The body holds the device
/// code; `HttpRequest`'s `Debug` never shows it.
pub fn token_request(client_id: &str, device_code: &Secret) -> HttpRequest {
    form_post(
        TOKEN_URL,
        &[
            ("client_id", client_id),
            ("device_code", device_code.expose()),
            ("grant_type", GRANT_TYPE),
        ],
    )
}

/// Checks a token works: who it belongs to.
pub fn user_request(token: &Secret) -> HttpRequest {
    let mut req = HttpRequest::get(USER_URL);
    req.set_header("accept", "application/vnd.github+json".into());
    req.set_header("authorization", format!("Bearer {}", token.expose()));
    req
}

/// A code to show the user, and what is needed to poll for its approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub device_code: Secret,
    pub user_code: String,
    /// Always `https://github.com/...`.
    pub verification_url: String,
    pub expires_in: Duration,
    pub expires_at: DateTime<Utc>,
    pub interval: Duration,
}

#[derive(Deserialize)]
struct DeviceCodeBody {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<u64>,
    interval: Option<u64>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct TokenBody {
    access_token: Option<String>,
    scope: Option<String>,
    error: Option<String>,
    interval: Option<u64>,
}

/// Reads GitHub's answer to [`device_code_request`].
pub fn parse_device_code(res: &HttpResponse, now: DateTime<Utc>) -> AppResult<DeviceCode> {
    let body: Option<DeviceCodeBody> = serde_json::from_str(&res.body).ok();
    let Some(body) = body else {
        log::warn!(
            "github sign-in: unreadable device code answer (HTTP {})",
            res.status
        );
        return Err(failure(MSG_UNEXPECTED));
    };
    if let Some(error) = body.error.as_deref() {
        log::warn!("github sign-in: device code refused ({error})");
        return Err(failure(error_message(error)));
    }
    let (Some(device_code), Some(user_code), Some(page), Some(expires_in)) = (
        body.device_code.filter(|s| !s.trim().is_empty()),
        body.user_code
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        body.verification_uri,
        body.expires_in.filter(|&s| s > 0),
    ) else {
        log::warn!(
            "github sign-in: device code answer lacks fields (HTTP {})",
            res.status
        );
        return Err(failure(MSG_UNEXPECTED));
    };
    if !res.is_success() {
        return Err(failure(MSG_UNEXPECTED));
    }
    let verification_url = github_page(&page).ok_or_else(|| failure(MSG_BAD_PAGE))?;
    let expires_in = Duration::from_secs(expires_in).min(MAX_EXPIRES_IN);
    let expires_at =
        now + chrono::Duration::from_std(expires_in).map_err(|_| failure(MSG_UNEXPECTED))?;
    Ok(DeviceCode {
        device_code: Secret::new(device_code.trim()),
        user_code,
        verification_url,
        expires_in,
        expires_at,
        interval: body
            .interval
            .map(Duration::from_secs)
            .unwrap_or(DEFAULT_INTERVAL)
            .clamp(Duration::from_secs(1), MAX_INTERVAL),
    })
}

/// `page` when it is a page on `https://github.com/` (no other host, port
/// or user info), normalised.
pub fn github_page(page: &str) -> Option<String> {
    let url = Url::parse(page.trim()).ok()?;
    let ok = url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    ok.then(|| url.to_string())
}

/// What one poll found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    /// The user approved. `scope` is what GitHub granted.
    Granted { token: Secret, scope: String },
    /// Not yet approved: ask again after the interval.
    Pending,
    /// Asking too often: wait at least this long between polls from now on.
    SlowDown(Duration),
    /// The sign-in is over; the sentence says why.
    Failed(String),
}

/// Reads GitHub's answer to [`token_request`]. `interval` is the current
/// one, for `slow_down`.
pub fn parse_token_answer(res: &HttpResponse, interval: Duration) -> Poll {
    let Ok(body) = serde_json::from_str::<TokenBody>(&res.body) else {
        log::warn!(
            "github sign-in: unreadable token answer (HTTP {})",
            res.status
        );
        return Poll::Failed(MSG_UNEXPECTED.to_owned());
    };
    if let Some(error) = body.error.as_deref() {
        return match error {
            "authorization_pending" => Poll::Pending,
            "slow_down" => {
                let asked = body.interval.map(Duration::from_secs);
                let next = asked
                    .filter(|&i| i > interval)
                    .unwrap_or(interval + SLOW_DOWN_STEP);
                Poll::SlowDown(next.min(MAX_INTERVAL))
            }
            other => {
                log::info!("github sign-in: ended by GitHub ({other})");
                Poll::Failed(error_message(other).to_owned())
            }
        };
    }
    match body.access_token.filter(|t| !t.trim().is_empty()) {
        Some(token) if res.is_success() => Poll::Granted {
            token: Secret::new(token.trim()),
            scope: body.scope.unwrap_or_default(),
        },
        _ => {
            log::warn!(
                "github sign-in: token answer has no token (HTTP {})",
                res.status
            );
            Poll::Failed(MSG_UNEXPECTED.to_owned())
        }
    }
}

/// True when the granted scopes (comma or space separated) include `repo`.
pub fn has_repo_scope(scope: &str) -> bool {
    scope.split([',', ' ']).map(str::trim).any(|s| s == SCOPE)
}

/// Reads GitHub's answer to [`user_request`]: Ok when the token works.
pub fn check_user_answer(res: &HttpResponse) -> AppResult<()> {
    if res.is_success() {
        Ok(())
    } else {
        log::warn!(
            "github sign-in: the new token was refused (HTTP {})",
            res.status
        );
        Err(failure(MSG_TOKEN_REFUSED))
    }
}

fn error_message(error: &str) -> &'static str {
    match error {
        "expired_token" => MSG_EXPIRED,
        "access_denied" => MSG_DENIED,
        "device_flow_disabled" => MSG_FLOW_DISABLED,
        "incorrect_client_credentials" => MSG_BAD_CLIENT,
        _ => MSG_UNEXPECTED,
    }
}

pub(crate) fn failure(message: &str) -> AppError {
    AppError::Other(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::t3::remote::http::Method;
    use pretty_assertions::assert_eq;

    fn answer(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        }
    }

    fn now() -> DateTime<Utc> {
        "2026-01-01T00:00:00Z".parse().unwrap()
    }

    #[test]
    fn client_id_prefers_the_build_setting_and_ignores_blanks() {
        assert_eq!(pick_client_id(None, ""), None);
        assert_eq!(pick_client_id(Some("  "), " "), None);
        assert_eq!(
            pick_client_id(Some(" from-build "), "const"),
            Some("from-build")
        );
        assert_eq!(pick_client_id(Some(""), "const"), Some("const"));
        assert_eq!(pick_client_id(None, "const"), Some("const"));
    }

    #[test]
    fn requests_are_forms_to_github_and_hide_the_device_code() {
        let req = device_code_request("client-1");
        assert_eq!(req.method, Method::Post);
        assert_eq!(req.url, DEVICE_CODE_URL);
        assert_eq!(req.body.as_deref(), Some("client_id=client-1&scope=repo"));
        assert_eq!(req.header("accept"), Some("application/json"));
        assert_eq!(
            req.header("content-type"),
            Some("application/x-www-form-urlencoded")
        );

        let req = token_request("client-1", &Secret::new("dev code"));
        assert_eq!(req.url, TOKEN_URL);
        assert_eq!(
            req.body.as_deref(),
            Some(
                "client_id=client-1&device_code=dev+code&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
            )
        );
        assert!(!format!("{req:?}").contains("dev"));

        let req = user_request(&Secret::new("tok"));
        assert_eq!(req.method, Method::Get);
        assert_eq!(req.url, USER_URL);
        assert_eq!(req.header("authorization"), Some("Bearer tok"));
        assert!(!format!("{req:?}").contains("tok"));
    }

    #[test]
    fn reads_a_device_code() {
        let res = answer(
            200,
            r#"{"device_code":"dc-1","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5,"extra":true}"#,
        );
        let code = parse_device_code(&res, now()).unwrap();
        assert_eq!(code.device_code.expose(), "dc-1");
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert_eq!(code.verification_url, "https://github.com/login/device");
        assert_eq!(code.expires_in, Duration::from_secs(900));
        assert_eq!(
            code.expires_at,
            "2026-01-01T00:15:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert_eq!(code.interval, Duration::from_secs(5));
        assert!(!format!("{code:?}").contains("dc-1"));
    }

    #[test]
    fn a_device_code_without_interval_uses_five_seconds() {
        let res = answer(
            200,
            r#"{"device_code":"d","user_code":"U","verification_uri":"https://github.com/login/device","expires_in":900}"#,
        );
        assert_eq!(
            parse_device_code(&res, now()).unwrap().interval,
            DEFAULT_INTERVAL
        );
    }

    #[test]
    fn refuses_a_page_off_github() {
        for page in [
            "https://evil.example/login/device",
            "http://github.com/login/device",
            "https://github.com.evil.example/x",
            "https://user@github.com/login/device",
            "https://github.com:8443/login/device",
            "not a url",
        ] {
            let body = format!(
                r#"{{"device_code":"d","user_code":"U","verification_uri":"{page}","expires_in":900}}"#
            );
            let err = parse_device_code(&answer(200, &body), now()).unwrap_err();
            assert_eq!(err.to_string(), MSG_BAD_PAGE, "{page}");
        }
    }

    #[test]
    fn device_code_errors_are_plain_sentences() {
        let cases = [
            (r#"{"error":"device_flow_disabled"}"#, MSG_FLOW_DISABLED),
            (
                r#"{"error":"incorrect_client_credentials"}"#,
                MSG_BAD_CLIENT,
            ),
            (r#"{"error":"something_new"}"#, MSG_UNEXPECTED),
            (r#"<html>"#, MSG_UNEXPECTED),
            (r#"{"user_code":"U"}"#, MSG_UNEXPECTED),
        ];
        for (body, want) in cases {
            let err = parse_device_code(&answer(200, body), now()).unwrap_err();
            assert_eq!(err.to_string(), want, "{body}");
        }
        let full = r#"{"device_code":"d","user_code":"U","verification_uri":"https://github.com/login/device","expires_in":900}"#;
        assert!(parse_device_code(&answer(500, full), now()).is_err());
    }

    #[test]
    fn reads_every_poll_answer() {
        let i = Duration::from_secs(5);
        let poll = |body: &str| parse_token_answer(&answer(200, body), i);
        assert_eq!(
            poll(r#"{"access_token":"gho_x","token_type":"bearer","scope":"repo"}"#),
            Poll::Granted {
                token: Secret::new("gho_x"),
                scope: "repo".into()
            }
        );
        assert_eq!(poll(r#"{"error":"authorization_pending"}"#), Poll::Pending);
        assert_eq!(
            poll(r#"{"error":"slow_down"}"#),
            Poll::SlowDown(Duration::from_secs(10))
        );
        assert_eq!(
            poll(r#"{"error":"slow_down","interval":15}"#),
            Poll::SlowDown(Duration::from_secs(15))
        );
        // An interval no longer than the current one still slows down.
        assert_eq!(
            poll(r#"{"error":"slow_down","interval":2}"#),
            Poll::SlowDown(Duration::from_secs(10))
        );
        for (error, want) in [
            ("expired_token", MSG_EXPIRED),
            ("access_denied", MSG_DENIED),
            ("device_flow_disabled", MSG_FLOW_DISABLED),
            ("incorrect_client_credentials", MSG_BAD_CLIENT),
            ("unsupported_grant_type", MSG_UNEXPECTED),
            ("incorrect_device_code", MSG_UNEXPECTED),
            ("brand_new_error", MSG_UNEXPECTED),
        ] {
            let body = format!(r#"{{"error":"{error}","error_description":"x"}}"#);
            assert_eq!(poll(&body), Poll::Failed(want.into()), "{error}");
        }
        assert_eq!(poll("{}"), Poll::Failed(MSG_UNEXPECTED.into()));
        assert_eq!(poll("nonsense"), Poll::Failed(MSG_UNEXPECTED.into()));
        assert_eq!(
            poll(r#"{"access_token":"  "}"#),
            Poll::Failed(MSG_UNEXPECTED.into())
        );
    }

    #[test]
    fn the_repo_scope_must_be_granted() {
        assert!(has_repo_scope("repo"));
        assert!(has_repo_scope("read:org,repo"));
        assert!(has_repo_scope("gist repo"));
        assert!(!has_repo_scope("public_repo"));
        assert!(!has_repo_scope("repo:status"));
        assert!(!has_repo_scope(""));
    }

    #[test]
    fn a_token_works_when_github_says_who_it_is() {
        assert!(check_user_answer(&answer(200, r#"{"login":"someone"}"#)).is_ok());
        let err = check_user_answer(&answer(401, "{}")).unwrap_err();
        assert_eq!(err.to_string(), MSG_TOKEN_REFUSED);
    }
}
