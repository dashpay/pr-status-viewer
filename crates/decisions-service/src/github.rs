//! GitHub, as far as sign-in needs it: exchange the code GitHub sent back
//! for a user token, ask once whose token it is, and revoke it. Behind a
//! trait, so tests sign in against a fake and never call GitHub.
//!
//! The sign-in App has no permissions, so the token could read only public
//! data. It is still revoked at once, because nothing here needs it again.
//! This is the only place the service talks to GitHub, and it holds no
//! credential that reaches a repository.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use reqwest::header::ACCEPT;
use serde::Deserialize;

use crate::config::{Secret, SignInConfig};

/// Where the browser is sent to sign in.
pub const AUTHORIZE_URL: &str = "https://github.com/login/oauth/authorize";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const API_URL: &str = "https://api.github.com";

/// A REST API version GitHub supports. The `id` and `login` of `/user` are
/// the same in every version.
const API_VERSION: &str = "2022-11-28";

/// GitHub answers each call with a few hundred bytes. A far larger answer
/// is not GitHub's, and is not read.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// For each call. A sign-in makes three in a row, inside the service's
/// limit on a request.
const CALL_TIMEOUT: Duration = Duration::from_secs(6);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A future a trait object can return.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who signed in, as GitHub says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GithubUser {
    /// The account's numeric id.
    pub id: i64,
    /// The account's login.
    pub login: String,
}

/// Why a call failed. Nothing here quotes GitHub's free text, a token or
/// the client secret, so it can be logged as it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GithubError {
    /// GitHub answered with a status that is not a success.
    #[error("GitHub answered HTTP {0}")]
    Status(u16),
    /// The `error` code of a token answer, such as
    /// `bad_verification_code`. GitHub reports a refused exchange this
    /// way, with HTTP 200.
    #[error("GitHub refused the exchange: {0}")]
    Refused(String),
    /// The answer was not what GitHub sends.
    #[error("unexpected answer from GitHub: {0}")]
    Malformed(&'static str),
    /// The answer was too large to be GitHub's.
    #[error("GitHub's answer is larger than {MAX_RESPONSE_BYTES} bytes")]
    TooLarge,
    /// GitHub could not be reached.
    #[error("could not reach GitHub: {0}")]
    Transport(String),
}

/// The three calls of a sign-in.
pub trait SignInApi: Send + Sync {
    /// Trades the code GitHub sent back, with the PKCE verifier its
    /// challenge was made from, for a user access token.
    fn exchange<'a>(
        &'a self,
        code: &'a str,
        verifier: &'a str,
    ) -> BoxFuture<'a, Result<Secret, GithubError>>;

    /// The account the token belongs to.
    fn user<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<GithubUser, GithubError>>;

    /// Revokes the token.
    fn revoke<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<(), GithubError>>;
}

/// GitHub itself, at its fixed addresses.
pub struct GithubSignIn {
    client: reqwest::Client,
    client_id: String,
    client_secret: Secret,
    redirect_uri: String,
    token_url: String,
    api_url: String,
}

impl GithubSignIn {
    /// A client for the configured sign-in App.
    pub fn new(config: &SignInConfig) -> Result<Self, GithubError> {
        Self::at(config, TOKEN_URL, API_URL)
    }

    /// Other addresses, for testing the calls themselves. Production code
    /// has no way to send the client secret anywhere but GitHub.
    #[cfg(test)]
    fn with_urls(
        config: &SignInConfig,
        token_url: &str,
        api_url: &str,
    ) -> Result<Self, GithubError> {
        Self::at(config, token_url, api_url)
    }

