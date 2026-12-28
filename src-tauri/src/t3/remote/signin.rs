//! Signing in to T3 Code on another computer: the user approves PR Status
//! in their browser and picks the access level there. PR Status keeps the
//! sign-in only when it is read-only or one of the levels that can start
//! threads (`oauth::access_of`), never Full access; a phone keeps
//! read-only alone.
//!
//! 1. Read the address's OAuth metadata (`/.well-known/...`); every endpoint
//!    must be on the host the user entered.
//! 2. Open a one-shot listener on `127.0.0.1` and register PR Status as a
//!    client with that redirect (T3 Code's client ids are signed, so each
//!    sign-in registers afresh and nothing is stored on that side but the
//!    session).
//! 3. Open the authorize link (PKCE S256, a random `state`) in the browser
//!    and wait, at most [`SIGN_IN_LIMIT`], for the answer with that state.
//! 4. Exchange the code (with `resource`). Keep the token only when the
//!    granted scope is exactly `orchestration:read`, or exactly that with
//!    `orchestration:operate`; otherwise drop it and say so. Save it in
//!    the keychain.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::oneshot;

use crate::error::{AppError, AppResult};

use super::address::RemoteUrl;
use super::callback::Callback;
use super::http::{HttpError, HttpRequest, HttpResponse, RemoteHttp};
use super::keychain::{self, SecretStore, StoredSignIn};
use super::oauth::{
    self, AuthorizeRequest, SignInEndpoints, challenge_of, random_secret, refusal_of,
};
use super::{OpenBrowser, RemoteClient, SignedIn};

/// How long the user has to approve.
pub const SIGN_IN_LIMIT: Duration = Duration::from_secs(10 * 60);

pub const MSG_NO_ANSWER: &str = "T3 Code did not answer at that address. Check the address, and that the computer is awake and T3 Code is running.";
pub const MSG_CANCELLED: &str = "The sign-in was cancelled.";
pub const MSG_TIMED_OUT: &str =
    "PR Status was not approved within 10 minutes. Connect again to retry.";
const MSG_NOT_T3: &str = "That address does not look like T3 Code. Check the address.";

impl<H: RemoteHttp, K: SecretStore> RemoteClient<H, K> {
    /// Signs in to T3 Code at `url`, opening the approval page with `open`.
    /// Stops when `cancel` fires (or its sender is dropped).
    pub async fn sign_in(
        &self,
        url: &RemoteUrl,
        open: OpenBrowser,
        cancel: oneshot::Receiver<()>,
    ) -> AppResult<SignedIn> {
        self.sign_in_within(url, open, cancel, SIGN_IN_LIMIT).await
    }

