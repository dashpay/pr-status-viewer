//! Pure parsing of the REST answers the runner view reads: workflow runs,
//! their jobs, an organization's runners and an account's kind. GitHub's
//! JSON is read tolerantly: unknown fields are ignored, missing ones are
//! `None`, and an entry without an id is skipped.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::github::parse::RateHeaders;
use crate::model::Runner;

/// One workflow run, as far as the runner view cares.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunInfo {
    pub id: u64,
    /// The workflow's name.
    pub name: Option<String>,
    pub head_branch: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    /// The PR the run is for, when GitHub names one in the same repository.
    pub pr_number: Option<u64>,
    /// The repository owner's login and whether it is an organization, when
    /// the run names them.
    pub owner: Option<(String, OwnerKind)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RunsPage {
    pub runs: Vec<RunInfo>,
    /// Entries on the page, counted before any were skipped.
    pub on_page: usize,
    pub total: Option<u64>,
}

/// One job of a workflow run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct JobInfo {
    pub id: u64,
    pub run_id: u64,
    pub name: String,
    pub workflow_name: Option<String>,
    /// GitHub's `status`: "queued", "in_progress", "completed", "waiting"...
    pub status: String,
    pub labels: Vec<String>,
    pub runner_name: Option<String>,
    pub runner_group_name: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub head_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct JobsPage {
    pub jobs: Vec<JobInfo>,
    pub on_page: usize,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RunnersPage {
    pub runners: Vec<Runner>,
    pub on_page: usize,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnerKind {
    Organization,
    /// A user, or anything that is not an organization.
    User,
}

impl OwnerKind {
    fn from_type(t: &str) -> Self {
        if t.eq_ignore_ascii_case("organization") {
            OwnerKind::Organization
        } else {
            OwnerKind::User
        }
    }
}

// ---- Wire shapes ----

#[derive(Deserialize)]
struct RunsWire {
    total_count: Option<u64>,
    /// Required: an answer without it is a surprise, not an empty list.
    workflow_runs: Vec<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RunWire {
    id: Option<u64>,
    name: Option<String>,
    head_branch: Option<String>,
    created_at: Option<String>,
    pull_requests: Vec<PrWire>,
    repository: Option<RepoWire>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PrWire {
    number: Option<u64>,
    base: Option<PrEndWire>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PrEndWire {
    repo: Option<RepoWire>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RepoWire {
    full_name: Option<String>,
    url: Option<String>,
    owner: Option<OwnerWire>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OwnerWire {
    login: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct JobsWire {
    total_count: Option<u64>,
    /// Required: an answer without it is a surprise, not an empty list.
    jobs: Vec<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct JobWire {
    id: Option<u64>,
    run_id: Option<u64>,
    name: Option<String>,
    workflow_name: Option<String>,
    status: Option<String>,
    labels: Vec<Value>,
    runner_name: Option<String>,
    runner_group_name: Option<String>,
    created_at: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    head_branch: Option<String>,
}

#[derive(Deserialize)]
struct RunnersWire {
    total_count: Option<u64>,
    /// Required: an answer without it is a surprise, not an empty list.
    runners: Vec<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RunnerWire {
    id: Option<u64>,
    name: Option<String>,
    os: Option<String>,
    status: Option<String>,
    busy: Option<bool>,
    labels: Vec<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AccountWire {
    #[serde(rename = "type")]
    kind: Option<String>,
}

// ---- Parsers ----

/// A page of `GET /repos/{repo}/actions/runs`. `repo` is `owner/name`, to
/// tell a PR in the same repository from one elsewhere.
pub(crate) fn parse_runs(body: &[u8], repo: &str) -> AppResult<RunsPage> {
    let wire: RunsWire = serde_json::from_slice(body)?;
    let on_page = wire.workflow_runs.len();
    let runs = wire
        .workflow_runs
        .into_iter()
        .filter_map(|v| serde_json::from_value::<RunWire>(v).ok())
        .filter_map(|run| {
            let id = run.id?;
            let owner = run.repository.as_ref().and_then(|r| {
                let o = r.owner.as_ref()?;
                Some((o.login.clone()?, OwnerKind::from_type(o.kind.as_deref()?)))
            });
            let pr_number = run
                .pull_requests
                .iter()
                .find(|pr| {
                    pr.base
                        .as_ref()
                        .and_then(|b| b.repo.as_ref())
                        .is_some_and(|r| same_repo_wire(r, repo))
                })
                .and_then(|pr| pr.number);
            Some(RunInfo {
                id,
                name: non_empty(run.name),
                head_branch: non_empty(run.head_branch),
                created_at: time(run.created_at.as_deref()),
                pr_number,
                owner,
            })
        })
        .collect();
    Ok(RunsPage {
        runs,
        on_page,
        total: wire.total_count,
    })
}

/// A page of `GET /repos/{repo}/actions/runs/{id}/jobs`.
pub(crate) fn parse_jobs(body: &[u8]) -> AppResult<JobsPage> {
    let wire: JobsWire = serde_json::from_slice(body)?;
    let on_page = wire.jobs.len();
    let jobs = wire
        .jobs
        .into_iter()
        .filter_map(|v| serde_json::from_value::<JobWire>(v).ok())
        .filter_map(|job| {
            Some(JobInfo {
                id: job.id?,
                run_id: job.run_id?,
                name: job.name.unwrap_or_default(),
                workflow_name: non_empty(job.workflow_name),
                status: job.status.unwrap_or_default(),
                labels: labels(job.labels),
                runner_name: non_empty(job.runner_name),
                runner_group_name: non_empty(job.runner_group_name),
                created_at: time(job.created_at.as_deref()),
                started_at: time(job.started_at.as_deref()),
                completed_at: time(job.completed_at.as_deref()),
                head_branch: non_empty(job.head_branch),
            })
        })
        .collect();
    Ok(JobsPage {
        jobs,
        on_page,
        total: wire.total_count,
    })
}

/// A page of `GET /orgs/{org}/actions/runners`.
pub(crate) fn parse_runners(body: &[u8]) -> AppResult<RunnersPage> {
    let wire: RunnersWire = serde_json::from_slice(body)?;
    let on_page = wire.runners.len();
    let runners = wire
        .runners
        .into_iter()
        .filter_map(|v| serde_json::from_value::<RunnerWire>(v).ok())
        .filter_map(|r| {
            let name = r.name.unwrap_or_default();
            Some(Runner {
                id: r.id?,
                machine: machine_of(&name).to_owned(),
                name,
                os: r.os.unwrap_or_default(),
                online: r
                    .status
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("online")),
                busy: r.busy.unwrap_or(false),
                labels: labels(r.labels),
            })
        })
        .collect();
    Ok(RunnersPage {
        runners,
        on_page,
        total: wire.total_count,
    })
}

/// The machine a runner is on, by its name: the name without the made-up
/// ending of a runner that takes one job and goes (`host-light-1a2b3c` is on
/// `host-light`). The ending is six or more hexadecimal digits, so
/// `box-1` and `box-linux-arm64` are names of their own.
pub(crate) fn machine_of(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((machine, end))
            if !machine.is_empty()
                && end.len() >= 6
                && end.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            machine
        }
        _ => name,
    }
}

/// `GET /users/{login}`: a user or an organization.
pub(crate) fn parse_account_kind(body: &[u8]) -> AppResult<OwnerKind> {
    let wire: AccountWire = serde_json::from_slice(body)?;
    wire.kind
        .as_deref()
        .map(OwnerKind::from_type)
        .ok_or_else(|| AppError::Decode("the account has no type".into()))
}

/// The scopes in an `X-OAuth-Scopes` header, lower-cased.
pub(crate) fn parse_scopes(header: &str) -> Vec<String> {
    header
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Why a REST answer is not data.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Refusal {
    /// GitHub's rate limit (primary or secondary); no reads before `until`.
    RateLimited { until: DateTime<Utc> },
    /// 401.
    Unauthorized,
    /// 403 that is not a rate limit, with GitHub's message.
    Forbidden(String),
    /// 404.
    NotFound,
    /// Anything else, as one plain sentence.
    Other(String),
}

/// What an HTTP status means for the runner view. `Ok(())` for 2xx and 304.
pub(crate) fn classify(
    status: u16,
    rate: &RateHeaders,
    body: &[u8],
    now: DateTime<Utc>,
) -> Result<(), Refusal> {
    let message = || {
        serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default()
    };
    match status {
        200..=299 | 304 => Ok(()),
        401 => Err(Refusal::Unauthorized),
        403 | 429 => {
            let msg = message();
            let limited = status == 429
                || rate.remaining == Some(0)
                || rate.retry_after.is_some()
                || msg.to_ascii_lowercase().contains("rate limit");
            if limited {
                Err(Refusal::RateLimited {
                    until: reset_time(rate, now),
                })
            } else {
                Err(Refusal::Forbidden(msg))
            }
        }
        404 => Err(Refusal::NotFound),
        500..=599 => Err(Refusal::Other(format!(
            "GitHub had a problem answering (HTTP {status})."
        ))),
        _ => Err(Refusal::Other(format!(
            "GitHub gave an unexpected answer (HTTP {status})."
        ))),
    }
}

/// When the rate limit lifts: `retry-after`, else `x-ratelimit-reset`, else
/// a minute from now.
pub(crate) fn reset_time(rate: &RateHeaders, now: DateTime<Utc>) -> DateTime<Utc> {
    rate.retry_after
        .and_then(|s| i64::try_from(s).ok())
        .map(|s| now + chrono::Duration::seconds(s))
        .or_else(|| rate.reset.and_then(|t| DateTime::from_timestamp(t, 0)))
        .filter(|at| *at > now)
        .unwrap_or_else(|| now + chrono::Duration::seconds(60))
}

fn labels(raw: Vec<Value>) -> Vec<String> {
    // Jobs give labels as strings; runners as objects with a `name`.
    raw.into_iter()
        .filter_map(|v| match v {
            Value::String(s) => Some(s),
            Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .filter(|s| !s.trim().is_empty())
        .collect()
}

fn same_repo_wire(r: &RepoWire, repo: &str) -> bool {
    if let Some(full) = &r.full_name {
        return full.eq_ignore_ascii_case(repo);
    }
    // A PR's base repo comes as `{ id, url, name }`, the url being the API's.
    let tail = format!("/repos/{}", repo.to_ascii_lowercase());
    r.url
        .as_deref()
        .is_some_and(|url| url.to_ascii_lowercase().ends_with(&tail))
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

fn time(s: Option<&str>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/github/runners/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, h, m, s).unwrap()
    }

    #[test]
    fn runs_page() {
        let page = parse_runs(&fixture("runs_queued.json"), "acme/rocket").unwrap();
        assert_eq!(page.total, Some(3));
        assert_eq!(page.on_page, 3);
        // The entry without an id is skipped.
        assert_eq!(page.runs.len(), 2);
        let first = &page.runs[0];
        assert_eq!(first.id, 9001);
        assert_eq!(first.name.as_deref(), Some("Tests"));
        assert_eq!(first.head_branch.as_deref(), Some("feat/faster"));
        assert_eq!(first.created_at, Some(at(10, 0, 0)));
        assert_eq!(first.pr_number, Some(77));
        assert_eq!(
            first.owner,
            Some(("acme".to_owned(), OwnerKind::Organization))
        );
        // A PR whose base is another repository is not this run's PR.
        assert_eq!(page.runs[1].pr_number, None);
    }

    #[test]
    fn runs_page_with_nothing() {
        let page = parse_runs(br#"{"total_count":0,"workflow_runs":[]}"#, "a/b").unwrap();
        assert_eq!(
            page,
            RunsPage {
                runs: vec![],
                on_page: 0,
                total: Some(0)
            }
        );
        assert!(parse_runs(b"{}", "a/b").is_err());
        assert!(parse_runs(b"not json", "a/b").is_err());
    }

    #[test]
    fn jobs_page() {
        let page = parse_jobs(&fixture("jobs_9001.json")).unwrap();
        assert_eq!(page.total, Some(4));
        assert_eq!(page.jobs.len(), 4);
        let running = &page.jobs[0];
        assert_eq!(running.id, 50001);
        assert_eq!(running.run_id, 9001);
        assert_eq!(running.name, "Build / Build JS");
        assert_eq!(running.workflow_name.as_deref(), Some("Tests"));
        assert_eq!(running.status, "in_progress");
        assert_eq!(running.labels, vec!["rocket-x64-small"]);
        assert_eq!(
            running.runner_name.as_deref(),
            Some("hostalpha-small-a1b2c3")
        );
        assert_eq!(running.runner_group_name.as_deref(), Some("rocket-small"));
        assert_eq!(running.started_at, Some(at(10, 2, 0)));
        let queued = &page.jobs[1];
        assert_eq!(queued.status, "queued");
        // An empty runner name or group means none.
        assert_eq!(queued.runner_name, None);
        assert_eq!(queued.runner_group_name, None);
    }

    #[test]
    fn org_runners_page() {
        let page = parse_runners(&fixture("org_runners.json")).unwrap();
        assert_eq!(page.total, Some(3));
        assert_eq!(
            page.runners,
            vec![
                Runner {
                    id: 11,
                    name: "hostalpha-small-a1b2c3".into(),
                    machine: "hostalpha-small".into(),
                    os: "Linux".into(),
                    online: true,
                    busy: true,
                    labels: vec![
                        "self-hosted".into(),
                        "Linux".into(),
                        "X64".into(),
                        "rocket-x64-small".into()
                    ],
                },
                Runner {
                    id: 12,
                    name: "hostbeta-small-d4e5f6".into(),
                    machine: "hostbeta-small".into(),
                    os: "Linux".into(),
                    online: true,
                    busy: false,
                    labels: vec![
                        "self-hosted".into(),
                        "Linux".into(),
                        "X64".into(),
                        "rocket-x64-small".into()
                    ],
                },
                Runner {
                    id: 13,
                    name: "hostgamma-big-778899".into(),
                    machine: "hostgamma-big".into(),
                    os: "Linux".into(),
                    online: false,
                    busy: false,
                    labels: vec!["self-hosted".into(), "rocket-x64-big".into()],
                },
            ]
        );
    }

    #[test]
    fn a_made_up_ending_is_not_part_of_the_machine() {
        for (name, machine) in [
            ("host-light-1a2b3c", "host-light"),
            ("host-fast-build-cafebabe", "host-fast-build"),
            ("host-1", "host-1"),
            ("box-2-runner-3", "box-2-runner-3"),
            ("box-linux-arm64", "box-linux-arm64"),
            ("box-spare", "box-spare"),
            ("spare", "spare"),
            ("-abcdef", "-abcdef"),
            ("", ""),
        ] {
            assert_eq!(machine_of(name), machine, "{name}");
        }
    }

    #[test]
    fn account_kind() {
        assert_eq!(
            parse_account_kind(br#"{"login":"acme","type":"Organization"}"#).unwrap(),
            OwnerKind::Organization
        );
        assert_eq!(
            parse_account_kind(br#"{"login":"someone","type":"User"}"#).unwrap(),
            OwnerKind::User
        );
        assert!(parse_account_kind(br#"{"login":"x"}"#).is_err());
    }

    #[test]
    fn scopes() {
        assert_eq!(
            parse_scopes("repo, read:org, Admin:Org"),
            vec!["repo", "read:org", "admin:org"]
        );
        assert!(parse_scopes("").is_empty());
    }

    #[test]
    fn classify_answers() {
        let now = at(12, 0, 0);
        let none = RateHeaders::default();
        assert_eq!(classify(200, &none, b"{}", now), Ok(()));
        assert_eq!(classify(304, &none, b"", now), Ok(()));
        assert_eq!(classify(401, &none, b"{}", now), Err(Refusal::Unauthorized));
        assert_eq!(classify(404, &none, b"{}", now), Err(Refusal::NotFound));
        assert_eq!(
            classify(
                403,
                &none,
                br#"{"message":"You must be an org admin or have the manage_runners:org scope"}"#,
                now
            ),
            Err(Refusal::Forbidden(
                "You must be an org admin or have the manage_runners:org scope".into()
            ))
        );
        let spent = RateHeaders {
            remaining: Some(0),
            reset: Some(at(12, 30, 0).timestamp()),
            retry_after: None,
        };
        assert_eq!(
            classify(
                403,
                &spent,
                br#"{"message":"API rate limit exceeded"}"#,
                now
            ),
            Err(Refusal::RateLimited {
                until: at(12, 30, 0)
            })
        );
        let secondary = RateHeaders {
            remaining: Some(4000),
            reset: None,
            retry_after: Some(90),
        };
        assert_eq!(
            classify(403, &secondary, b"{}", now),
            Err(Refusal::RateLimited {
                until: at(12, 1, 30)
            })
        );
        assert_eq!(
            classify(429, &none, b"", now),
            Err(Refusal::RateLimited {
                until: at(12, 1, 0)
            })
        );
        assert!(matches!(
            classify(502, &none, b"", now),
            Err(Refusal::Other(_))
        ));
    }
}