    fn at(config: &SignInConfig, token_url: &str, api_url: &str) -> Result<Self, GithubError> {
        let client = reqwest::Client::builder()
            .timeout(CALL_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            // A redirect would carry the request, credentials and all,
            // somewhere else. None is expected, so none is followed.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("decisions-service")
            .build()
            .map_err(transport)?;
        Ok(Self {
            client,
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
            redirect_uri: config.redirect_uri(),
            token_url: token_url.to_owned(),
            api_url: api_url.to_owned(),
        })
    }
}

impl SignInApi for GithubSignIn {
    fn exchange<'a>(
        &'a self,
        code: &'a str,
        verifier: &'a str,
    ) -> BoxFuture<'a, Result<Secret, GithubError>> {
        Box::pin(async move {
            // In the body, never the address: an error can quote its
            // address, and this one would then carry the code, the
            // verifier and the secret.
            let form = serde_urlencoded::to_string([
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.expose()),
                ("code", code),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code_verifier", verifier),
            ])
            .map_err(|_| GithubError::Malformed("the exchange could not be written"))?;
            let response = self
                .client
                .post(&self.token_url)
                .header(ACCEPT, "application/json")
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/x-www-form-urlencoded",
                )
                .body(form)
                .send()
                .await
                .map_err(transport)?;
            let body = success_body(response).await?;
            #[derive(Deserialize)]
            struct Answer {
                access_token: Option<String>,
                error: Option<String>,
            }
            let answer: Answer = serde_json::from_slice(&body)
                .map_err(|_| GithubError::Malformed("the token answer is not JSON"))?;
            if let Some(error) = answer.error {
                return Err(GithubError::Refused(error_code(&error)));
            }
            match answer.access_token {
                Some(token) if !token.is_empty() => Ok(Secret::new(token)),
                _ => Err(GithubError::Malformed("the token answer has no token")),
            }
        })
    }

    fn user<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async move {
            let response = self
                .client
                .get(format!("{}/user", self.api_url))
                .bearer_auth(token.expose())
                .header(ACCEPT, "application/vnd.github+json")
                .header("X-GitHub-Api-Version", API_VERSION)
                .send()
                .await
                .map_err(transport)?;
            let body = success_body(response).await?;
            serde_json::from_slice(&body)
                .map_err(|_| GithubError::Malformed("the user has no numeric id and login"))
        })
    }

    fn revoke<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<(), GithubError>> {
        Box::pin(async move {
            // The client id is checked at start-up to need no escaping.
            let response = self
                .client
                .delete(format!(
                    "{}/applications/{}/token",
                    self.api_url, self.client_id
                ))
                .basic_auth(&self.client_id, Some(self.client_secret.expose()))
                .header(ACCEPT, "application/vnd.github+json")
                .header("X-GitHub-Api-Version", API_VERSION)
                .json(&serde_json::json!({ "access_token": token.expose() }))
                .send()
                .await
                .map_err(transport)?;
            if !response.status().is_success() {
                return Err(GithubError::Status(response.status().as_u16()));
            }
            Ok(())
        })
    }
}

/// The error without its address: messages stay free of anything an
/// address could ever carry.
fn transport(error: reqwest::Error) -> GithubError {
    GithubError::Transport(error.without_url().to_string())
}

