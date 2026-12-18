//! The OAuth pieces of the Google sign-in: the consent link, the token
//! requests, the token answer, the scope check, the email, and what is kept
//! in the keychain. Pure.
//!
//! Google's flow for installed apps: the consent page on
//! `accounts.google.com`, a loopback redirect on a random port, PKCE (S256),
//! `access_type=offline` for a refresh token, and `prompt=consent` so that
//! one is given every time. A desktop client's `client_secret` is not
//! secret, but the token endpoint may ask for it: it is sent only when the
//! client came with one.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::error::{AppError, AppResult};
use crate::secrets::{Secret, SecretStore};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
/// The issuer, compared with the `iss` on the redirect.
pub const ISSUER: &str = "https://accounts.google.com";

/// Reading Meet's conference records, transcripts and smart notes. The
/// sign-in is kept only when this was granted.
pub const MEET_SCOPE: &str = "https://www.googleapis.com/auth/meetings.space.readonly";
/// Reading the Drive files Meet made: the Gemini notes. Optional.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.meet.readonly";
/// Everything asked for. `openid email` gives the id token with the email.
pub const SCOPES: [&str; 4] = ["openid", "email", MEET_SCOPE, DRIVE_SCOPE];

/// The keychain account of the Google sign-in (service
/// `crate::secrets::SERVICE`).
pub const ACCOUNT: &str = "google";

/// Longest email kept for showing.
const MAX_EMAIL: usize = 254;
/// An access token is never taken to last longer than this.
const MAX_ACCESS_SECONDS: i64 = 24 * 3600;

const MSG_UNEXPECTED: &str = "Google answered the sign-in in a way PR Status does not understand.";

/// The OAuth client PR Status signs in as.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthApp {
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl OAuthApp {
    /// A client from its two values as they were given: by the team's
    /// service, or by the config (`googleClientId`, `googleClientSecret`
    /// under `decisions.runner`). `None` without a client id. Blank values
    /// count as none.
    pub fn from_config(client_id: Option<&str>, client_secret: Option<&str>) -> Option<Self> {
        let given = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        given(client_id).map(|client_id| Self {
            client_id,
            client_secret: given(client_secret),
        })
    }
}

impl std::fmt::Debug for OAuthApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthApp")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "<hidden>"),
            )
            .finish()
    }
}

/// The consent link the person's browser opens.
pub fn authorize_url(
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> AppResult<String> {
    let mut url = Url::parse(AUTH_URL).map_err(|_| unexpected())?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &SCOPES.join(" "))
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "false");
    Ok(url.into())
}

/// The token request that trades the code for tokens, form-encoded.
pub fn exchange_form(app: &OAuthApp, code: &str, redirect_uri: &str, verifier: &str) -> String {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("client_id", &app.client_id)
        .append_pair("code_verifier", verifier);
    if let Some(secret) = &app.client_secret {
        form.append_pair("client_secret", secret);
    }
    form.finish()
}

/// The token request that renews the access token, form-encoded.
pub fn refresh_form(app: &OAuthApp, refresh_token: &str) -> String {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("grant_type", "refresh_token")
        .append_pair("refresh_token", refresh_token)
        .append_pair("client_id", &app.client_id);
    if let Some(secret) = &app.client_secret {
        form.append_pair("client_secret", secret);
    }
    form.finish()
}

/// The request that ends the sign-in at Google, form-encoded.
pub fn revoke_form(token: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token)
        .finish()
}

/// A token answer. `Debug` hides the tokens.
#[derive(Clone, PartialEq, Eq)]
pub struct Grant {
    pub access_token: Secret,
    pub expires_at: DateTime<Utc>,
    /// Given on the first exchange, usually not on a refresh.
    pub refresh_token: Option<Secret>,
    /// What was granted, space-separated. A refresh may leave it out.
    pub scope: Option<String>,
    pub id_token: Option<Secret>,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grant")
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// A token answer (status 200). Anything without an access token and an
/// expiry, or of a type other than bearer, is refused.
pub fn parse_grant(body: &str, now: DateTime<Utc>) -> AppResult<Grant> {
    let value: Value = serde_json::from_str(body).map_err(|_| unexpected())?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let access_token = text("access_token").ok_or_else(unexpected)?;
    let expires_in = value
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|s| *s > 0)
        .ok_or_else(unexpected)?;
    if text("token_type").is_some_and(|t| !t.eq_ignore_ascii_case("bearer")) {
        return Err(unexpected());
    }
    Ok(Grant {
        access_token: Secret::new(access_token),
        expires_at: now + Duration::seconds(expires_in.min(MAX_ACCESS_SECONDS)),
        refresh_token: text("refresh_token").map(Secret::new),
        scope: text("scope").map(str::to_owned),
        id_token: text("id_token").map(Secret::new),
    })
}

/// The `error` of a refused token request, such as `invalid_grant`.
pub fn token_error(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_owned)
}

/// True when `scope` (space-separated) holds `wanted`.
pub fn has_scope(scope: &str, wanted: &str) -> bool {
    scope.split_whitespace().any(|s| s == wanted)
}

