//! The REST reads behind the runner view, and nothing else.
//!
//! This is read-only by construction: [`RestGet`] has a single `get`, the
//! real client ([`RestClient`]) keeps its HTTP client private and only ever
//! builds GET requests, and every address comes from [`RestPath`], which can
//! name four read endpoints and no other. There is no way through here to
//! register or remove a runner, edit labels, delete anything or re-run a job.

use std::fmt;
use std::future::Future;
use std::time::Duration;

use reqwest::header::{
    ACCEPT, AUTHORIZATION, ETAG, HeaderMap, HeaderValue, IF_NONE_MATCH, USER_AGENT,
};

use crate::error::{AppError, AppResult};
use crate::github::Token;
use crate::github::parse::RateHeaders;

/// GitHub's REST API.
pub const REST_URL: &str = "https://api.github.com";

const TIMEOUT: Duration = Duration::from_secs(20);
const USER_AGENT_VALUE: &str = "pr-status-viewer";
/// Items per page on every list read.
pub(crate) const PER_PAGE: usize = 100;

/// Which workflow runs to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RunStatus {
    Queued,
    InProgress,
}

impl RunStatus {
    fn as_str(self) -> &'static str {
        match self {
            RunStatus::Queued => "queued",
            RunStatus::InProgress => "in_progress",
        }
    }
}

/// Every address the runner view may read. Owner, repo and org names are
/// checked to be plain GitHub names, so none can reach another path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RestPath {
    /// `GET /users/{login}`: whether an owner is a user or an organization.
    Account { login: String },
    /// `GET /repos/{owner}/{name}/actions/runs?status=...`
    Runs {
        owner: String,
        name: String,
        status: RunStatus,
        page: u32,
    },
    /// `GET /repos/{owner}/{name}/actions/runs/{run_id}/jobs?filter=latest`
    Jobs {
        owner: String,
        name: String,
        run_id: u64,
        page: u32,
    },
    /// `GET /orgs/{org}/actions/runners`: GitHub answers it only for a token
    /// that may read an organization's runners.
    OrgRunners { org: String, page: u32 },
}

impl RestPath {
    /// The path and query, starting with `/`. Fails on a name that is not a
    /// plain GitHub name.
    pub(crate) fn path(&self) -> AppResult<String> {
        Ok(match self {
            RestPath::Account { login } => format!("/users/{}", segment(login)?),
            RestPath::Runs {
                owner,
                name,
                status,
                page,
            } => format!(
                "/repos/{}/{}/actions/runs?status={}&per_page={PER_PAGE}&page={page}",
                segment(owner)?,
                segment(name)?,
                status.as_str(),
            ),
            RestPath::Jobs {
                owner,
                name,
                run_id,
                page,
            } => format!(
                "/repos/{}/{}/actions/runs/{run_id}/jobs?filter=latest&per_page={PER_PAGE}&page={page}",
                segment(owner)?,
                segment(name)?,
            ),
            RestPath::OrgRunners { org, page } => format!(
                "/orgs/{}/actions/runners?per_page={PER_PAGE}&page={page}",
                segment(org)?
            ),
        })
    }
}

/// A GitHub owner, repo or org name: letters, digits, `-`, `_` and `.`, and
/// not `.` or `..`.
fn segment(s: &str) -> AppResult<&str> {
    let plain = !s.is_empty()
        && s != "."
        && s != ".."
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if plain {
        Ok(s)
    } else {
        Err(AppError::InvalidInput(format!(
            "\"{s}\" is not a GitHub name."
        )))
    }
}

/// One REST answer, as far as the runner view cares.
#[derive(Debug, Clone, Default)]
pub(crate) struct RestAnswer {
    pub status: u16,
    pub etag: Option<String>,
    /// `X-OAuth-Scopes`, verbatim. `None` when the header is absent (a
    /// fine-grained token or a GitHub App's), `Some("")` for a classic token
    /// with no scopes.
    pub scopes: Option<String>,
    pub rate: RateHeaders,
    /// `x-ratelimit-limit`: requests an hour the token has in all.
    pub limit: Option<u64>,
    pub body: Vec<u8>,
}

