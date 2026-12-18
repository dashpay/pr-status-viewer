//! The Google sign-in, what is kept of it, and the access token.
//!
//! 1. Open a one-shot listener on `127.0.0.1` ([`super::CALLBACK`]) and the
//!    consent link (PKCE S256, a random `state`) in the browser; wait, at
//!    most [`SIGN_IN_LIMIT`], for the answer with that state.
//! 2. Trade the code for tokens. Keep the sign-in only when Google granted
//!    the Meet scope and gave a refresh token; otherwise drop it, and hand
//!    it back to Google when no earlier sign-in is kept (handing it back
//!    ends every token of this app for that account, so it would end the
//!    kept one too).
//! 3. Save the refresh token, the granted scopes and the email in the
//!    keychain; keep the access token in memory only, renewed with the
//!    refresh token when it has less than a minute left. A renewal Google
//!    refuses (`invalid_grant`) deletes the keychain item and signs out.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::error::{AppError, AppResult};
use crate::secrets::{Secret, SecretStore};
use crate::t3::remote::callback::Callback;
use crate::t3::remote::http::{HttpRequest, RemoteHttp};
use crate::t3::remote::oauth::{challenge_of, random_secret};

use super::net;
use super::oauth::{self, StoredGoogle};
use super::{CALLBACK, GoogleClient, GoogleState, OpenBrowser};

/// How long the person has to finish the sign-in.
pub const SIGN_IN_LIMIT: Duration = Duration::from_secs(10 * 60);
/// An access token with less than this left is renewed before use.
const RENEW_BEFORE_SECONDS: i64 = 60;
const FORM: &str = "application/x-www-form-urlencoded";

pub const MSG_NOT_AVAILABLE: &str = "Google Meet is not set up for the team yet: the team's decisions service hands out no Google client.";
pub const MSG_TIMED_OUT: &str =
    "The Google sign-in was not finished within 10 minutes. Sign in again to retry.";
pub const MSG_EXCHANGE_FAILED: &str = "Google did not finish the sign-in. Sign in again to retry.";
pub const MSG_NO_REFRESH: &str = "Google did not give PR Status lasting access, so the sign-in \
     was not kept. Sign in again to retry.";
pub const MSG_MEET_NEEDED: &str = "PR Status needs to see your Google Meet meetings, so the \
     sign-in was not kept. Sign in again and allow it.";
pub const MSG_SIGNED_OUT: &str = "Not signed in to Google.";
pub const MSG_SIGNED_OUT_BY_GOOGLE: &str = "Google no longer accepts the sign-in, so PR Status \
     signed out of Google. Sign in again to read meetings.";
pub const MSG_RENEW_FAILED: &str =
    "Google did not renew the sign-in just now. PR Status will try again later.";
pub const MSG_KEYCHAIN: &str = "The Google sign-in could not be read from the system keychain.";
pub const MSG_KEYCHAIN_REMOVE: &str =
    "The Google sign-in could not be removed from the system keychain.";

/// The sign-in as this run knows it.
#[derive(Default)]
pub(super) struct Session {
    /// The keychain was read (or written) this run.
    read: bool,
    stored: Option<StoredGoogle>,
    /// The keychain could not be read: why, in one sentence.
    failure: Option<String>,
    access: Option<Access>,
}

struct Access {
    token: Secret,
    expires_at: DateTime<Utc>,
}

impl Session {
    fn state(&self) -> GoogleState {
        if let Some(message) = &self.failure {
            return GoogleState::Unavailable {
                message: message.clone(),
            };
        }
        match &self.stored {
            Some(stored) => GoogleState::SignedIn {
                email: stored.email.clone(),
                notes: stored.notes(),
            },
            None => GoogleState::SignedOut,
        }
    }

    /// Takes what the keychain gave, unless something was read or written
    /// meanwhile.
    fn settle(&mut self, loaded: AppResult<Option<StoredGoogle>>) {
        if self.read {
            return;
        }
        self.read = true;
        match loaded {
            Ok(stored) => self.stored = stored,
            Err(e) => {
                log::warn!("google: the sign-in could not be read from the system keychain: {e}");
                self.failure = Some(MSG_KEYCHAIN.into());
            }
        }
    }
}