/// The email in an id token's payload, only to show it. The token came
/// straight from Google's token endpoint over TLS, and nothing trusts the
/// email, so its signature is not checked.
pub fn email_from_id_token(id_token: &str) -> Option<String> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let email = value.get("email")?.as_str()?.trim();
    let fits = email.contains('@')
        && email.chars().count() <= MAX_EMAIL
        && !email.chars().any(|c| c.is_control() || c.is_whitespace());
    fits.then(|| email.to_owned())
}

/// The sign-in as kept in the keychain. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredGoogle {
    pub refresh_token: String,
    /// What was granted, space-separated.
    pub scope: String,
    /// Only shown.
    pub email: Option<String>,
}

impl StoredGoogle {
    /// Drive was granted, so notes can be read.
    pub fn notes(&self) -> bool {
        has_scope(&self.scope, DRIVE_SCOPE)
    }
}

impl std::fmt::Debug for StoredGoogle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredGoogle")
            .field("scope", &self.scope)
            .field("email", &self.email)
            .finish_non_exhaustive()
    }
}

/// The sign-in kept in the keychain, if any. An item that cannot be read
/// as one, or that lacks the Meet scope, counts as none.
pub fn load(store: &dyn SecretStore) -> AppResult<Option<StoredGoogle>> {
    let Some(text) = store.get(ACCOUNT)? else {
        return Ok(None);
    };
    Ok(serde_json::from_str::<StoredGoogle>(&text)
        .ok()
        .filter(|s| !s.refresh_token.is_empty() && has_scope(&s.scope, MEET_SCOPE)))
}

pub fn save(store: &dyn SecretStore, stored: &StoredGoogle) -> AppResult<()> {
    let text = serde_json::to_string(stored)
        .map_err(|e| AppError::Other(format!("Could not encode the Google sign-in: {e}")))?;
    store.set(ACCOUNT, &text)
}

pub fn remove(store: &dyn SecretStore) -> AppResult<()> {
    store.delete(ACCOUNT)
}