/// Reads one REST address. The only operation there is.
pub(crate) trait RestGet: Send + Sync + 'static {
    /// GETs `path`, sending `If-None-Match: etag` when given. `Err` only when
    /// no answer came (network, timeout); every HTTP status is an answer.
    fn get(
        &self,
        path: &RestPath,
        etag: Option<&str>,
    ) -> impl Future<Output = AppResult<RestAnswer>> + Send;
}

/// The real REST reader: GET only.
pub(crate) struct RestClient {
    http: reqwest::Client,
    base: String,
    token: Token,
}

impl fmt::Debug for RestClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestClient")
            .field("base", &self.base)
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

impl RestClient {
    pub(in crate::github) fn new(token: Token, base: &str) -> AppResult<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_VALUE));
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            "x-github-api-version",
            HeaderValue::from_static("2022-11-28"),
        );
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .default_headers(headers)
            .build()
            .map_err(|e| AppError::Other(format!("could not set up the HTTP client: {e}")))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            token,
        })
    }
}

impl RestGet for RestClient {
    async fn get(&self, path: &RestPath, etag: Option<&str>) -> AppResult<RestAnswer> {
        let url = format!("{}{}", self.base, path.path()?);
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.token.0))
            .map_err(|_| AppError::Unauthorized("the token contains invalid characters".into()))?;
        auth.set_sensitive(true);
        let mut request = self.http.get(url).header(AUTHORIZATION, auth);
        if let Some(etag) = etag.and_then(|e| HeaderValue::from_str(e).ok()) {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let resp = request.send().await.map_err(|e| {
            if e.is_timeout() {
                AppError::Network("the request timed out".into())
            } else {
                AppError::from(e.without_url())
            }
        })?;
        let status = resp.status().as_u16();
        let headers = resp.headers();
        let text = |name| {
            headers
                .get(name)
                .and_then(|v: &HeaderValue| v.to_str().ok())
                .map(|v| v.trim().to_owned())
        };
        let etag = text(ETAG.as_str());
        let scopes = text("x-oauth-scopes");
        let rate = RateHeaders {
            remaining: text("x-ratelimit-remaining").and_then(|v| v.parse().ok()),
            reset: text("x-ratelimit-reset").and_then(|v| v.parse().ok()),
            retry_after: text("retry-after").and_then(|v| v.parse().ok()),
        };
        let limit = text("x-ratelimit-limit").and_then(|v| v.parse().ok());
        let body = resp
            .bytes()
            .await
            .map_err(|e| AppError::from(e.without_url()))?
            .to_vec();
        Ok(RestAnswer {
            status,
            etag,
            scopes,
            rate,
            limit,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_the_four_read_endpoints() {
        let runs = RestPath::Runs {
            owner: "acme".into(),
            name: "app".into(),
            status: RunStatus::Queued,
            page: 1,
        };
        assert_eq!(
            runs.path().unwrap(),
            "/repos/acme/app/actions/runs?status=queued&per_page=100&page=1"
        );
        let jobs = RestPath::Jobs {
            owner: "acme".into(),
            name: "app.js".into(),
            run_id: 42,
            page: 2,
        };
        assert_eq!(
            jobs.path().unwrap(),
            "/repos/acme/app.js/actions/runs/42/jobs?filter=latest&per_page=100&page=2"
        );
        let org = RestPath::OrgRunners {
            org: "acme".into(),
            page: 1,
        };
        assert_eq!(
            org.path().unwrap(),
            "/orgs/acme/actions/runners?per_page=100&page=1"
        );
        let account = RestPath::Account {
            login: "some-one".into(),
        };
        assert_eq!(account.path().unwrap(), "/users/some-one");
    }

    #[test]
    fn names_cannot_reach_another_path() {
        for bad in ["", ".", "..", "a/b", "a?x=1", "a b", "a%2f", "a#b"] {
            let path = RestPath::OrgRunners {
                org: bad.into(),
                page: 1,
            };
            assert!(path.path().is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn debug_hides_token() {
        let client = RestClient::new(Token("ghp_secret_value".into()), REST_URL).unwrap();
        let shown = format!("{client:?}");
        assert!(!shown.contains("ghp_secret_value"));
    }
}
