//! Every request to Google goes through here: the host is checked against
//! [`ALLOWED_HOSTS`] before anything is sent, and each answer is sorted
//! into what it means for a read ([`ReadError`]).
//!
//! The door itself is `t3::remote::http` ([`RemoteHttp`]): it follows no
//! redirect, gives up after a timeout and refuses an answer larger than a
//! few megabytes.

use url::Url;

use crate::error::{AppError, AppResult};
use crate::secrets::Secret;
use crate::t3::remote::http::{HttpError, HttpRequest, HttpResponse, RemoteHttp};

/// The only hosts PR Status talks to for Google, always over https.
pub const ALLOWED_HOSTS: [&str; 4] = [
    "accounts.google.com",
    "oauth2.googleapis.com",
    "meet.googleapis.com",
    "www.googleapis.com",
];

pub const MSG_NOT_GOOGLE: &str =
    "PR Status only talks to Google's own addresses, so that request was not sent.";
pub const MSG_UNREACHABLE: &str = "Google could not be reached. Check your connection.";
pub const MSG_UNREADABLE: &str = "Google's answer could not be read.";
pub const MSG_TOKEN_REFUSED: &str =
    "Google did not accept the sign-in just now. PR Status will try again later.";
pub const MSG_RATE_LIMITED: &str =
    "Google asked PR Status to slow down. It will read meetings again later.";
pub const MSG_GOOGLE_DOWN: &str =
    "Google could not answer just now. PR Status will try again later.";

/// Refuses `url` unless it is https on one of [`ALLOWED_HOSTS`], on the
/// default port, with no user name or password.
pub fn check_url(url: &str) -> AppResult<()> {
    let allowed = Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
            && u.host_str().is_some_and(|h| ALLOWED_HOSTS.contains(&h))
    });
    if allowed {
        Ok(())
    } else {
        Err(AppError::Other(MSG_NOT_GOOGLE.into()))
    }
}

/// Sends `request` once its host is checked. No answer, or one that could
/// not be read, is one plain sentence.
pub async fn send<H: RemoteHttp>(http: &H, request: HttpRequest) -> AppResult<HttpResponse> {
    check_url(&request.url)?;
    http.send(request).await.map_err(|e| match e {
        HttpError::Unreachable(why) => {
            log::debug!("google: no answer ({why})");
            AppError::Other(MSG_UNREACHABLE.into())
        }
        HttpError::Other(why) => {
            log::debug!("google: the answer could not be read ({why})");
            AppError::Other(MSG_UNREADABLE.into())
        }
    })
}

/// Why a read of one thing gave nothing.
#[derive(Debug)]
pub enum ReadError {
    /// Ends the whole call: no answer, Google too busy or failing.
    Stop(AppError),
    /// Google refused the access token (401): it is dropped, and the call
    /// ends.
    SignInRefused,
    /// Not there, or not ours to read (403, 404).
    Gone,
    /// Anything else: an answer PR Status does not understand.
    Odd,
}

/// What an answer's status means for a read; `None` when it worked.
pub fn classify(response: &HttpResponse) -> Option<ReadError> {
    match response.status {
        200..=299 => None,
        401 => Some(ReadError::SignInRefused),
        429 => Some(ReadError::Stop(AppError::Other(MSG_RATE_LIMITED.into()))),
        // Google's APIs also say "too many requests" with a 403.
        403 if is_rate_limit(&response.body) => {
            Some(ReadError::Stop(AppError::Other(MSG_RATE_LIMITED.into())))
        }
        403 | 404 => Some(ReadError::Gone),
        500..=599 => Some(ReadError::Stop(AppError::Other(MSG_GOOGLE_DOWN.into()))),
        _ => Some(ReadError::Odd),
    }
}

fn is_rate_limit(body: &str) -> bool {
    [
        "rateLimitExceeded",
        "userRateLimitExceeded",
        "RESOURCE_EXHAUSTED",
    ]
    .iter()
    .any(|reason| body.contains(reason))
}