fn unexpected() -> AppError {
    AppError::Other(MSG_UNEXPECTED.into())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::secrets::FakeKeychain;
    use pretty_assertions::assert_eq;

    const TOKEN_FIXTURE: &str = include_str!("../../tests/fixtures/google/token.json");

    fn now() -> DateTime<Utc> {
        "2026-12-18T10:00:00Z".parse().unwrap()
    }

    fn pairs(form: &str) -> Vec<(String, String)> {
        url::form_urlencoded::parse(form.as_bytes())
            .into_owned()
            .collect()
    }

    fn app(secret: Option<&str>) -> OAuthApp {
        OAuthApp {
            client_id: "123-abc.apps.googleusercontent.com".into(),
            client_secret: secret.map(str::to_owned),
        }
    }

    /// A made-up id token with `payload` (no real signature).
    fn id_token(payload: &str) -> String {
        format!(
            "{}.{}.c2lnbmF0dXJl",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(payload)
        )
    }

    #[test]
    fn the_consent_link_asks_for_offline_access_with_pkce_on_a_loopback_redirect() {
        let link = authorize_url(
            "123-abc.apps.googleusercontent.com",
            "http://127.0.0.1:54321",
            "CHALLENGE",
            "STATE",
        )
        .unwrap();
        let parsed = Url::parse(&link).unwrap();
        assert_eq!(parsed.scheme(), "https");
        assert_eq!(parsed.host_str(), Some("accounts.google.com"));
        assert_eq!(parsed.path(), "/o/oauth2/v2/auth");
        let q: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "123-abc.apps.googleusercontent.com");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:54321");
        assert_eq!(q["response_type"], "code");
        assert_eq!(
            q["scope"],
            "openid email https://www.googleapis.com/auth/meetings.space.readonly https://www.googleapis.com/auth/drive.meet.readonly"
        );
        assert_eq!(q["code_challenge"], "CHALLENGE");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["state"], "STATE");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
        assert_eq!(q["include_granted_scopes"], "false");
        assert_eq!(q.len(), 10);
    }

    #[test]
    fn the_client_secret_is_sent_only_when_one_was_built_in() {
        let with = pairs(&exchange_form(
            &app(Some("not-so-secret")),
            "4/c o",
            "http://127.0.0.1:1",
            "VERIFIER",
        ));
        assert_eq!(
            with,
            vec![
                ("grant_type".into(), "authorization_code".into()),
                ("code".into(), "4/c o".into()),
                ("redirect_uri".into(), "http://127.0.0.1:1".into()),
                (
                    "client_id".into(),
                    "123-abc.apps.googleusercontent.com".into()
                ),
                ("code_verifier".into(), "VERIFIER".into()),
                ("client_secret".into(), "not-so-secret".into()),
            ]
        );
        let without = pairs(&exchange_form(&app(None), "c", "r", "v"));
        assert!(without.iter().all(|(k, _)| k != "client_secret"));

        assert_eq!(
            pairs(&refresh_form(&app(Some("s")), "1//refresh")),
            vec![
                ("grant_type".into(), "refresh_token".into()),
                ("refresh_token".into(), "1//refresh".into()),
                (
                    "client_id".into(),
                    "123-abc.apps.googleusercontent.com".into()
                ),
                ("client_secret".into(), "s".into()),
            ]
        );
        assert!(
            pairs(&refresh_form(&app(None), "r"))
                .iter()
                .all(|(k, _)| k != "client_secret")
        );
        assert_eq!(
            pairs(&revoke_form("1//refresh")),
            vec![("token".into(), "1//refresh".into())]
        );
        assert!(!format!("{:?}", app(Some("not-so-secret"))).contains("not-so-secret"));
    }

    #[test]
    fn the_token_answer_is_read_and_hidden_from_debug() {
        let grant = parse_grant(TOKEN_FIXTURE, now()).unwrap();
        assert_eq!(grant.access_token.expose(), "ya29.made-up-access-token");
        assert_eq!(
            grant.refresh_token.as_ref().map(Secret::expose),
            Some("1//made-up-refresh-token")
        );
        assert_eq!(
            grant.expires_at,
            "2026-12-18T10:59:59Z".parse::<DateTime<Utc>>().unwrap()
        );
        let scope = grant.scope.clone().unwrap();
        assert!(has_scope(&scope, MEET_SCOPE));
        assert!(has_scope(&scope, DRIVE_SCOPE));
        let shown = format!("{grant:?}");
        assert!(!shown.contains("ya29"), "{shown}");
        assert!(!shown.contains("1//"), "{shown}");
        assert_eq!(
            email_from_id_token(grant.id_token.as_ref().unwrap().expose()).as_deref(),
            Some("sam@example.com")
        );

        // A refresh answer carries no refresh token.
        let refreshed = parse_grant(
            r#"{"access_token":"ya29.next","expires_in":3599,"token_type":"Bearer"}"#,
            now(),
        )
        .unwrap();
        assert_eq!(refreshed.refresh_token, None);
        assert_eq!(refreshed.scope, None);

        for bad in [
            r#"{"expires_in":3599,"token_type":"Bearer"}"#,
            r#"{"access_token":"t","token_type":"Bearer"}"#,
            r#"{"access_token":"t","expires_in":0}"#,
            r#"{"access_token":"t","expires_in":10,"token_type":"mac"}"#,
            "<html>",
        ] {
            assert!(parse_grant(bad, now()).is_err(), "{bad}");
        }
        assert_eq!(
            token_error(r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#)
                .as_deref(),
            Some("invalid_grant")
        );
        assert_eq!(token_error("x"), None);
    }

    #[test]
    fn scopes_are_matched_whole() {
        let granted = format!("openid {MEET_SCOPE} https://www.googleapis.com/auth/userinfo.email");
        assert!(has_scope(&granted, MEET_SCOPE));
        assert!(!has_scope(&granted, DRIVE_SCOPE));
        assert!(!has_scope(
            "https://www.googleapis.com/auth/meetings.space.readonly.extra",
            MEET_SCOPE
        ));
        assert!(!has_scope("", MEET_SCOPE));
    }

    #[test]
    fn the_email_comes_from_the_id_token_payload_or_not_at_all() {
        assert_eq!(
            email_from_id_token(&id_token(r#"{"iss":"https://accounts.google.com","email":"ana@example.com","email_verified":true}"#))
                .as_deref(),
            Some("ana@example.com")
        );
        // Padding is tolerated.
        let padded = format!(
            "h.{}.s",
            base64::engine::general_purpose::URL_SAFE.encode(r#"{"email":"bruno@example.com"}"#)
        );
        assert_eq!(
            email_from_id_token(&padded).as_deref(),
            Some("bruno@example.com")
        );
        for bad in [
            String::new(),
            "only-one-part".into(),
            "h.!!!.s".into(),
            id_token("not json"),
            id_token(r#"{"sub":"1"}"#),
            id_token(r#"{"email":"no-at-sign"}"#),
            id_token(r#"{"email":"two\nlines@example.com"}"#),
            id_token(r#"{"email":42}"#),
        ] {
            assert_eq!(email_from_id_token(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_sign_in_round_trips_in_the_keychain_under_google() {
        let store = FakeKeychain::default();
        assert_eq!(load(&store).unwrap(), None);
        let stored = StoredGoogle {
            refresh_token: "1//made-up-refresh-token".into(),
            scope: format!("openid {MEET_SCOPE}"),
            email: Some("sam@example.com".into()),
        };
        save(&store, &stored).unwrap();
        assert!(store.items.lock().unwrap().contains_key("google"));
        assert_eq!(load(&store).unwrap(), Some(stored.clone()));
        assert!(!stored.notes());
        assert!(!format!("{stored:?}").contains("1//"));
        remove(&store).unwrap();
        remove(&store).unwrap();
        assert_eq!(load(&store).unwrap(), None);

        // Unreadable, or without the Meet scope: none.
        store.set(ACCOUNT, "not json").unwrap();
        assert_eq!(load(&store).unwrap(), None);
        store
            .set(
                ACCOUNT,
                r#"{"refreshToken":"r","scope":"openid email","email":null}"#,
            )
            .unwrap();
        assert_eq!(load(&store).unwrap(), None);
    }
}