    pub(crate) async fn sign_in_within(
        &self,
        url: &RemoteUrl,
        open: OpenBrowser,
        cancel: oneshot::Receiver<()>,
        limit: Duration,
    ) -> AppResult<SignedIn> {
        let endpoints = self.endpoints(url).await?;
        let callback = Callback::bind().await?;
        let redirect_uri = callback.redirect_uri();

        let registered = self
            .send(HttpRequest::post(
                &endpoints.register,
                "application/json",
                oauth::registration_body(&redirect_uri),
            ))
            .await?;
        if !registered.is_success() {
            log::debug!(
                "t3 remote: registration refused, status {}",
                registered.status
            );
            return Err(AppError::Other(format!(
                "T3 Code did not accept PR Status as a client: {}",
                oauth::token_error(&registered.body)
            )));
        }
        let client_id = oauth::parse_registration(&registered.body)?;

        let verifier = random_secret()?;
        let state = random_secret()?;
        let link = oauth::authorize_url(&AuthorizeRequest {
            endpoint: &endpoints.authorize,
            client_id: &client_id,
            redirect_uri: &redirect_uri,
            challenge: &challenge_of(&verifier),
            state: &state,
            resource: &endpoints.resource,
        })?;
        open(&link)?;

        let code = tokio::select! {
            answer = callback.wait(&state, &endpoints.issuer) => answer?,
            _ = cancel => return Err(AppError::InvalidInput(MSG_CANCELLED.into())),
            () = tokio::time::sleep(limit) => return Err(AppError::InvalidInput(MSG_TIMED_OUT.into())),
        };

        let answer = self
            .send(HttpRequest::post(
                &endpoints.token,
                "application/x-www-form-urlencoded",
                oauth::token_form(
                    &code,
                    &redirect_uri,
                    &client_id,
                    &verifier,
                    &endpoints.resource,
                ),
            ))
            .await?;
        if !answer.is_success() {
            log::debug!("t3 remote: token request refused, status {}", answer.status);
            return Err(AppError::Other(format!(
                "T3 Code did not finish the sign-in: {}",
                oauth::token_error(&answer.body)
            )));
        }
        let grant = oauth::parse_token(&answer.body, Utc::now())?;
        if let Some(why) = refusal_of(&grant.scope) {
            // Dropped here, never stored.
            log::info!("t3 remote: a sign-in wider than PR Status keeps was refused");
            return Err(AppError::InvalidInput(why.into()));
        }
        let stored = StoredSignIn {
            client_id,
            access_token: grant.access_token,
            expires_at: grant.expires_at,
            scope: grant.scope,
        };
        let store = Arc::clone(&self.keychain);
        let to_save = url.clone();
        let saved = stored.clone();
        tokio::task::spawn_blocking(move || keychain::save(&*store, &to_save, &saved))
            .await
            .map_err(|e| AppError::Other(format!("Could not save the sign-in: {e}")))??;

        self.forget(url);
        self.remember_sign_in(url, &stored);
        let label = self.environment_label(url).await;
        if let Some(label) = &label {
            self.remember_label(url, label);
        }
        Ok(SignedIn {
            expires_at: grant.expires_at,
            label,
            can_start: oauth::access_of(&stored.scope) == Some(oauth::Access::StartThreads),
        })
    }

    /// Deletes the sign-in kept for `url`.
    pub async fn sign_out(&self, url: &RemoteUrl) -> AppResult<()> {
        self.forget(url);
        let store = Arc::clone(&self.keychain);
        let url = url.clone();
        tokio::task::spawn_blocking(move || keychain::remove(&*store, &url))
            .await
            .map_err(|e| AppError::Other(format!("Could not remove the sign-in: {e}")))?
    }

    async fn endpoints(&self, url: &RemoteUrl) -> AppResult<SignInEndpoints> {
        let mut resource = self
            .send(HttpRequest::get(
                url.join("/.well-known/oauth-protected-resource/mcp"),
            ))
            .await?;
        if !resource.is_success() {
            resource = self
                .send(HttpRequest::get(
                    url.join("/.well-known/oauth-protected-resource"),
                ))
                .await?;
        }
        if !resource.is_success() {
            return Err(AppError::InvalidInput(MSG_NOT_T3.into()));
        }
        let (resource, issuer) = oauth::parse_protected_resource(url, &resource.body)?;
        let server = self
            .send(HttpRequest::get(
                url.join("/.well-known/oauth-authorization-server"),
            ))
            .await?;
        if !server.is_success() {
            return Err(AppError::InvalidInput(MSG_NOT_T3.into()));
        }
        oauth::parse_authorization_server(url, resource, issuer, &server.body)
    }

