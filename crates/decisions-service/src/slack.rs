//! Slack, as far as nudges need it: open the app's direct message with a
//! person and post one message there. Behind a trait, so tests send to a
//! fake and never to Slack.
//!
//! Two calls of Slack's Web API, with the app's bot token:
//! `conversations.open` (scope `im:write`) gives the direct message's
//! channel, and `chat.postMessage` (scope `chat:write`) posts to it. No
//! other scope is used, and nothing is read from Slack.
//!
//! What matters is never sending a message twice, so every failure says
//! whether the message could have gone out. Anything that fails before
//! `chat.postMessage` is sent, or that Slack clearly refuses, did not go
//! out; a post with no clear answer may have.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use decisions_core::ids::SlackUserId;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use serde::Deserialize;

use crate::config::Secret;

/// Slack's Web API.
const API_URL: &str = "https://slack.com/api";

/// Slack answers each call with a few kilobytes. A far larger answer is not
/// Slack's, and is not read.
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long to wait after Slack says "too many" without saying how long.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(60);

/// A future a trait object can return.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why a message was not sent, or may not have been. Nothing here quotes
/// the token or the message, so it can be logged as it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlackError {
    /// The person cannot be messaged: the member ID is wrong, the account
    /// is gone or hidden, or the app may not message them. Nothing went
    /// out.
    #[error("Slack cannot reach this person: {0}")]
    Unreachable(String),
    /// Slack refused the message for another reason. Nothing went out.
    #[error("Slack refused the message: {0}")]
    Refused(String),
    /// The token is not good for this: wrong, revoked, or without a scope.
    /// Nothing went out, and nothing will until the operator fixes it.
    #[error("Slack refused the service's token: {0}")]
    Token(String),
    /// Too many calls. Nothing went out. Try again after the time given.
    #[error("Slack asks to wait {} seconds", .0.as_secs())]
    RateLimited(Duration),
    /// Slack could not be reached before anything was posted.
    #[error("could not reach Slack: {0}")]
    NotReached(String),
    /// The post got no clear answer: it may have gone out.
    #[error("Slack gave no clear answer to the post: {0}")]
    Unknown(String),
}

/// The one thing nudges ask of Slack.
pub trait SlackApi: Send + Sync {
    /// Sends `text` to the person `to`, in the app's direct message with
    /// them.
    fn send<'a>(
        &'a self,
        to: &'a SlackUserId,
        text: &'a str,
    ) -> BoxFuture<'a, Result<(), SlackError>>;
}

/// Slack itself, at its fixed address.
pub struct SlackClient {
    client: reqwest::Client,
    token: Secret,
    api_url: String,
}

impl std::fmt::Debug for SlackClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlackClient")
            .field("token", &self.token)
            .field("api_url", &self.api_url)
            .finish_non_exhaustive()
    }
}

impl SlackClient {
    /// A client that sends with the app's bot token.
    pub fn new(token: Secret) -> Result<Self, SlackError> {
        Self::at(token, API_URL)
    }

    /// Another address, for testing the calls themselves against a
    /// stand-in on this computer. Production code has no way to send the
    /// token anywhere but Slack.
    #[cfg(test)]
    pub(crate) fn with_url(token: Secret, api_url: &str) -> Result<Self, SlackError> {
        Self::at(token, api_url)
    }

    fn at(token: Secret, api_url: &str) -> Result<Self, SlackError> {
        let client = reqwest::Client::builder()
            .timeout(CALL_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            // A redirect would carry the token somewhere else. None is
            // expected, so none is followed.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("decisions-service")
            .build()
            .map_err(|error| SlackError::NotReached(error.without_url().to_string()))?;
        Ok(Self {
            client,
            token,
            api_url: api_url.to_owned(),
        })
    }

    /// Calls one method with a JSON body and reads Slack's answer. Every
    /// failure is first read as one that sent nothing; the post turns the
    /// ones that could have sent something into [`SlackError::Unknown`].
    async fn call(&self, method: &str, body: &serde_json::Value) -> Result<Answer, SlackError> {
        let response = self
            .client
            .post(format!("{}/{method}", self.api_url))
            .bearer_auth(self.token.expose())
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .json(body)
            .send()
            .await
            .map_err(|error| SlackError::NotReached(error.without_url().to_string()))?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(SlackError::RateLimited(retry_after(&response)));
        }
        if !status.is_success() {
            return Err(SlackError::NotReached(format!(
                "Slack answered HTTP {}",
                status.as_u16()
            )));
        }
        let wait = retry_after(&response);
        let body = read_body(response).await?;
        let answer: Answer = serde_json::from_slice(&body)
            .map_err(|_| SlackError::NotReached("the answer is not Slack's JSON".to_owned()))?;
        if answer.ok {
            return Ok(answer);
        }
        let code = error_code(answer.error.as_deref().unwrap_or(""));
        Err(classify(&code, wait))
    }
}

