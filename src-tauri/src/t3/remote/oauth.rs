//! The OAuth pieces of signing in to T3 Code's server: PKCE, the authorize
//! link, client registration, the token exchange and the scope check. Pure,
//! apart from drawing random bytes.
//!
//! T3 Code (0.1.12) offers only the `authorization_code` grant with PKCE
//! (S256) and public clients (`token_endpoint_auth_method: none`). It has no
//! refresh token: a sign-in lasts 30 days, then the user approves again. The
//! authorize request takes no `scope`: the person approving picks the access
//! level on T3 Code's page, and the token answer says what was granted.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::error::{AppError, AppResult};

use super::address::RemoteUrl;

/// What PR Status calls itself on T3 Code's approval page and in its list
/// of signed-in clients.
pub const CLIENT_NAME: &str = "PR Status";
/// The scope every sign-in PR Status keeps has: reading threads.
pub const READ_ONLY_SCOPE: &str = "orchestration:read";
/// The scope that lets a client start threads. T3 Code grants it, with
/// [`READ_ONLY_SCOPE`], for the levels Supervised, Auto-accept edits and
/// Auto; the level is the most a thread the client starts may do.
pub const OPERATE_SCOPE: &str = "orchestration:operate";
/// Said when the user approved a level PR Status does not keep: Full
/// access, which adds scopes it never needs.
pub const MSG_ACCESS_NOT_KEPT: &str = "PR Status does not keep a Full access sign-in. Connect again and choose Read-only, or Supervised, Auto-accept edits or Auto to let it start threads there.";
/// Said on a phone when the user approved more than read-only access: a
/// phone never starts a thread, so it keeps nothing that could.
pub const MSG_READ_ONLY_NEEDED: &str =
    "PR Status on a phone needs read-only access. Connect again and choose Read-only.";

/// What a sign-in PR Status keeps lets it do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read threads, and nothing else.
    ReadOnly,
    /// Read threads, and start one when the person asks for it.
    StartThreads,
}
const MSG_NOT_T3: &str = "That address does not look like T3 Code. Check the address.";
const MSG_ELSEWHERE: &str =
    "That address sends the sign-in to another computer, so PR Status stopped. Check the address.";
const MSG_UNEXPECTED: &str = "T3 Code answered the sign-in in a way PR Status does not understand.";

/// Random, unguessable text for the PKCE verifier and the `state`: 32
/// random bytes, base64url without padding (43 characters).
pub fn random_secret() -> AppResult<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| AppError::Other(format!("Could not draw random bytes: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The S256 challenge of a PKCE verifier.
pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// What the address's metadata says about signing in, with every endpoint
/// moved onto the address the user gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInEndpoints {
    /// The `resource` T3 Code issues tokens for (`<its origin>/mcp`).
    pub resource: String,
    /// The issuer, compared with the `iss` on the redirect.
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub register: String,
}

/// The issuer named by `/.well-known/oauth-protected-resource/mcp`, and the
/// resource it protects. Both must be on the user's host.
pub fn parse_protected_resource(url: &RemoteUrl, body: &str) -> AppResult<(String, String)> {
    let value: Value = serde_json::from_str(body).map_err(|_| not_t3())?;
    let resource = value
        .get("resource")
        .and_then(Value::as_str)
        .ok_or_else(not_t3)?;
    let issuer = value
        .get("authorization_servers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .ok_or_else(not_t3)?;
    if !url.same_host(resource) || !url.same_host(issuer) {
        return Err(AppError::InvalidInput(MSG_ELSEWHERE.into()));
    }
    Ok((resource.to_owned(), issuer.to_owned()))
}

/// `/.well-known/oauth-authorization-server`, checked for what PR Status
/// needs (code flow with S256), its endpoints on the user's address.
pub fn parse_authorization_server(
    url: &RemoteUrl,
    resource: String,
    issuer: String,
    body: &str,
) -> AppResult<SignInEndpoints> {
    let value: Value = serde_json::from_str(body).map_err(|_| not_t3())?;
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let lists = |key: &str, want: &str| {
        value
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(want)))
    };
    if !lists("code_challenge_methods_supported", "S256")
        || !lists("response_types_supported", "code")
    {
        return Err(not_t3());
    }
    let endpoint = |key: &str| -> AppResult<String> {
        let advertised = text(key).ok_or_else(not_t3)?;
        url.rebase(advertised)
            .ok_or_else(|| AppError::InvalidInput(MSG_ELSEWHERE.into()))
    };
    Ok(SignInEndpoints {
        resource,
        issuer: text("issuer").map(str::to_owned).unwrap_or(issuer),
        authorize: endpoint("authorization_endpoint")?,
        token: endpoint("token_endpoint")?,
        register: endpoint("registration_endpoint")?,
    })
}