impl<H: RemoteHttp, K: SecretStore> GoogleClient<H, K> {
    /// Reads the keychain now, off the async threads, unless it was read
    /// this run. Call it once at start so that [`super::GoogleMeet::state`]
    /// never reads the keychain itself.
    pub async fn preload(&self) {
        let _io = self.io.lock().await;
        self.load_once().await;
    }

    /// Reads the keychain unless it was read this run. Call with `io` held.
    async fn load_once(&self) {
        if self.lock().read {
            return;
        }
        let store = Arc::clone(&self.keychain);
        let loaded = tokio::task::spawn_blocking(move || oauth::load(&*store))
            .await
            .unwrap_or_else(|e| {
                Err(AppError::Other(format!(
                    "Reading the Google sign-in failed: {e}"
                )))
            });
        self.lock().settle(loaded);
    }

    pub(super) fn current_state(&self) -> GoogleState {
        if self.app().is_none() {
            return GoogleState::NotAvailable;
        }
        self.read_once_here();
        self.lock().state()
    }

    /// Reads the keychain unless it was read this run. For the callers
    /// that are not async; [`Self::preload`] at start makes it a no-op.
    fn read_once_here(&self) {
        if !self.lock().read {
            let loaded = oauth::load(&*self.keychain);
            self.lock().settle(loaded);
        }
    }

    /// True when a sign-in read from the keychain is held, with or without
    /// an OAuth client to use it with. From memory only: it never reads
    /// the keychain, so it says no until [`Self::preload`] at start, a
    /// state with a client, or a sign-in or sign-out has read it.
    pub(super) fn sign_in_kept(&self) -> bool {
        self.lock().stored.is_some()
    }

    /// Drive was granted, so notes are read.
    pub(super) fn notes_granted(&self) -> bool {
        self.lock().stored.as_ref().is_some_and(StoredGoogle::notes)
    }

    /// Drops the access token, so the next read renews it.
    pub(super) fn forget_access(&self) {
        self.lock().access = None;
    }

    /// An access token with at least a minute left, renewed when needed.
    pub(super) async fn access_token(&self) -> AppResult<Secret> {
        let app = self
            .app()
            .ok_or_else(|| AppError::Other(MSG_NOT_AVAILABLE.into()))?;
        let app = &app;
        let _io = self.io.lock().await;
        self.load_once().await;
        let now = self.now();
        let refresh_token = {
            let session = self.lock();
            if let Some(message) = &session.failure {
                return Err(AppError::Other(message.clone()));
            }
            if let Some(access) = &session.access
                && (access.expires_at - now).num_seconds() > RENEW_BEFORE_SECONDS
            {
                return Ok(access.token.clone());
            }
            match &session.stored {
                Some(stored) => Secret::new(stored.refresh_token.clone()),
                None => return Err(AppError::Other(MSG_SIGNED_OUT.into())),
            }
        };
        let answer = net::send(
            &self.http,
            HttpRequest::post(
                oauth::TOKEN_URL,
                FORM,
                oauth::refresh_form(app, refresh_token.expose()),
            ),
        )
        .await?;
        if answer.is_success() {
            let oauth::Grant {
                access_token,
                expires_at,
                scope,
                ..
            } = oauth::parse_grant(&answer.body, now)?;
            // The sign-in is kept only while it may read meetings: renewed
            // without that permission (the person took it back at
            // Google), it is dropped as a refused one is.
            if scope
                .as_deref()
                .is_some_and(|scope| !oauth::has_scope(scope, oauth::MEET_SCOPE))
            {
                log::info!(
                    "google: the sign-in was renewed without the Meet permission; signing out"
                );
                return Err(self.drop_sign_in().await);
            }
            let mut session = self.lock();
            if let (Some(scope), Some(stored)) = (scope, session.stored.as_mut()) {
                stored.scope = scope;
            }
            session.access = Some(Access {
                token: access_token.clone(),
                expires_at,
            });
            return Ok(access_token);
        }
        if oauth::token_error(&answer.body).as_deref() == Some("invalid_grant") {
            log::info!("google: the sign-in was refused when renewed; signing out");
            return Err(self.drop_sign_in().await);
        }
        log::debug!(
            "google: renewing the sign-in was answered with status {}",
            answer.status
        );
        Err(AppError::Other(MSG_RENEW_FAILED.into()))
    }