    async fn send(&self, request: HttpRequest) -> AppResult<HttpResponse> {
        self.http.send(request).await.map_err(|e| match e {
            HttpError::Unreachable(why) => {
                log::debug!("t3 remote: no answer during sign-in ({why})");
                AppError::Other(MSG_NO_ANSWER.into())
            }
            HttpError::Other(why) => {
                log::debug!("t3 remote: sign-in request failed ({why})");
                AppError::Other("T3 Code's answer during the sign-in could not be read.".to_owned())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::t3::remote::fake::{FakeHttp, json_response};
    use crate::t3::remote::http::Method;
    use crate::t3::remote::keychain::FakeKeychain;

    const ADDRESS: &str = "https://studio.example.ts.net";

    /// A T3 Code that grants `scope` for any code it issued, and records the
    /// token request.
    fn t3_server(scope: &'static str) -> (FakeHttp, Arc<Mutex<Option<String>>>) {
        let http = FakeHttp::new();
        // The server sees itself on http behind a proxy.
        http.on(Method::Get, "/.well-known/oauth-protected-resource/mcp", |_| {
            Ok(json_response(200, json!({"resource": "http://studio.example.ts.net/mcp", "authorization_servers": ["http://studio.example.ts.net"]})))
        });
        http.on(Method::Get, "/.well-known/oauth-authorization-server", |_| {
            Ok(json_response(200, json!({
                "issuer": "http://studio.example.ts.net",
                "authorization_endpoint": "http://studio.example.ts.net/oauth/mcp/authorize",
                "token_endpoint": "http://studio.example.ts.net/oauth/mcp/token",
                "registration_endpoint": "http://studio.example.ts.net/oauth/mcp/register",
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code"],
                "code_challenge_methods_supported": ["S256"],
            })))
        });
        http.on(Method::Post, "/oauth/mcp/register", |req| {
            let body: Value = serde_json::from_str(req.body.as_deref().unwrap()).unwrap();
            assert_eq!(body["client_name"], "PR Status");
            Ok(json_response(201, json!({"client_id": "signed.client", "client_name": "PR Status", "redirect_uris": body["redirect_uris"]})))
        });
        let token_form = Arc::new(Mutex::new(None));
        let seen = Arc::clone(&token_form);
        http.on(Method::Post, "/oauth/mcp/token", move |req| {
            *seen.lock().unwrap() = req.body.clone();
            Ok(json_response(200, json!({"access_token": "the-token", "token_type": "Bearer", "expires_in": 2592000, "scope": scope})))
        });
        http.on(Method::Get, "/.well-known/t3/environment", |_| {
            Ok(json_response(200, json!({"label": "Studio"})))
        });
        (http, token_form)
    }

    /// A browser that approves: it follows the authorize link straight back
    /// to the redirect with a code and the state.
    fn approving_browser(link_seen: Arc<Mutex<Option<String>>>) -> OpenBrowser {
        Box::new(move |link: &str| {
            *link_seen.lock().unwrap() = Some(link.to_owned());
            let url = url::Url::parse(link).unwrap();
            let q: std::collections::HashMap<String, String> =
                url.query_pairs().into_owned().collect();
            let redirect = url::Url::parse(&q["redirect_uri"]).unwrap();
            let port = redirect.port().unwrap();
            let target = format!(
                "{}?code=issued-code&state={}&iss=http%3A%2F%2Fstudio.example.ts.net",
                redirect.path(),
                q["state"]
            );
            tokio::spawn(async move {
                let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
                    .await
                    .unwrap();
                s.write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out).await;
            });
            Ok(())
        })
    }

    #[tokio::test]
    async fn a_read_only_approval_is_kept_in_the_keychain() {
        let (http, token_form) = t3_server("orchestration:read");
        let store = Arc::new(FakeKeychain::default());
        let client = RemoteClient::new(http, Arc::clone(&store));
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        let link = Arc::new(Mutex::new(None));
        let (_keep, cancel) = oneshot::channel();
        let signed = client
            .sign_in(&url, approving_browser(Arc::clone(&link)), cancel)
            .await
            .unwrap();
        assert_eq!(signed.label.as_deref(), Some("Studio"));

        // The authorize link is on the user's address, with PKCE.
        let link = link.lock().unwrap().clone().unwrap();
        assert!(
            link.starts_with("https://studio.example.ts.net/oauth/mcp/authorize?"),
            "{link}"
        );
        let q: std::collections::HashMap<String, String> = url::Url::parse(&link)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["client_id"], "signed.client");
        assert_eq!(q["resource"], "http://studio.example.ts.net/mcp");

        // The token request proves the verifier and names the resource.
        let form = token_form.lock().unwrap().clone().unwrap();
        let f: std::collections::HashMap<String, String> =
            url::form_urlencoded::parse(form.as_bytes())
                .into_owned()
                .collect();
        assert_eq!(f["code"], "issued-code");
        assert_eq!(challenge_of(&f["code_verifier"]), q["code_challenge"]);
        assert_eq!(f["resource"], "http://studio.example.ts.net/mcp");
        assert_eq!(f["redirect_uri"], q["redirect_uri"]);

        let kept = keychain::load(&*store, &url).unwrap().unwrap();
        assert_eq!(kept.access_token, "the-token");
        assert_eq!(kept.scope, "orchestration:read");
        assert_eq!(kept.client_id, "signed.client");
        assert_eq!(kept.expires_at, signed.expires_at);
        // Every request went to the user's address.
        assert!(
            client
                .http
                .sent
                .lock()
                .unwrap()
                .iter()
                .all(|r| r.url.starts_with("https://studio.example.ts.net/"))
        );

        client.sign_out(&url).await.unwrap();
        assert_eq!(keychain::load(&*store, &url).unwrap(), None);
    }

    #[tokio::test]
    async fn full_access_is_dropped_and_nothing_is_stored() {
        for scope in [
            "orchestration:read orchestration:operate settings:write source-control:write",
            "orchestration:operate",
        ] {
            let (http, _) = t3_server(scope);
            let store = Arc::new(FakeKeychain::default());
            let client = RemoteClient::new(http, Arc::clone(&store));
            let url = RemoteUrl::parse(ADDRESS).unwrap();
            let (_keep, cancel) = oneshot::channel();
            let err = client
                .sign_in(&url, approving_browser(Arc::new(Mutex::new(None))), cancel)
                .await
                .unwrap_err();
            assert_eq!(err.to_string(), oauth::MSG_ACCESS_NOT_KEPT);
            assert!(store.items.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn a_level_that_can_start_threads_is_kept_with_its_scope() {
        let (http, _) = t3_server("orchestration:read orchestration:operate");
        let store = Arc::new(FakeKeychain::default());
        let client = RemoteClient::new(http, Arc::clone(&store));
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        let (_keep, cancel) = oneshot::channel();
        client
            .sign_in(&url, approving_browser(Arc::new(Mutex::new(None))), cancel)
            .await
            .unwrap();
        let kept = keychain::load(&*store, &url).unwrap().unwrap();
        assert_eq!(kept.scope, "orchestration:read orchestration:operate");
        assert_eq!(
            oauth::access_of(&kept.scope),
            Some(oauth::Access::StartThreads)
        );
    }

    #[tokio::test]
    async fn cancelling_or_waiting_too_long_stops_the_sign_in() {
        let (http, _) = t3_server("orchestration:read");
        let store = Arc::new(FakeKeychain::default());
        let client = RemoteClient::new(http, Arc::clone(&store));
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        let (stop, cancel) = oneshot::channel::<()>();
        let open: OpenBrowser = Box::new(move |_| {
            let _ = stop.send(());
            Ok(())
        });
        let err = client.sign_in(&url, open, cancel).await.unwrap_err();
        assert_eq!(err.to_string(), MSG_CANCELLED);

        let (_keep, cancel) = oneshot::channel::<()>();
        let err = client
            .sign_in_within(
                &url,
                Box::new(|_| Ok(())),
                cancel,
                Duration::from_millis(20),
            )
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_TIMED_OUT);
        assert!(store.items.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_address_that_is_not_t3_or_does_not_answer_is_said_plainly() {
        let client = RemoteClient::new(FakeHttp::new(), Arc::new(FakeKeychain::default()));
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        let (_keep, cancel) = oneshot::channel();
        let err = client
            .sign_in(&url, Box::new(|_| Ok(())), cancel)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_NOT_T3);

        let http = FakeHttp::new();
        http.on(
            Method::Get,
            "/.well-known/oauth-protected-resource/mcp",
            |_| Err(HttpError::Unreachable("dns".into())),
        );
        let client = RemoteClient::new(http, Arc::new(FakeKeychain::default()));
        let (_keep, cancel) = oneshot::channel();
        let err = client
            .sign_in(&url, Box::new(|_| Ok(())), cancel)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_NO_ANSWER);
    }
}