/// The body of a successful answer, read up to the limit.
async fn success_body(mut response: reqwest::Response) -> Result<Vec<u8>, GithubError> {
    if !response.status().is_success() {
        return Err(GithubError::Status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(GithubError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(GithubError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// GitHub's error codes are short words in lower case with underscores.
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
    use axum::http::{HeaderMap, Method, StatusCode, header};
    use axum::response::{IntoResponse, Response};

    use super::*;

    #[derive(Debug, Clone)]
    struct Seen {
        method: Method,
        path: String,
        query: Option<String>,
        headers: HeaderMap,
        body: String,
    }

    /// A stand-in for GitHub on a port of this computer, answering every
    /// request with `answer` and keeping what it was sent. Nothing here
    /// leaves the machine.
    async fn stand_in(answer: fn() -> Response) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |request: Request| {
            let log = log.clone();
            async move {
                let (parts, body) = request.into_parts();
                let body: Bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
                log.lock().unwrap().push(Seen {
                    method: parts.method,
                    path: parts.uri.path().to_owned(),
                    query: parts.uri.query().map(String::from),
                    headers: parts.headers,
                    body: String::from_utf8_lossy(&body).into_owned(),
                });
                answer()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        (format!("http://{address}"), seen)
    }

    fn config() -> SignInConfig {
        SignInConfig {
            client_id: "Iv23liTEST".into(),
            client_secret: Secret::new("the-client-secret"),
            origin: "https://decisions.example.org".into(),
        }
    }

    async fn client(answer: fn() -> Response) -> (GithubSignIn, Arc<Mutex<Vec<Seen>>>) {
        let (url, seen) = stand_in(answer).await;
        let api =
            GithubSignIn::with_urls(&config(), &format!("{url}/login/oauth/access_token"), &url)
                .unwrap();
        (api, seen)
    }

    fn json(body: &'static str) -> Response {
        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
    }

    #[tokio::test]
    async fn should_send_the_code_and_the_secret_in_the_body_never_in_the_address() {
        let (api, seen) = client(|| json(r#"{"access_token":"ghu_token"}"#)).await;
        let token = api.exchange("the-code", "the-verifier").await.unwrap();
        assert_eq!(token.expose(), "ghu_token");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, Method::POST);
        assert_eq!(seen[0].path, "/login/oauth/access_token");
        assert_eq!(seen[0].query, None);
        for part in [
            "client_id=Iv23liTEST",
            "client_secret=the-client-secret",
            "code=the-code",
            "code_verifier=the-verifier",
            "redirect_uri=https%3A%2F%2Fdecisions.example.org%2Fauth%2Fcallback",
        ] {
            assert!(seen[0].body.contains(part), "{part}");
        }
    }

    #[tokio::test]
    async fn should_report_a_refused_exchange_by_its_code_only() {
        let (api, _) = client(|| {
            json(r#"{"error":"bad_verification_code","error_description":"The code is wrong <b>"}"#)
        })
        .await;
        let error = api.exchange("c", "v").await.unwrap_err();
        assert_eq!(error, GithubError::Refused("bad_verification_code".into()));
        let (api, _) = client(|| json(r#"{"error":"Something With Spaces"}"#)).await;
        assert_eq!(
            api.exchange("c", "v").await.unwrap_err(),
            GithubError::Refused("unrecognised".into())
        );
        let (api, _) = client(|| json(r#"{"token_type":"bearer"}"#)).await;
        assert!(matches!(
            api.exchange("c", "v").await.unwrap_err(),
            GithubError::Malformed(_)
        ));
    }

    #[tokio::test]
    async fn should_read_the_user_with_the_token_and_revoke_it_with_the_app() {
        let (api, seen) = client(|| json(r#"{"id":42,"login":"sam","name":"Sam"}"#)).await;
        let token = Secret::new("ghu_token");
        let user = api.user(&token).await.unwrap();
        assert_eq!(
            user,
            GithubUser {
                id: 42,
                login: "sam".into()
            }
        );
        api.revoke(&token).await.unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].method, Method::GET);
        assert_eq!(seen[0].path, "/user");
        assert_eq!(
            seen[0].headers[header::AUTHORIZATION].to_str().unwrap(),
            "Bearer ghu_token"
        );
        assert_eq!(seen[1].method, Method::DELETE);
        assert_eq!(seen[1].path, "/applications/Iv23liTEST/token");
        assert!(
            seen[1].headers[header::AUTHORIZATION]
                .to_str()
                .unwrap()
                .starts_with("Basic ")
        );
        assert_eq!(seen[1].body, r#"{"access_token":"ghu_token"}"#);
    }

    #[tokio::test]
    async fn should_follow_no_redirect_and_read_no_oversized_answer() {
        let (api, seen) = client(|| {
            (
                StatusCode::FOUND,
                [(header::LOCATION, "http://127.0.0.1:9/elsewhere")],
            )
                .into_response()
        })
        .await;
        assert_eq!(
            api.user(&Secret::new("t")).await.unwrap_err(),
            GithubError::Status(302)
        );
        assert_eq!(seen.lock().unwrap().len(), 1);

        let (api, _) = client(|| "x".repeat(MAX_RESPONSE_BYTES + 1).into_response()).await;
        assert_eq!(
            api.user(&Secret::new("t")).await.unwrap_err(),
            GithubError::TooLarge
        );
        let (api, _) = client(|| StatusCode::BAD_GATEWAY.into_response()).await;
        assert_eq!(
            api.revoke(&Secret::new("t")).await.unwrap_err(),
            GithubError::Status(502)
        );
    }

    #[tokio::test]
    async fn should_never_put_an_address_or_a_secret_in_an_error() {
        // Nothing listens on port 9 of this computer.
        let api = GithubSignIn::with_urls(
            &config(),
            "http://127.0.0.1:9/login/oauth/access_token?leak=the-code",
            "http://127.0.0.1:9",
        )
        .unwrap();
        let error = api.exchange("the-code", "the-verifier").await.unwrap_err();
        let text = error.to_string();
        assert!(matches!(error, GithubError::Transport(_)), "{text}");
        for secret in ["the-code", "the-verifier", "the-client-secret", "127.0.0.1"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