/// Reads `url` with the access token, accepting `accept`, and returns the
/// body of an answer that worked.
pub async fn read<H: RemoteHttp>(
    http: &H,
    url: String,
    token: &Secret,
    accept: &str,
) -> Result<String, ReadError> {
    let mut request = HttpRequest::get(url);
    request.set_header("accept", accept.to_owned());
    request.set_header("authorization", format!("Bearer {}", token.expose()));
    let response = match send(http, request).await {
        Ok(response) => response,
        // An answer that came but could not be read (too large, not text)
        // is about this one thing: it is skipped and the call goes on, so
        // one oversized document never holds up every newer meeting.
        Err(AppError::Other(why)) if why == MSG_UNREADABLE => return Err(ReadError::Odd),
        Err(e) => return Err(ReadError::Stop(e)),
    };
    match classify(&response) {
        None => Ok(response.body),
        Some(failure) => {
            log::debug!(
                "google: a read was answered with status {}",
                response.status
            );
            Err(failure)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::t3::remote::fake::{FakeHttp, json_response};
    use crate::t3::remote::http::Method;
    use pretty_assertions::assert_eq;

    #[test]
    fn only_googles_own_hosts_over_https_are_allowed() {
        for ok in [
            "https://accounts.google.com/o/oauth2/v2/auth?x=1",
            "https://oauth2.googleapis.com/token",
            "https://oauth2.googleapis.com/revoke",
            "https://meet.googleapis.com/v2/conferenceRecords",
            "https://www.googleapis.com/drive/v3/files/abc/export?mimeType=text/plain",
            "https://MEET.googleapis.com/v2/spaces/x",
            "https://meet.googleapis.com:443/v2/spaces/x",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://meet.googleapis.com/v2/conferenceRecords",
            "https://meet.googleapis.com.evil.example.com/v2/x",
            "https://evil.example.com/meet.googleapis.com",
            "https://docs.google.com/document/d/abc",
            "https://googleapis.com/x",
            "https://user:pw@meet.googleapis.com/v2/x",
            "https://meet.googleapis.com:8443/v2/x",
            "https://127.0.0.1/v2/x",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert_eq!(
                check_url(bad).unwrap_err().to_string(),
                MSG_NOT_GOOGLE,
                "{bad}"
            );
        }
    }

    #[tokio::test]
    async fn a_request_elsewhere_is_never_sent() {
        let http = FakeHttp::new();
        http.on(Method::Get, "/x", |_| {
            Ok(json_response(200, serde_json::json!({})))
        });
        let err = send(&http, HttpRequest::get("https://evil.example.com/x"))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_NOT_GOOGLE);
        let err = read(
            &http,
            "http://meet.googleapis.com/x".into(),
            &Secret::new("ya29.t"),
            "application/json",
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ReadError::Stop(e) if e.to_string() == MSG_NOT_GOOGLE));
        assert!(http.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_token_goes_only_in_the_authorization_header() {
        let http = FakeHttp::new();
        http.on(Method::Get, "/v2/spaces/s1", |req| {
            assert_eq!(req.header("authorization"), Some("Bearer ya29.t"));
            assert_eq!(req.header("accept"), Some("application/json"));
            Ok(json_response(200, serde_json::json!({"ok": true})))
        });
        let body = read(
            &http,
            "https://meet.googleapis.com/v2/spaces/s1".into(),
            &Secret::new("ya29.t"),
            "application/json",
        )
        .await
        .unwrap();
        assert_eq!(body, r#"{"ok":true}"#);
        let sent = http.sent.lock().unwrap();
        assert!(!sent[0].url.contains("ya29"));
        assert!(!format!("{:?}", sent[0]).contains("ya29"));
    }

    #[tokio::test]
    async fn no_answer_is_one_plain_sentence() {
        let http = FakeHttp::new();
        http.on(Method::Get, "/v2/a", |_| {
            Err(HttpError::Unreachable("dns".into()))
        });
        http.on(Method::Get, "/v2/b", |_| {
            Err(HttpError::Other("tls".into()))
        });
        let token = Secret::new("t");
        let err = read(
            &http,
            "https://meet.googleapis.com/v2/a".to_owned(),
            &token,
            "application/json",
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ReadError::Stop(e) if e.to_string() == MSG_UNREACHABLE));
        // An answer that could not be read ends only that one read.
        let err = read(
            &http,
            "https://meet.googleapis.com/v2/b".to_owned(),
            &token,
            "application/json",
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ReadError::Odd));
        let sent = send(
            &http,
            HttpRequest::get("https://meet.googleapis.com/v2/b".to_owned()),
        )
        .await
        .unwrap_err();
        assert_eq!(sent.to_string(), MSG_UNREADABLE);
    }

    #[test]
    fn statuses_are_sorted_by_what_they_mean_for_a_read() {
        let answer = |status: u16, body: &str| HttpResponse {
            status,
            headers: vec![],
            body: body.into(),
        };
        let kind = |r: Option<ReadError>| match r {
            None => "ok".to_owned(),
            Some(ReadError::Stop(e)) => format!("stop: {e}"),
            Some(ReadError::SignInRefused) => "sign-in".into(),
            Some(ReadError::Gone) => "gone".into(),
            Some(ReadError::Odd) => "odd".into(),
        };
        assert_eq!(kind(classify(&answer(200, ""))), "ok");
        assert_eq!(kind(classify(&answer(401, ""))), "sign-in");
        assert_eq!(
            kind(classify(&answer(429, ""))),
            format!("stop: {MSG_RATE_LIMITED}")
        );
        assert_eq!(
            kind(classify(&answer(
                403,
                r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#
            ))),
            format!("stop: {MSG_RATE_LIMITED}")
        );
        assert_eq!(
            kind(classify(&answer(
                403,
                r#"{"error":{"status":"PERMISSION_DENIED"}}"#
            ))),
            "gone"
        );
        assert_eq!(kind(classify(&answer(404, ""))), "gone");
        assert_eq!(
            kind(classify(&answer(503, ""))),
            format!("stop: {MSG_GOOGLE_DOWN}")
        );
        assert_eq!(kind(classify(&answer(400, ""))), "odd");
        assert_eq!(kind(classify(&answer(302, ""))), "odd");
    }
}