    /// Forgets a sign-in Google no longer honours, here and in the
    /// keychain, and answers with the sentence the read ends with. Call
    /// with `io` held.
    async fn drop_sign_in(&self) -> AppError {
        {
            let mut session = self.lock();
            session.stored = None;
            session.access = None;
        }
        let store = Arc::clone(&self.keychain);
        match tokio::task::spawn_blocking(move || oauth::remove(&*store)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log::warn!("google: the refused sign-in could not be removed: {e}"),
            Err(e) => log::warn!("google: removing the refused sign-in failed: {e}"),
        }
        AppError::Other(MSG_SIGNED_OUT_BY_GOOGLE.into())
    }

    pub(super) async fn sign_in_now(&self, open: OpenBrowser) -> AppResult<GoogleState> {
        let app = self
            .app()
            .ok_or_else(|| AppError::InvalidInput(MSG_NOT_AVAILABLE.into()))?;
        let callback = Callback::bind_for(CALLBACK).await?;
        let redirect_uri = callback.redirect_uri();
        let verifier = random_secret()?;
        let state = random_secret()?;
        let link = oauth::authorize_url(
            &app.client_id,
            &redirect_uri,
            &challenge_of(&verifier),
            &state,
        )?;
        net::check_url(&link)?;
        open(&link)?;

        let code = tokio::select! {
            answer = callback.wait(&state, oauth::ISSUER) => answer?,
            () = tokio::time::sleep(self.sign_in_limit) => {
                return Err(AppError::InvalidInput(MSG_TIMED_OUT.into()));
            }
        };

        let answer = net::send(
            &self.http,
            HttpRequest::post(
                oauth::TOKEN_URL,
                FORM,
                oauth::exchange_form(&app, &code, &redirect_uri, &verifier),
            ),
        )
        .await?;
        if !answer.is_success() {
            log::debug!(
                "google: the sign-in's token request was answered with status {}",
                answer.status
            );
            return Err(AppError::Other(MSG_EXCHANGE_FAILED.into()));
        }
        let grant = oauth::parse_grant(&answer.body, self.now())?;
        let scope = grant.scope.clone().unwrap_or_default();
        let Some(refresh_token) = grant.refresh_token.clone() else {
            log::info!("google: a sign-in without a refresh token was not kept");
            self.hand_back_unless_kept(&grant.access_token).await;
            return Err(AppError::Other(MSG_NO_REFRESH.into()));
        };
        if !oauth::has_scope(&scope, oauth::MEET_SCOPE) {
            log::info!("google: a sign-in without the Meet scope was not kept");
            self.hand_back_unless_kept(&refresh_token).await;
            return Err(AppError::InvalidInput(MSG_MEET_NEEDED.into()));
        }
        let stored = StoredGoogle {
            refresh_token: refresh_token.expose().to_owned(),
            scope,
            email: grant
                .id_token
                .as_ref()
                .and_then(|t| oauth::email_from_id_token(t.expose())),
        };

        let _io = self.io.lock().await;
        let store = Arc::clone(&self.keychain);
        let to_save = stored.clone();
        tokio::task::spawn_blocking(move || oauth::save(&*store, &to_save))
            .await
            .map_err(|e| AppError::Other(format!("Could not save the Google sign-in: {e}")))??;
        let mut session = self.lock();
        *session = Session {
            read: true,
            stored: Some(stored),
            failure: None,
            access: Some(Access {
                token: grant.access_token,
                expires_at: grant.expires_at,
            }),
        };
        log::info!("google: signed in");
        Ok(session.state())
    }