/// The dynamic client registration, with only the fields T3 Code reads.
/// Never a `software_id`: T3 Code reads one value there as "another T3 Code
/// linking to me".
pub fn registration_body(redirect_uri: &str) -> String {
    json!({
        "client_name": CLIENT_NAME,
        "redirect_uris": [redirect_uri],
        "token_endpoint_auth_method": "none",
    })
    .to_string()
}

/// The `client_id` T3 Code issued.
pub fn parse_registration(body: &str) -> AppResult<String> {
    let value: Value = serde_json::from_str(body).map_err(|_| unexpected())?;
    value
        .get("client_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(unexpected)
}

/// Everything the authorize link carries.
pub struct AuthorizeRequest<'a> {
    pub endpoint: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub challenge: &'a str,
    pub state: &'a str,
    pub resource: &'a str,
}

/// The link the user's browser opens to approve PR Status.
pub fn authorize_url(req: &AuthorizeRequest<'_>) -> AppResult<String> {
    let mut url = Url::parse(req.endpoint).map_err(|_| unexpected())?;
    url.query_pairs_mut()
        .clear()
        .append_pair("response_type", "code")
        .append_pair("client_id", req.client_id)
        .append_pair("redirect_uri", req.redirect_uri)
        .append_pair("code_challenge", req.challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", req.state)
        .append_pair("resource", req.resource);
    Ok(url.into())
}

/// The token request, form-encoded.
pub fn token_form(
    code: &str,
    redirect_uri: &str,
    client_id: &str,
    verifier: &str,
    resource: &str,
) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("client_id", client_id)
        .append_pair("code_verifier", verifier)
        .append_pair("resource", resource)
        .finish()
}

/// A token T3 Code granted.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenGrant {
    pub access_token: String,
    pub expires_at: DateTime<Utc>,
    pub scope: String,
}

impl std::fmt::Debug for TokenGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenGrant")
            .field("access_token", &"<hidden>")
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish()
    }
}

/// The token answer (status 200). Anything but a bearer token with an
/// expiry and a scope is refused.
pub fn parse_token(body: &str, now: DateTime<Utc>) -> AppResult<TokenGrant> {
    let value: Value = serde_json::from_str(body).map_err(|_| unexpected())?;
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(unexpected)?;
    let bearer = value
        .get("token_type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("bearer"));
    let expires_in = value
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|s| *s > 0)
        .ok_or_else(unexpected)?;
    if !bearer {
        return Err(unexpected());
    }
    let scope = value
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Ok(TokenGrant {
        access_token: access_token.to_owned(),
        expires_at: now + Duration::seconds(expires_in.min(400 * 24 * 3600)),
        scope,
    })
}

/// A refused token request (status 400): T3 Code's own description when it
/// gave one.
pub fn token_error(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error_description")
                .or_else(|| v.get("error"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "no reason given".to_owned())
}

/// What a grant of `scope` lets PR Status do, when it is one PR Status
/// keeps: exactly `orchestration:read`, or exactly that with
/// `orchestration:operate`. `None` for anything else: a grant without the
/// read scope, and one with any scope beyond those two (Full access adds
/// `settings:write` and `source-control:write`).
pub fn access_of(scope: &str) -> Option<Access> {
    let mut scopes: Vec<&str> = scope.split_whitespace().collect();
    scopes.sort_unstable();
    scopes.dedup();
    if scopes == [READ_ONLY_SCOPE] {
        Some(Access::ReadOnly)
    } else if scopes == [OPERATE_SCOPE, READ_ONLY_SCOPE] {
        Some(Access::StartThreads)
    } else {
        None
    }
}

/// Why a grant of `scope` is not kept by this build, when it is not. A
/// desktop keeps read-only and the levels that can start threads; a phone,
/// which never starts one, keeps read-only alone.
pub fn refusal_of(scope: &str) -> Option<&'static str> {
    match access_of(scope) {
        Some(Access::ReadOnly) => None,
        Some(Access::StartThreads) if cfg!(mobile) => Some(MSG_READ_ONLY_NEEDED),
        Some(Access::StartThreads) => None,
        // A phone offers no other level, so it names none.
        None if cfg!(mobile) => Some(MSG_READ_ONLY_NEEDED),
        None => Some(MSG_ACCESS_NOT_KEPT),
    }
}