impl SlackApi for SlackClient {
    fn send<'a>(
        &'a self,
        to: &'a SlackUserId,
        text: &'a str,
    ) -> BoxFuture<'a, Result<(), SlackError>> {
        Box::pin(async move {
            // The app's own direct message with the person. Slack gives the
            // same one back each time, so it is not kept.
            let opened = self
                .call(
                    "conversations.open",
                    &serde_json::json!({ "users": to.as_str() }),
                )
                .await?;
            let channel = opened
                .channel
                .as_ref()
                .and_then(|channel| channel.get("id"))
                .and_then(serde_json::Value::as_str)
                .filter(|id| is_channel_id(id))
                .ok_or_else(|| {
                    SlackError::NotReached("conversations.open gave no channel".to_owned())
                })?;
            let posted = self
                .call(
                    "chat.postMessage",
                    &serde_json::json!({
                        "channel": channel,
                        "text": text,
                        "unfurl_links": false,
                        "unfurl_media": false,
                    }),
                )
                .await;
            match posted {
                Ok(_) => Ok(()),
                // Slack says part of the call may have run before it
                // failed: the message may have gone out.
                Err(SlackError::Refused(code)) if may_have_posted(&code) => {
                    Err(SlackError::Unknown(format!("Slack answered {code}")))
                }
                // Slack answered, and said no: nothing went out.
                Err(
                    error @ (SlackError::Unreachable(_)
                    | SlackError::Refused(_)
                    | SlackError::Token(_)
                    | SlackError::RateLimited(_)),
                ) => Err(error),
                // No clear answer to the post: it may have gone out.
                Err(SlackError::NotReached(reason) | SlackError::Unknown(reason)) => {
                    Err(SlackError::Unknown(reason))
                }
            }
        })
    }
}

/// The part of Slack's answer that is read. `channel` is an object with an
/// `id` in the answer to `conversations.open`, and the channel's id as a
/// string in the answer to `chat.postMessage`, so it is read as either.
#[derive(Debug, Deserialize)]
struct Answer {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    channel: Option<serde_json::Value>,
}