    pub(super) async fn sign_out_now(&self) -> AppResult<GoogleState> {
        let _io = self.io.lock().await;
        self.load_once().await;
        let stored = {
            let mut session = self.lock();
            session.access = None;
            session.stored.take()
        };
        // The keychain first, and Google only once the item is gone: a
        // sign-in that could not be deleted is then still a whole one, not
        // one that is shown as kept while Google has ended it.
        let store = Arc::clone(&self.keychain);
        let removed = tokio::task::spawn_blocking(move || oauth::remove(&*store))
            .await
            .map_err(|e| AppError::Other(format!("Could not remove the Google sign-in: {e}")))
            .and_then(|removed| {
                removed.map_err(|e| {
                    log::warn!(
                        "google: the sign-in could not be removed from the system keychain: {e}"
                    );
                    AppError::Other(MSG_KEYCHAIN_REMOVE.into())
                })
            });
        if let Err(error) = removed {
            // The item is still in the keychain and was not handed back to
            // Google, so it is still kept here as it was: signing out can
            // be tried again, also without an OAuth client.
            self.lock().stored = stored;
            return Err(error);
        }
        if let Some(stored) = &stored {
            self.revoke(&Secret::new(stored.refresh_token.clone()))
                .await;
        }
        {
            let mut session = self.lock();
            session.read = true;
            session.failure = None;
        }
        log::info!("google: signed out");
        Ok(self.current_state())
    }

    /// Hands a sign-in that is not kept back to Google, unless an earlier
    /// one is kept: Google ends every token of this app for the account at
    /// once, so handing it back would end the kept one as well.
    async fn hand_back_unless_kept(&self, token: &Secret) {
        let kept = {
            let _io = self.io.lock().await;
            self.load_once().await;
            let session = self.lock();
            // A keychain that could not be read may hold one.
            session.stored.is_some() || session.failure.is_some()
        };
        if !kept {
            self.revoke(token).await;
        }
    }