fn not_t3() -> AppError {
    AppError::InvalidInput(MSG_NOT_T3.into())
}

fn unexpected() -> AppError {
    AppError::Other(MSG_UNEXPECTED.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn url() -> RemoteUrl {
        RemoteUrl::parse("https://studio.example.ts.net").unwrap()
    }

    #[test]
    fn verifier_and_challenge_match_t3_patterns() {
        let v = random_secret().unwrap();
        assert_eq!(v.len(), 43);
        assert!(
            v.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c))
        );
        assert_ne!(v, random_secret().unwrap());
        let c = challenge_of(&v);
        assert_eq!(c.len(), 43);
        assert!(
            c.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        );
        // RFC 7636 appendix B.
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_carries_pkce_state_and_resource() {
        let link = authorize_url(&AuthorizeRequest {
            endpoint: "https://studio.example.ts.net/oauth/mcp/authorize",
            client_id: "abc.def",
            redirect_uri: "http://127.0.0.1:5555/callback",
            challenge: "CHALLENGE",
            state: "STATE",
            resource: "https://studio.example.ts.net/mcp",
        })
        .unwrap();
        let parsed = Url::parse(&link).unwrap();
        assert_eq!(parsed.path(), "/oauth/mcp/authorize");
        let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
        let get = |k: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("response_type"), Some("code"));
        assert_eq!(get("client_id"), Some("abc.def"));
        assert_eq!(get("redirect_uri"), Some("http://127.0.0.1:5555/callback"));
        assert_eq!(get("code_challenge"), Some("CHALLENGE"));
        assert_eq!(get("code_challenge_method"), Some("S256"));
        assert_eq!(get("state"), Some("STATE"));
        assert_eq!(get("resource"), Some("https://studio.example.ts.net/mcp"));
        assert_eq!(get("scope"), None);
    }

    #[test]
    fn metadata_is_read_and_rebased_onto_the_users_address() {
        let (resource, issuer) = parse_protected_resource(
            &url(),
            r#"{"resource":"http://studio.example.ts.net/mcp","authorization_servers":["http://studio.example.ts.net"],"resource_name":"T3 Code"}"#,
        )
        .unwrap();
        assert_eq!(resource, "http://studio.example.ts.net/mcp");
        let ep = parse_authorization_server(
            &url(),
            resource,
            issuer,
            r#"{"issuer":"http://studio.example.ts.net","authorization_endpoint":"http://studio.example.ts.net/oauth/mcp/authorize","token_endpoint":"http://studio.example.ts.net/oauth/mcp/token","registration_endpoint":"http://studio.example.ts.net/oauth/mcp/register","response_types_supported":["code"],"grant_types_supported":["authorization_code"],"code_challenge_methods_supported":["S256"]}"#,
        )
        .unwrap();
        assert_eq!(
            ep.authorize,
            "https://studio.example.ts.net/oauth/mcp/authorize"
        );
        assert_eq!(ep.token, "https://studio.example.ts.net/oauth/mcp/token");
        assert_eq!(
            ep.register,
            "https://studio.example.ts.net/oauth/mcp/register"
        );
        assert_eq!(ep.issuer, "http://studio.example.ts.net");
    }

    #[test]
    fn metadata_pointing_elsewhere_or_without_s256_is_refused() {
        let err = parse_protected_resource(
            &url(),
            r#"{"resource":"https://evil.example.com/mcp","authorization_servers":["https://evil.example.com"]}"#,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), MSG_ELSEWHERE);
        assert_eq!(
            parse_protected_resource(&url(), "<html>")
                .unwrap_err()
                .to_string(),
            MSG_NOT_T3
        );
        let no_s256 = r#"{"authorization_endpoint":"https://studio.example.ts.net/a","token_endpoint":"https://studio.example.ts.net/t","registration_endpoint":"https://studio.example.ts.net/r","response_types_supported":["code"],"code_challenge_methods_supported":["plain"]}"#;
        assert!(parse_authorization_server(&url(), "r".into(), "i".into(), no_s256).is_err());
        let elsewhere = r#"{"authorization_endpoint":"https://evil.example.com/a","token_endpoint":"https://studio.example.ts.net/t","registration_endpoint":"https://studio.example.ts.net/r","response_types_supported":["code"],"code_challenge_methods_supported":["S256"]}"#;
        assert_eq!(
            parse_authorization_server(&url(), "r".into(), "i".into(), elsewhere)
                .unwrap_err()
                .to_string(),
            MSG_ELSEWHERE
        );
    }

    #[test]
    fn registration_names_pr_status_and_never_claims_a_peer_link() {
        let body: Value =
            serde_json::from_str(&registration_body("http://127.0.0.1:1/callback")).unwrap();
        assert_eq!(body["client_name"], "PR Status");
        assert_eq!(
            body["redirect_uris"],
            json!(["http://127.0.0.1:1/callback"])
        );
        assert!(body.get("software_id").is_none());
        assert_eq!(
            parse_registration(r#"{"client_id":"x.y","client_name":"PR Status"}"#).unwrap(),
            "x.y"
        );
        assert!(parse_registration(r#"{"error":"invalid_redirect_uri"}"#).is_err());
    }

    #[test]
    fn token_form_carries_resource_and_verifier() {
        let form = token_form(
            "c o",
            "http://127.0.0.1:1/callback",
            "id",
            "ver",
            "https://h/mcp",
        );
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
            .into_owned()
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("grant_type".into(), "authorization_code".into()),
                ("code".into(), "c o".into()),
                ("redirect_uri".into(), "http://127.0.0.1:1/callback".into()),
                ("client_id".into(), "id".into()),
                ("code_verifier".into(), "ver".into()),
                ("resource".into(), "https://h/mcp".into()),
            ]
        );
    }

    #[test]
    fn token_answer_is_parsed_and_hidden_from_debug() {
        let now = "2026-12-07T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let grant = parse_token(
            r#"{"access_token":"secret-token","token_type":"Bearer","expires_in":2592000,"scope":"orchestration:read"}"#,
            now,
        )
        .unwrap();
        assert_eq!(grant.scope, "orchestration:read");
        assert_eq!(
            grant.expires_at,
            "2027-01-06T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert!(!format!("{grant:?}").contains("secret-token"));
        for bad in [
            r#"{"token_type":"Bearer","expires_in":10,"scope":"x"}"#,
            r#"{"access_token":"t","token_type":"mac","expires_in":10}"#,
            r#"{"access_token":"t","token_type":"Bearer"}"#,
            r#"{"access_token":"t","token_type":"Bearer","expires_in":0}"#,
            "nope",
        ] {
            assert!(parse_token(bad, now).is_err(), "{bad}");
        }
        assert_eq!(
            token_error(
                r#"{"error":"invalid_grant","error_description":"The authorization code is invalid or expired."}"#
            ),
            "The authorization code is invalid or expired."
        );
        assert_eq!(token_error("x"), "no reason given");
    }

    #[test]
    fn only_read_only_and_the_levels_that_start_threads_are_kept() {
        assert_eq!(access_of("orchestration:read"), Some(Access::ReadOnly));
        assert_eq!(access_of("  orchestration:read "), Some(Access::ReadOnly));
        assert_eq!(
            access_of("orchestration:read orchestration:read"),
            Some(Access::ReadOnly)
        );
        // Supervised, Auto-accept edits and Auto: both scopes, in any order.
        for scope in [
            "orchestration:read orchestration:operate",
            "orchestration:operate   orchestration:read",
        ] {
            assert_eq!(access_of(scope), Some(Access::StartThreads), "{scope}");
            assert_eq!(refusal_of(scope), None);
        }
        assert_eq!(refusal_of("orchestration:read"), None);
        // Full access, a grant without the read scope, and any scope PR
        // Status does not know.
        for scope in [
            "orchestration:read orchestration:operate settings:write source-control:write",
            "orchestration:read settings:write",
            "orchestration:read orchestration:operate terminal:operate",
            "orchestration:operate",
            "",
        ] {
            assert_eq!(access_of(scope), None, "{scope}");
            assert_eq!(refusal_of(scope), Some(MSG_ACCESS_NOT_KEPT));
        }
    }
}