/// A Slack conversation id: capital letters and digits.
fn is_channel_id(text: &str) -> bool {
    (2..=32).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// What an error code of Slack's says about the message.
fn classify(code: &str, wait: Duration) -> SlackError {
    match code {
        "user_not_found"
        | "user_disabled"
        | "user_not_visible"
        | "users_not_found"
        | "channel_not_found"
        | "cannot_dm_bot"
        | "is_archived"
        | "not_in_channel"
        | "restricted_action"
        | "restricted_action_read_only_channel"
        | "restricted_action_non_threadable_channel"
        | "restricted_action_thread_only_channel"
        | "messages_tab_disabled" => SlackError::Unreachable(code.to_owned()),
        "invalid_auth"
        | "not_authed"
        | "token_revoked"
        | "token_expired"
        | "account_inactive"
        | "missing_scope"
        | "no_permission"
        | "not_allowed_token_type"
        | "ekm_access_denied"
        | "team_access_not_granted"
        | "org_login_required" => SlackError::Token(code.to_owned()),
        "ratelimited" | "rate_limited" => SlackError::RateLimited(wait),
        other => SlackError::Refused(other.to_owned()),
    }
}

/// Slack's error codes after which, it says, some of the call may have
/// run: from `chat.postMessage`, the message may have been posted.
fn may_have_posted(code: &str) -> bool {
    matches!(
        code,
        "internal_error" | "fatal_error" | "service_unavailable" | "request_timeout"
    )
}

/// How long Slack asks to wait, from its `Retry-After` header.
fn retry_after(response: &reqwest::Response) -> Duration {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(DEFAULT_RETRY_AFTER, |seconds| {
            Duration::from_secs(seconds.clamp(1, 3_600))
        })
}

/// The body of an answer, read up to the limit.
async fn read_body(mut response: reqwest::Response) -> Result<Vec<u8>, SlackError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(SlackError::NotReached(
            "the answer is too large to be Slack's".to_owned(),
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| SlackError::NotReached(error.without_url().to_string()))?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(SlackError::NotReached(
                "the answer is too large to be Slack's".to_owned(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Slack's error codes are short words in lower case with underscores.
/// Anything else is not repeated, not even in a log.
fn error_code(text: &str) -> String {
    let plain =
        (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if plain {
        text.to_owned()
    } else {
        "unrecognised".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::body::Bytes;
    use axum::extract::Request;
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::{IntoResponse, Response};

    use super::*;

    #[derive(Debug, Clone)]
    struct Seen {
        path: String,
        query: Option<String>,
        headers: HeaderMap,
        body: serde_json::Value,
    }

    type Answers = Arc<dyn Fn(&str) -> Response + Send + Sync>;

    /// A stand-in for Slack on a port of this computer, answering each
    /// method with `answer` and keeping what it was sent. Nothing here
    /// leaves the machine.
    async fn stand_in(answer: Answers) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |request: Request| {
            let log = log.clone();
            let answer = answer.clone();
            async move {
                let (parts, body) = request.into_parts();
                let body: Bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
                let path = parts.uri.path().to_owned();
                log.lock().unwrap().push(Seen {
                    path: path.clone(),
                    query: parts.uri.query().map(String::from),
                    headers: parts.headers,
                    body: serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null),
                });
                answer(&path)
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        (format!("http://{address}/api"), seen)
    }

    fn json(body: &'static str) -> Response {
        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
    }

    /// `conversations.open` gives D0BRUNO; `chat.postMessage` answers with
    /// `post`.
    fn opens_then(post: fn() -> Response) -> Answers {
        Arc::new(move |path: &str| {
            if path.ends_with("/conversations.open") {
                json(r#"{"ok":true,"channel":{"id":"D0BRUNO"}}"#)
            } else {
                post()
            }
        })
    }

    async fn client(answer: Answers) -> (SlackClient, Arc<Mutex<Vec<Seen>>>) {
        let (url, seen) = stand_in(answer).await;
        (
            SlackClient::with_url(Secret::new("xoxb-the-bot-token"), &url).unwrap(),
            seen,
        )
    }

    fn bruno() -> SlackUserId {
        SlackUserId::parse("U0BRUNO").unwrap()
    }

    #[tokio::test]
    async fn should_open_the_direct_message_then_post_to_it_with_the_token_in_a_header() {
        let (slack, seen) = client(opens_then(|| {
            json(r#"{"ok":true,"channel":"D0BRUNO","ts":"1.2"}"#)
        }))
        .await;
        slack
            .send(&bruno(), "*E-7* · ana expects this")
            .await
            .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].path, "/api/conversations.open");
        assert_eq!(seen[0].body, serde_json::json!({ "users": "U0BRUNO" }));
        assert_eq!(seen[1].path, "/api/chat.postMessage");
        assert_eq!(
            seen[1].body,
            serde_json::json!({
                "channel": "D0BRUNO",
                "text": "*E-7* · ana expects this",
                "unfurl_links": false,
                "unfurl_media": false,
            })
        );
        for call in seen.iter() {
            assert_eq!(call.query, None);
            assert_eq!(
                call.headers[header::AUTHORIZATION].to_str().unwrap(),
                "Bearer xoxb-the-bot-token"
            );
            assert_eq!(
                call.headers[header::CONTENT_TYPE].to_str().unwrap(),
                "application/json; charset=utf-8"
            );
            assert!(!call.body.to_string().contains("xoxb"));
        }
    }

    #[tokio::test]
    async fn should_say_a_person_cannot_be_reached_when_slack_does_not_know_them() {
        let (slack, seen) = client(Arc::new(|_: &str| {
            json(r#"{"ok":false,"error":"user_not_found"}"#)
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Unreachable("user_not_found".into()))
        );
        // Nothing was posted.
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn should_tell_a_bad_token_a_refusal_and_a_rate_limit_apart() {
        let (slack, _) = client(Arc::new(|_: &str| {
            json(r#"{"ok":false,"error":"missing_scope","needed":"im:write"}"#)
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Token("missing_scope".into()))
        );
        let (slack, _) = client(opens_then(|| {
            json(r#"{"ok":false,"error":"msg_blocks_too_long"}"#)
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Refused("msg_blocks_too_long".into()))
        );
        let (slack, _) = client(opens_then(|| {
            (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "30")]).into_response()
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::RateLimited(Duration::from_secs(30)))
        );
        let (slack, _) = client(Arc::new(|_: &str| {
            json(r#"{"ok":false,"error":"Not A <Code>"}"#)
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Refused("unrecognised".into()))
        );
    }

    #[tokio::test]
    async fn should_call_a_post_slack_may_have_half_run_unknown_and_an_open_it_failed_refused() {
        // Slack says some of the call may have run: the post may be out.
        for code in [
            r#"{"ok":false,"error":"internal_error"}"#,
            r#"{"ok":false,"error":"fatal_error"}"#,
        ] {
            let (slack, _) = client(Arc::new(move |path: &str| {
                if path.ends_with("/conversations.open") {
                    json(r#"{"ok":true,"channel":{"id":"D0BRUNO"}}"#)
                } else {
                    json(code)
                }
            }))
            .await;
            assert!(
                matches!(
                    slack.send(&bruno(), "hello").await,
                    Err(SlackError::Unknown(_))
                ),
                "{code}"
            );
        }
        // The same from opening the direct message: nothing was posted.
        let (slack, seen) = client(Arc::new(|_: &str| {
            json(r#"{"ok":false,"error":"internal_error"}"#)
        }))
        .await;
        assert_eq!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Refused("internal_error".into()))
        );
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn should_call_a_post_without_a_clear_answer_unknown_and_a_failed_open_not_sent() {
        // The post fails on Slack's side: it may have gone out.
        let (slack, _) = client(opens_then(|| StatusCode::BAD_GATEWAY.into_response())).await;
        assert!(matches!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Unknown(_))
        ));
        let (slack, _) = client(opens_then(|| json("not json"))).await;
        assert!(matches!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::Unknown(_))
        ));
        // The direct message could not be opened: nothing was posted.
        let (slack, seen) = client(Arc::new(|_: &str| {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }))
        .await;
        assert!(matches!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::NotReached(_))
        ));
        assert_eq!(seen.lock().unwrap().len(), 1);
        let (slack, _) = client(Arc::new(|_: &str| {
            json(r#"{"ok":true,"channel":{"id":"../x"}}"#)
        }))
        .await;
        assert!(matches!(
            slack.send(&bruno(), "hello").await,
            Err(SlackError::NotReached(_))
        ));
    }

    #[tokio::test]
    async fn should_follow_no_redirect_and_never_put_the_token_or_an_address_in_an_error() {
        let (slack, seen) = client(Arc::new(|_: &str| {
            (
                StatusCode::FOUND,
                [(header::LOCATION, "http://127.0.0.1:9/elsewhere")],
            )
                .into_response()
        }))
        .await;
        let error = slack.send(&bruno(), "hello").await.unwrap_err();
        assert!(matches!(error, SlackError::NotReached(_)), "{error}");
        assert_eq!(seen.lock().unwrap().len(), 1);

        // Nothing listens on port 9 of this computer.
        let slack =
            SlackClient::with_url(Secret::new("xoxb-the-bot-token"), "http://127.0.0.1:9/api")
                .unwrap();
        let error = slack.send(&bruno(), "hello").await.unwrap_err();
        let text = error.to_string();
        assert!(matches!(error, SlackError::NotReached(_)), "{text}");
        for secret in ["xoxb", "127.0.0.1", "hello"] {
            assert!(!text.contains(secret), "{text}");
        }
        assert!(!format!("{slack:?}").contains("xoxb"));
    }
}