    /// Ends `token` at Google. Best effort: the outcome is only logged.
    async fn revoke(&self, token: &Secret) {
        let request =
            HttpRequest::post(oauth::REVOKE_URL, FORM, oauth::revoke_form(token.expose()));
        match net::send(&self.http, request).await {
            Ok(answer) if answer.is_success() => {}
            Ok(answer) => log::debug!(
                "google: revoking was answered with status {}",
                answer.status
            ),
            Err(e) => log::debug!("google: revoking failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::google::{GoogleMeet, OAuthApp};
    use crate::secrets::FakeKeychain;
    use crate::t3::remote::fake::{FakeHttp, json_response};
    use crate::t3::remote::http::Method;

    const TOKEN: &str = include_str!("../../tests/fixtures/google/token.json");
    const BOTH: &str = "openid https://www.googleapis.com/auth/meetings.space.readonly https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/drive.meet.readonly";
    const MEET_ONLY: &str = "openid https://www.googleapis.com/auth/meetings.space.readonly";

    fn app(secret: Option<&str>) -> Option<OAuthApp> {
        Some(OAuthApp {
            client_id: "123-abc.apps.googleusercontent.com".into(),
            client_secret: secret.map(str::to_owned),
        })
    }

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn form(req: &HttpRequest) -> HashMap<String, String> {
        url::form_urlencoded::parse(req.body.as_deref().unwrap_or("").as_bytes())
            .into_owned()
            .collect()
    }

    fn sent_to(http: &FakeHttp, path: &str) -> Vec<HttpRequest> {
        http.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|r| url::Url::parse(&r.url).unwrap().path() == path)
            .cloned()
            .collect()
    }

    /// A token endpoint that answers every code with `scope`, the fixture's
    /// tokens and id token.
    fn token_server(scope: &str, refresh: bool) -> FakeHttp {
        let mut answer: Value = serde_json::from_str(TOKEN).unwrap();
        answer["scope"] = json!(scope);
        if !refresh {
            answer.as_object_mut().unwrap().remove("refresh_token");
        }
        let http = FakeHttp::new();
        http.on(Method::Post, "/token", move |_| {
            Ok(json_response(200, answer.clone()))
        });
        http.on(Method::Post, "/revoke", |_| {
            Ok(json_response(200, json!({})))
        });
        http
    }

    fn stored(scope: &str) -> StoredGoogle {
        StoredGoogle {
            refresh_token: "1//kept-refresh-token".into(),
            scope: scope.into(),
            email: Some("ana@example.com".into()),
        }
    }

    fn keychain_with(stored: Option<&StoredGoogle>) -> Arc<FakeKeychain> {
        let keychain = Arc::new(FakeKeychain::default());
        if let Some(stored) = stored {
            oauth::save(&*keychain, stored).unwrap();
        }
        keychain
    }

    /// A browser that answers the consent page with `query` (plus the
    /// state), back at the redirect.
    fn browser(query: &'static str, link_seen: Arc<Mutex<Option<String>>>) -> OpenBrowser {
        Box::new(move |link: &str| {
            *link_seen.lock().unwrap() = Some(link.to_owned());
            let url = url::Url::parse(link).unwrap();
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let redirect = url::Url::parse(&q["redirect_uri"]).unwrap();
            let port = redirect.port().unwrap();
            let target = format!("{}?{query}&state={}", redirect.path(), q["state"]);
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

    const APPROVE: &str = "code=4%2Fissued-code&scope=openid&iss=https%3A%2F%2Faccounts.google.com";

    #[tokio::test]
    async fn an_approval_with_the_meet_scope_is_kept_in_the_keychain() {
        let keychain = keychain_with(None);
        let client = GoogleClient::with_app(
            token_server(BOTH, true),
            Arc::clone(&keychain),
            app(Some("not-so-secret")),
        )
        .with_clock(|| at("2026-12-18T10:00:00Z"));
        let link = Arc::new(Mutex::new(None));
        let state = client
            .sign_in(browser(APPROVE, Arc::clone(&link)))
            .await
            .unwrap();
        assert_eq!(
            state,
            GoogleState::SignedIn {
                email: Some("sam@example.com".into()),
                notes: true
            }
        );
        assert_eq!(client.state(), state);

        // The consent link: Google's page, PKCE, a bare loopback redirect.
        let link = link.lock().unwrap().clone().unwrap();
        assert!(
            link.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"),
            "{link}"
        );
        let q: HashMap<String, String> = url::Url::parse(&link)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        let redirect = url::Url::parse(&q["redirect_uri"]).unwrap();
        assert_eq!(redirect.scheme(), "http");
        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
        assert_eq!(
            q["redirect_uri"],
            format!("http://127.0.0.1:{}", redirect.port().unwrap())
        );
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["state"].len(), 43);

        // The token request proves the verifier and carries the built-in
        // secret.
        let token_requests = sent_to(&client.http, "/token");
        assert_eq!(token_requests.len(), 1);
        let f = form(&token_requests[0]);
        assert_eq!(f["grant_type"], "authorization_code");
        assert_eq!(f["code"], "4/issued-code");
        assert_eq!(f["redirect_uri"], q["redirect_uri"]);
        assert_eq!(challenge_of(&f["code_verifier"]), q["code_challenge"]);
        let verifier = &f["code_verifier"];
        assert!((43..=128).contains(&verifier.len()));
        assert_eq!(f["client_secret"], "not-so-secret");

        // Kept: the refresh token, the scopes and the email; never the
        // access token.
        let item = keychain.items.lock().unwrap()["google"].clone();
        let kept: Value = serde_json::from_str(&item).unwrap();
        assert_eq!(kept["refreshToken"], "1//made-up-refresh-token");
        assert_eq!(kept["scope"], BOTH);
        assert_eq!(kept["email"], "sam@example.com");
        assert!(!item.contains("ya29"));

        // The access token is used from memory.
        let token = client.access_token().await.unwrap();
        assert_eq!(token.expose(), "ya29.made-up-access-token");
        assert_eq!(sent_to(&client.http, "/token").len(), 1);
        assert!(
            client
                .http
                .sent
                .lock()
                .unwrap()
                .iter()
                .all(|r| r.url == oauth::TOKEN_URL)
        );
    }

    #[tokio::test]
    async fn without_drive_the_sign_in_is_kept_without_notes() {
        let keychain = keychain_with(None);
        let client = GoogleClient::with_app(
            token_server(MEET_ONLY, true),
            Arc::clone(&keychain),
            app(None),
        );
        let state = client
            .sign_in(browser(APPROVE, Arc::new(Mutex::new(None))))
            .await
            .unwrap();
        assert_eq!(
            state,
            GoogleState::SignedIn {
                email: Some("sam@example.com".into()),
                notes: false
            }
        );
        assert!(!client.notes_granted());
        let f = form(&sent_to(&client.http, "/token")[0]);
        assert!(!f.contains_key("client_secret"));
    }

    #[tokio::test]
    async fn without_the_meet_scope_nothing_is_kept_and_the_grant_is_handed_back() {
        let keychain = keychain_with(None);
        let client = GoogleClient::with_app(
            token_server(
                "openid https://www.googleapis.com/auth/drive.meet.readonly",
                true,
            ),
            Arc::clone(&keychain),
            app(None),
        );
        let err = client
            .sign_in(browser(APPROVE, Arc::new(Mutex::new(None))))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_MEET_NEEDED);
        assert!(keychain.items.lock().unwrap().is_empty());
        assert_eq!(client.state(), GoogleState::SignedOut);
        let revoked = sent_to(&client.http, "/revoke");
        assert_eq!(revoked.len(), 1);
        assert_eq!(form(&revoked[0])["token"], "1//made-up-refresh-token");
    }

    #[tokio::test]
    async fn a_failed_new_sign_in_never_ends_the_kept_one() {
        let kept = stored(MEET_ONLY);
        let keychain = keychain_with(Some(&kept));
        let client = GoogleClient::with_app(
            token_server("openid", true),
            Arc::clone(&keychain),
            app(None),
        );
        client.preload().await;
        let err = client
            .sign_in(browser(APPROVE, Arc::new(Mutex::new(None))))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_MEET_NEEDED);
        assert!(sent_to(&client.http, "/revoke").is_empty());
        assert_eq!(oauth::load(&*keychain).unwrap(), Some(kept));

        let client =
            GoogleClient::with_app(token_server(BOTH, false), keychain_with(None), app(None));
        let err = client
            .sign_in(browser(APPROVE, Arc::new(Mutex::new(None))))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_NO_REFRESH);
        assert_eq!(sent_to(&client.http, "/revoke").len(), 1);
    }

    #[tokio::test]
    async fn a_refusal_or_no_answer_ends_the_sign_in_with_one_sentence() {
        let client =
            GoogleClient::with_app(token_server(BOTH, true), keychain_with(None), app(None));
        let err = client
            .sign_in(browser("error=access_denied", Arc::new(Mutex::new(None))))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), CALLBACK.denied);

        let client =
            GoogleClient::with_app(token_server(BOTH, true), keychain_with(None), app(None))
                .with_sign_in_limit(Duration::from_millis(20));
        let err = client.sign_in(Box::new(|_| Ok(()))).await.unwrap_err();
        assert_eq!(err.to_string(), MSG_TIMED_OUT);
        assert!(client.http.sent.lock().unwrap().is_empty());

        let http = FakeHttp::new();
        http.on(Method::Post, "/token", |_| {
            Ok(json_response(400, json!({"error": "invalid_grant"})))
        });
        let client = GoogleClient::with_app(http, keychain_with(None), app(None));
        let err = client
            .sign_in(browser(APPROVE, Arc::new(Mutex::new(None))))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), MSG_EXCHANGE_FAILED);
    }

    #[tokio::test]
    async fn without_a_client_id_nothing_is_offered() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let client = GoogleClient::with_app(FakeHttp::new(), Arc::clone(&keychain), None);
        assert_eq!(client.state(), GoogleState::NotAvailable);
        let err = client.sign_in(Box::new(|_| Ok(()))).await.unwrap_err();
        assert_eq!(err.to_string(), MSG_NOT_AVAILABLE);
        assert!(client.http.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_kept_sign_in_can_be_ended_without_a_client() {
        // The client was taken away while a sign-in was kept: it is still
        // known to be there, and signing out hands it back and deletes it.
        let keychain = keychain_with(Some(&stored(BOTH)));
        let client = GoogleClient::with_app(token_server(BOTH, true), Arc::clone(&keychain), None);
        // Asking never reads the keychain itself: until the read at start
        // it says no, and the keychain was not touched.
        assert_eq!(client.state(), GoogleState::NotAvailable);
        assert!(!client.keeps_sign_in());
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 0);
        client.preload().await;
        assert_eq!(client.state(), GoogleState::NotAvailable);
        assert!(client.keeps_sign_in());
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 1);
        assert_eq!(client.sign_out().await.unwrap(), GoogleState::NotAvailable);
        let revoked = sent_to(&client.http, "/revoke");
        assert_eq!(revoked.len(), 1);
        assert_eq!(form(&revoked[0])["token"], "1//kept-refresh-token");
        assert!(keychain.items.lock().unwrap().is_empty());
        assert!(!client.keeps_sign_in());

        // A keychain that will not delete: the sign-in is still kept, so
        // signing out can be tried again, and then it goes.
        let keychain = keychain_with(Some(&stored(BOTH)));
        keychain
            .fail_delete
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let stuck = GoogleClient::with_app(token_server(BOTH, true), Arc::clone(&keychain), None);
        let err = stuck.sign_out().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_KEYCHAIN_REMOVE);
        assert!(stuck.keeps_sign_in());
        // And it was not handed back to Google: what is still kept is
        // still a sign-in Google honours.
        assert!(sent_to(&stuck.http, "/revoke").is_empty());
        keychain
            .fail_delete
            .store(false, std::sync::atomic::Ordering::SeqCst);
        stuck.sign_out().await.unwrap();
        assert!(!stuck.keeps_sign_in());
        assert!(keychain.items.lock().unwrap().is_empty());
        assert_eq!(sent_to(&stuck.http, "/revoke").len(), 1);

        // Nothing kept: nothing to say, with a client or without.
        let empty = GoogleClient::with_app(FakeHttp::new(), keychain_with(None), None);
        empty.preload().await;
        assert!(!empty.keeps_sign_in());
        let signed_in = GoogleClient::with_app(
            FakeHttp::new(),
            keychain_with(Some(&stored(BOTH))),
            app(None),
        );
        signed_in.preload().await;
        assert!(signed_in.keeps_sign_in());
    }

    #[tokio::test]
    async fn the_keychain_is_read_once_per_run() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let client = GoogleClient::with_app(FakeHttp::new(), Arc::clone(&keychain), app(None));
        client.preload().await;
        client.preload().await;
        assert_eq!(
            client.state(),
            GoogleState::SignedIn {
                email: Some("ana@example.com".into()),
                notes: true
            }
        );
        client.state();
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 1);

        // Without a preload, the first state reads it.
        let client = GoogleClient::with_app(FakeHttp::new(), Arc::clone(&keychain), app(None));
        client.state();
        client.state();
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_keychain_that_cannot_be_read_makes_google_unavailable() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        keychain.fail.store(true, Ordering::SeqCst);
        let client = GoogleClient::with_app(FakeHttp::new(), Arc::clone(&keychain), app(None));
        client.preload().await;
        assert_eq!(
            client.state(),
            GoogleState::Unavailable {
                message: MSG_KEYCHAIN.into()
            }
        );
        assert_eq!(
            client.access_token().await.unwrap_err().to_string(),
            MSG_KEYCHAIN
        );
        assert!(client.http.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_access_token_is_renewed_when_less_than_a_minute_is_left() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let http = FakeHttp::new();
        let issued = Arc::new(Mutex::new(0));
        let count = Arc::clone(&issued);
        http.on(Method::Post, "/token", move |_| {
            let mut n = count.lock().unwrap();
            *n += 1;
            Ok(json_response(
                200,
                json!({"access_token": format!("ya29.access-{n}"), "expires_in": 3599, "token_type": "Bearer", "scope": MEET_ONLY}),
            ))
        });
        let now = Arc::new(Mutex::new(at("2026-12-18T10:00:00Z")));
        let clock = Arc::clone(&now);
        let client = GoogleClient::with_app(http, Arc::clone(&keychain), app(Some("s")))
            .with_clock(move || *clock.lock().unwrap());

        assert_eq!(
            client.access_token().await.unwrap().expose(),
            "ya29.access-1"
        );
        let f = form(&sent_to(&client.http, "/token")[0]);
        assert_eq!(f["grant_type"], "refresh_token");
        assert_eq!(f["refresh_token"], "1//kept-refresh-token");
        assert_eq!(f["client_id"], "123-abc.apps.googleusercontent.com");
        assert_eq!(f["client_secret"], "s");

        // 58 minutes on: still more than a minute left.
        *now.lock().unwrap() = at("2026-12-18T10:58:00Z");
        assert_eq!(
            client.access_token().await.unwrap().expose(),
            "ya29.access-1"
        );
        // 30 seconds left: renewed.
        *now.lock().unwrap() = at("2026-12-18T10:59:29Z");
        assert_eq!(
            client.access_token().await.unwrap().expose(),
            "ya29.access-2"
        );
        assert_eq!(sent_to(&client.http, "/token").len(), 2);
        // The renewal narrowed the scope: notes are no longer read.
        assert!(!client.notes_granted());

        // A refused access token is dropped and renewed next time.
        client.forget_access();
        assert_eq!(
            client.access_token().await.unwrap().expose(),
            "ya29.access-3"
        );
    }

    #[tokio::test]
    async fn a_refused_renewal_signs_out_and_deletes_the_keychain_item() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let http = FakeHttp::new();
        http.on(Method::Post, "/token", |_| {
            Ok(json_response(
                400,
                json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}),
            ))
        });
        let client = GoogleClient::with_app(http, Arc::clone(&keychain), app(None));
        let err = client.access_token().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_SIGNED_OUT_BY_GOOGLE);
        assert_eq!(client.state(), GoogleState::SignedOut);
        assert!(keychain.items.lock().unwrap().is_empty());
        assert_eq!(
            client.access_token().await.unwrap_err().to_string(),
            MSG_SIGNED_OUT
        );
        assert_eq!(sent_to(&client.http, "/token").len(), 1);

        // Any other refusal keeps the sign-in.
        let keychain = keychain_with(Some(&stored(BOTH)));
        let http = FakeHttp::new();
        http.on(Method::Post, "/token", |_| {
            Ok(json_response(503, json!({})))
        });
        let client = GoogleClient::with_app(http, Arc::clone(&keychain), app(None));
        assert_eq!(
            client.access_token().await.unwrap_err().to_string(),
            MSG_RENEW_FAILED
        );
        assert!(matches!(client.state(), GoogleState::SignedIn { .. }));
        assert!(!keychain.items.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_renewal_without_the_meet_permission_signs_out() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let http = FakeHttp::new();
        http.on(Method::Post, "/token", |_| {
            Ok(json_response(
                200,
                json!({
                    "access_token": "ya29.access-1",
                    "expires_in": 3599,
                    "scope": "https://www.googleapis.com/auth/drive.meet.readonly",
                    "token_type": "Bearer"
                }),
            ))
        });
        let client = GoogleClient::with_app(http, Arc::clone(&keychain), app(None));
        let err = client.access_token().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_SIGNED_OUT_BY_GOOGLE);
        assert_eq!(client.state(), GoogleState::SignedOut);
        assert!(keychain.items.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn signing_out_hands_the_grant_back_and_deletes_the_keychain_item() {
        let keychain = keychain_with(Some(&stored(BOTH)));
        let client =
            GoogleClient::with_app(token_server(BOTH, true), Arc::clone(&keychain), app(None));
        assert_eq!(client.sign_out().await.unwrap(), GoogleState::SignedOut);
        assert!(keychain.items.lock().unwrap().is_empty());
        let revoked = sent_to(&client.http, "/revoke");
        assert_eq!(revoked.len(), 1);
        assert_eq!(revoked[0].url, oauth::REVOKE_URL);
        assert_eq!(form(&revoked[0])["token"], "1//kept-refresh-token");
        assert_eq!(client.state(), GoogleState::SignedOut);

        // Signed out already: nothing to hand back. Google not answering is
        // no reason to keep the sign-in.
        assert_eq!(client.sign_out().await.unwrap(), GoogleState::SignedOut);
        assert_eq!(sent_to(&client.http, "/revoke").len(), 1);
        let keychain = keychain_with(Some(&stored(BOTH)));
        let http = FakeHttp::new();
        http.on(Method::Post, "/revoke", |_| {
            Err(crate::t3::remote::http::HttpError::Unreachable(
                "offline".into(),
            ))
        });
        let client = GoogleClient::with_app(http, Arc::clone(&keychain), app(None));
        assert_eq!(client.sign_out().await.unwrap(), GoogleState::SignedOut);
        assert!(keychain.items.lock().unwrap().is_empty());
    }

    #[test]
    fn the_fixture_id_token_is_made_up() {
        let token: Value = serde_json::from_str(TOKEN).unwrap();
        let payload = token["id_token"]
            .as_str()
            .unwrap()
            .split('.')
            .nth(1)
            .unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
        assert_eq!(claims["email"], "sam@example.com");
    }
}
