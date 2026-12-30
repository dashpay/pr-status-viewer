//! The self-hosted runners the tracked projects use.
//!
//! Two reads over GitHub's REST API, both GET only (see [`rest`]):
//!
//! - the jobs: for each tracked project, its queued and in-progress workflow
//!   runs, then each run's latest jobs. Those for a self-hosted runner
//!   ([`is_self_hosted`]) say what waits, what runs and on which machine.
//!   Needs only the access the app already has, so everyone gets it.
//! - the runners: for each organization that owns a tracked project, its
//!   registered runners. GitHub gives them only to an organization admin
//!   whose token has `admin:org`, or to a fine-grained token that may read
//!   runners. The app never asks for either: it calls the endpoint when the
//!   token's `X-OAuth-Scopes` already has the scope,
//!   and tries it for a token that does not say its scopes. A refusal means
//!   [`RunnerList::Unavailable`], is remembered for [`REFUSAL_KEEP`], and is
//!   not an error.
//!
//! One read makes at most [`MAX_CALLS`] requests, one after the other: the
//! run lists, the owners' kinds (once per client), the runner lists, then
//! the jobs of the runs never read, or read longest ago, first. A run there was no request left for
//! keeps the jobs last read for it. Every list is asked with
//! `If-None-Match`: an unchanged one costs nothing of GitHub's rate limit. A
//! read stops at a rate-limit answer, and when less than a fifth of the
//! hour's requests is left, so the rest stays for the user's other tools.
//!
//! The reader lives in the `GitHubClient`, so what it remembers lasts as
//! long as the token. What several reads add up to is [`RunnerBook`]'s.

mod book;
mod parse;
pub(crate) mod rest;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Utc};

use crate::model::{Runner, RunnerJob, RunnerJobState, RunnerList, RunnerOrg};
use book::label_key;
use parse::{JobInfo, OwnerKind, Refusal, RunInfo, machine_of};
use rest::{PER_PAGE, RestAnswer, RestGet, RestPath, RunStatus};

pub use book::{RunnerBook, TakenJob};
pub use rest::REST_URL;

/// Most REST requests one read may make. REST's limit (5000 an hour) is
/// shared with the user's other tools.
pub const MAX_CALLS: u32 = 40;
/// Pages of runs read per project and status.
const MAX_RUN_PAGES: u32 = 2;
/// Pages of jobs read per run.
const MAX_JOB_PAGES: u32 = 3;
/// Pages of runners read per organization.
const MAX_RUNNER_PAGES: u32 = 5;
/// Cached answers unused for this long are dropped.
const CACHE_KEEP: chrono::TimeDelta = chrono::TimeDelta::minutes(30);
/// A refused runner list is asked for again after this long.
const REFUSAL_KEEP: chrono::TimeDelta = chrono::TimeDelta::hours(1);

/// The runner group GitHub puts its own hosted runners in.
const GITHUB_HOSTED_GROUP: &str = "GitHub Actions";

/// Shown while GitHub's rate limit is used up, or nearly.
pub const MSG_RATE_LIMITED: &str =
    "GitHub's rate limit is nearly used up. The runners are read again once it resets.";
/// Why a read failed when GitHub gave no answer.
const UNREACHABLE: &str = "GitHub could not be reached.";
/// Shown for an organization not read yet.
pub const MSG_NOT_READ: &str = "Not read yet.";

/// What one read of the runners found.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnersRead {
    /// Per tracked project, in the order asked.
    pub projects: Vec<(String, ProjectJobs)>,
    /// Per organization that owns a tracked project, in the order of its
    /// first project. `None`: not read this time (rate limit, or no calls
    /// left); the last listing stands.
    pub orgs: Vec<(String, Option<RunnerOrg>)>,
    /// GitHub's rate limit stopped the read; no reads before this.
    pub rate_limited_until: Option<DateTime<Utc>>,
    /// GitHub gave no answer at all, which stopped the read.
    pub unreachable: bool,
    /// Requests made.
    pub calls: u32,
    /// Of those, the ones answered "not modified" (free on GitHub's limit).
    pub not_modified: u32,
}

/// What came of reading one project's jobs.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectJobs {
    Read(FoundJobs),
    /// The read failed, in one plain sentence.
    Failed(String),
}

/// One project's jobs for self-hosted runners.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FoundJobs {
    /// Queued and running.
    pub jobs: Vec<RunnerJob>,
    /// Those a runner took, running or finished, of the runs still active.
    pub taken: Vec<TakenJob>,
    /// Active runs whose jobs were never read, for want of requests.
    pub runs_not_read: u32,
}

/// Reads the runners over REST. One per GitHub client (token).
pub(crate) struct RunnerReader<H> {
    rest: H,
    cache: Mutex<Cache>,
}

impl<H: fmt::Debug> fmt::Debug for RunnerReader<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunnerReader")
            .field("rest", &self.rest)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct Cache {
    /// The last 2xx answer to each address that came with an ETag.
    answers: HashMap<String, CachedAnswer>,
    /// Owner login (lower-cased) to its kind.
    owners: HashMap<String, OwnerKind>,
    /// The token's scopes, from the last `X-OAuth-Scopes` header seen.
    /// `None` while no answer has carried the header.
    scopes: Option<Vec<String>>,
    /// Organizations (lower-cased) whose runner list GitHub refused, and
    /// when.
    refused: HashMap<String, DateTime<Utc>>,
    /// The labels of each organization's runners (lower-cased key), from its
    /// last listing.
    labels: HashMap<String, Vec<String>>,
    /// Whether the jobs seen with a set of labels (`book::label_key`) ran
    /// on a self-hosted runner. A label alone does not say: GitHub's own
    /// runners can have any name too.
    ran_self_hosted: HashMap<(String, Vec<String>), bool>,
}

#[derive(Debug)]
struct CachedAnswer {
    etag: String,
    body: Vec<u8>,
    /// When GitHub last gave or confirmed it.
    read: DateTime<Utc>,
    /// When it was last of use, also without asking GitHub.
    used: DateTime<Utc>,
}

/// One read in progress.
struct Read {
    now: DateTime<Utc>,
    calls: u32,
    not_modified: u32,
    limited_until: Option<DateTime<Utc>>,
    unreachable: bool,
}

/// A run whose jobs are to be read.
struct RunToRead {
    repo: String,
    owner: String,
    name: String,
    run: RunInfo,
    status: RunStatus,
    /// When its jobs were last read; `None`: never (or long ago).
    last_read: Option<DateTime<Utc>>,
}

enum Got {
    Body(Vec<u8>),
    Refused(Refusal),
    /// No answer at all (network), in one plain sentence.
    NoAnswer(String),
    /// No calls left in this read.
    OutOfCalls,
}

impl<H: RestGet> RunnerReader<H> {
    pub(crate) fn new(rest: H) -> Self {
        Self {
            rest,
            cache: Mutex::new(Cache::default()),
        }
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// One read for `projects` (`owner/name`). Never fails: every problem is
    /// in the answer.
    pub(crate) async fn read(&self, projects: &[String], now: DateTime<Utc>) -> RunnersRead {
        let mut read = Read {
            now,
            calls: 0,
            not_modified: 0,
            limited_until: None,
            unreachable: false,
        };
        let projects: Vec<(String, String, String)> = unique(projects)
            .into_iter()
            .filter_map(|repo| {
                let (owner, name) = repo.split_once('/')?;
                Some((repo.clone(), owner.to_owned(), name.to_owned()))
            })
            .collect();

        // 1. The run lists: every project's queued runs, then the running ones.
        let mut runs: HashMap<String, Vec<(RunInfo, RunStatus)>> = HashMap::new();
        let mut failed: HashMap<String, String> = HashMap::new();
        for status in [RunStatus::Queued, RunStatus::InProgress] {
            for (repo, owner, name) in &projects {
                if failed.contains_key(repo) {
                    continue;
                }
                match self.runs(&mut read, repo, owner, name, status).await {
                    Ok(found) => {
                        let list = runs.entry(repo.clone()).or_default();
                        for run in found {
                            if !list.iter().any(|(r, _)| r.id == run.id) {
                                list.push((run, status));
                            }
                        }
                    }
                    Err(why) => {
                        failed.insert(repo.clone(), why);
                    }
                }
            }
        }
        {
            let mut cache = self.cache();
            for run in runs.values().flatten().map(|(r, _)| r) {
                if let Some((login, kind)) = &run.owner {
                    cache.owners.insert(login.to_ascii_lowercase(), *kind);
                }
            }
        }

        // 2. The owners that are organizations, and their runner lists.
        let mut owners: Vec<String> = Vec::new();
        for (_, owner, _) in &projects {
            if !owners.iter().any(|o| o.eq_ignore_ascii_case(owner)) {
                owners.push(owner.clone());
            }
        }
        let mut orgs = Vec::new();
        for owner in owners {
            match self.owner_kind(&mut read, &owner).await {
                Some(OwnerKind::User) => {}
                Some(OwnerKind::Organization) => {
                    let listed = self.org_runners(&mut read, &owner).await;
                    orgs.push((owner, listed));
                }
                // Unknown for now: not shown until it is known.
                None => {}
            }
        }
        let labels: Vec<String> = {
            let cache = self.cache();
            cache.labels.values().flatten().cloned().collect()
        };

        // 3. The jobs: the runs never read, then the ones read longest ago,
        // so that none is left out for good; queued ones first among equals.
        let mut order: Vec<RunToRead> = Vec::new();
        for (repo, owner, name) in &projects {
            for (run, status) in runs.get(repo).into_iter().flatten() {
                order.push(RunToRead {
                    repo: repo.clone(),
                    owner: owner.clone(),
                    name: name.clone(),
                    run: run.clone(),
                    status: *status,
                    last_read: self.last_read(owner, name, run.id),
                });
            }
        }
        order.sort_by(|a, b| {
            let rank = |s: RunStatus| u8::from(s != RunStatus::Queued);
            a.last_read
                .cmp(&b.last_read)
                .then_with(|| rank(a.status).cmp(&rank(b.status)))
                .then_with(|| a.run.created_at.cmp(&b.run.created_at))
                .then_with(|| a.run.id.cmp(&b.run.id))
        });
        let mut found: Vec<(RunToRead, Vec<JobInfo>)> = Vec::new();
        let mut not_read: HashMap<String, u32> = HashMap::new();
        for run in order {
            if failed.contains_key(&run.repo) {
                continue;
            }
            match self
                .run_jobs(&mut read, &run.owner, &run.name, run.run.id)
                .await
            {
                Ok(Some(jobs)) => found.push((run, jobs)),
                Ok(None) => *not_read.entry(run.repo).or_default() += 1,
                Err(why) => {
                    failed.insert(run.repo, why);
                }
            }
        }

        // 4. Which of them are for a self-hosted runner. What the jobs that
        // ran say about their labels goes first, for the ones that wait.
        let mut jobs: HashMap<String, FoundJobs> = HashMap::new();
        {
            let mut cache = self.cache();
            for (run, list) in &found {
                for job in list {
                    if let Some(self_hosted) = ran_on_self_hosted(job) {
                        let key = label_key(&run.owner, &job.labels);
                        cache.ran_self_hosted.insert(key, self_hosted);
                    }
                }
            }
            for (run, list) in &found {
                let project = jobs.entry(run.repo.clone()).or_default();
                for job in list {
                    let ran = cache
                        .ran_self_hosted
                        .get(&label_key(&run.owner, &job.labels));
                    if !is_self_hosted(job, ran.copied(), &labels) {
                        continue;
                    }
                    project.taken.extend(taken_job(job));
                    if let Some(job) = runner_job(&run.repo, &run.run, job)
                        && !project.jobs.iter().any(|j| j.job_id == job.job_id)
                    {
                        project.jobs.push(job);
                    }
                }
            }
        }

        self.forget_unused(now);
        let projects = projects
            .into_iter()
            .map(|(repo, _, _)| {
                let outcome = match failed.remove(&repo) {
                    Some(why) => ProjectJobs::Failed(why),
                    None => {
                        let mut found = jobs.remove(&repo).unwrap_or_default();
                        sort_jobs(&mut found.jobs);
                        found.runs_not_read = not_read.remove(&repo).unwrap_or(0);
                        ProjectJobs::Read(found)
                    }
                };
                (repo, outcome)
            })
            .collect();
        RunnersRead {
            projects,
            orgs,
            rate_limited_until: read.limited_until,
            unreachable: read.unreachable,
            calls: read.calls,
            not_modified: read.not_modified,
        }
    }

    /// One project's runs with `status`, up to `MAX_RUN_PAGES` pages.
    async fn runs(
        &self,
        read: &mut Read,
        repo: &str,
        owner: &str,
        name: &str,
        status: RunStatus,
    ) -> Result<Vec<RunInfo>, String> {
        let mut out = Vec::new();
        for page in 1..=MAX_RUN_PAGES {
            let path = RestPath::Runs {
                owner: owner.to_owned(),
                name: name.to_owned(),
                status,
                page,
            };
            let body = match self.get(read, &path).await {
                Got::Body(body) => body,
                // What was read so far still counts.
                Got::OutOfCalls if page > 1 => break,
                Got::OutOfCalls => return Err(out_of_calls()),
                Got::Refused(Refusal::NotFound) => {
                    return Err(format!(
                        "{repo} does not exist, or your GitHub account cannot see its workflow runs."
                    ));
                }
                Got::Refused(why) => return Err(refusal_sentence(&why)),
                Got::NoAnswer(why) => return Err(why),
            };
            let parsed = parse::parse_runs(&body, repo).map_err(|e| {
                log::debug!("runs of {repo}: {e}");
                "GitHub's list of workflow runs could not be read.".to_owned()
            })?;
            out.extend(parsed.runs);
            let more = parsed.on_page >= PER_PAGE
                && parsed
                    .total
                    .is_some_and(|t| t > u64::from(page) * PER_PAGE as u64);
            if !more {
                break;
            }
        }
        Ok(out)
    }

    /// The latest jobs of one run. A run that is gone (404) has none. Out of
    /// calls: the jobs last read for it, or `None` when there are none.
    async fn run_jobs(
        &self,
        read: &mut Read,
        owner: &str,
        name: &str,
        run_id: u64,
    ) -> Result<Option<Vec<JobInfo>>, String> {
        let mut out = Vec::new();
        for page in 1..=MAX_JOB_PAGES {
            let path = RestPath::Jobs {
                owner: owner.to_owned(),
                name: name.to_owned(),
                run_id,
                page,
            };
            let body = match self.get(read, &path).await {
                Got::Body(body) => body,
                Got::OutOfCalls => match self.cached_body(&path, read.now) {
                    Some(body) => body,
                    None if page == 1 => return Ok(None),
                    None => break,
                },
                Got::Refused(Refusal::NotFound) => break,
                Got::Refused(why) => return Err(refusal_sentence(&why)),
                Got::NoAnswer(why) => return Err(why),
            };
            let parsed = parse::parse_jobs(&body).map_err(|e| {
                log::debug!("jobs of run {run_id}: {e}");
                "GitHub's list of workflow jobs could not be read.".to_owned()
            })?;
            out.extend(parsed.jobs);
            let more = parsed.on_page >= PER_PAGE
                && parsed
                    .total
                    .is_some_and(|t| t > u64::from(page) * PER_PAGE as u64);
            if !more {
                break;
            }
        }
        Ok(Some(out))
    }

    /// Whether `owner` is an organization: known from a run list or an
    /// earlier read, else asked once. `None` when it could not be told.
    async fn owner_kind(&self, read: &mut Read, owner: &str) -> Option<OwnerKind> {
        let key = owner.to_ascii_lowercase();
        if let Some(kind) = self.cache().owners.get(&key) {
            return Some(*kind);
        }
        let path = RestPath::Account {
            login: owner.to_owned(),
        };
        match self.get(read, &path).await {
            Got::Body(body) => {
                let kind = parse::parse_account_kind(&body).ok()?;
                self.cache().owners.insert(key, kind);
                Some(kind)
            }
            _ => None,
        }
    }

    /// One organization's runners, when the token can list them. `None`
    /// when it was not read (rate limit, or no calls left).
    async fn org_runners(&self, read: &mut Read, org: &str) -> Option<RunnerOrg> {
        let key = org.to_ascii_lowercase();
        let unavailable = || Some(org_entry(org, RunnerList::Unavailable, None, Vec::new()));
        {
            let cache = self.cache();
            let lacks_scope = cache
                .scopes
                .as_deref()
                .is_some_and(|s| !can_list_runners(s));
            let refused = cache
                .refused
                .get(&key)
                .is_some_and(|at| read.now - *at < REFUSAL_KEEP);
            if lacks_scope || refused {
                return unavailable();
            }
        }
        let mut runners: Vec<Runner> = Vec::new();
        for page in 1..=MAX_RUNNER_PAGES {
            let path = RestPath::OrgRunners {
                org: org.to_owned(),
                page,
            };
            let body = match self.get(read, &path).await {
                Got::Body(body) => body,
                Got::OutOfCalls | Got::Refused(Refusal::RateLimited { .. }) => return None,
                // Not for this token, or not for this person (GitHub says
                // either, also with the scope).
                Got::Refused(Refusal::Forbidden(_) | Refusal::NotFound) => {
                    self.cache().refused.insert(key, read.now);
                    return unavailable();
                }
                Got::Refused(why) => {
                    return Some(org_entry(
                        org,
                        RunnerList::Failed,
                        Some(refusal_sentence(&why)),
                        Vec::new(),
                    ));
                }
                Got::NoAnswer(why) => {
                    return Some(org_entry(org, RunnerList::Failed, Some(why), Vec::new()));
                }
            };
            let parsed = match parse::parse_runners(&body) {
                Ok(parsed) => parsed,
                Err(e) => {
                    log::debug!("runners of {org}: {e}");
                    return Some(org_entry(
                        org,
                        RunnerList::Failed,
                        Some("GitHub's list of runners could not be read.".to_owned()),
                        Vec::new(),
                    ));
                }
            };
            for runner in parsed.runners {
                if !runners.iter().any(|r| r.id == runner.id) {
                    runners.push(runner);
                }
            }
            let more = parsed.on_page >= PER_PAGE
                && parsed
                    .total
                    .is_some_and(|t| t > u64::from(page) * PER_PAGE as u64);
            if !more {
                break;
            }
        }
        runners.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        {
            let mut labels: Vec<String> = Vec::new();
            for label in runners.iter().flat_map(|r| &r.labels) {
                if !labels.iter().any(|l| l.eq_ignore_ascii_case(label)) {
                    labels.push(label.clone());
                }
            }
            let mut cache = self.cache();
            cache.labels.insert(key.clone(), labels);
            cache.refused.remove(&key);
        }
        Some(org_entry(org, RunnerList::Listed, None, runners))
    }

    /// GETs `path` within the read's budget, with the cached ETag, and
    /// keeps what the answer says about the token's scopes and the limit.
    async fn get(&self, read: &mut Read, path: &RestPath) -> Got {
        if let Some(until) = read.limited_until {
            return Got::Refused(Refusal::RateLimited { until });
        }
        if read.unreachable {
            return Got::NoAnswer(UNREACHABLE.to_owned());
        }
        if read.calls >= MAX_CALLS {
            return Got::OutOfCalls;
        }
        let key = match path.path() {
            Ok(key) => key,
            Err(e) => return Got::NoAnswer(e.to_string()),
        };
        let etag = self.cache().answers.get(&key).map(|c| c.etag.clone());
        read.calls += 1;
        let answer: RestAnswer = match self.rest.get(path, etag.as_deref()).await {
            Ok(answer) => answer,
            Err(e) => {
                log::debug!("runner read failed: {e}");
                read.unreachable = true;
                return Got::NoAnswer(UNREACHABLE.to_owned());
            }
        };
        if let Some(header) = &answer.scopes {
            self.cache().scopes = Some(parse::parse_scopes(header));
        }
        if let Err(why) = parse::classify(answer.status, &answer.rate, &answer.body, read.now) {
            if let Refusal::RateLimited { until } = why {
                read.limited_until = Some(until);
            }
            return Got::Refused(why);
        }
        // This answer still counts; the next request waits.
        if let (Some(remaining), Some(limit)) = (answer.rate.remaining, answer.limit)
            && remaining < limit / 5
        {
            read.limited_until = Some(parse::reset_time(&answer.rate, read.now));
        }
        let mut cache = self.cache();
        if answer.status == 304 {
            read.not_modified += 1;
            return match cache.answers.get_mut(&key) {
                Some(cached) => {
                    cached.read = read.now;
                    cached.used = read.now;
                    Got::Body(cached.body.clone())
                }
                None => Got::Refused(Refusal::Other(
                    "GitHub gave an unexpected answer (HTTP 304).".to_owned(),
                )),
            };
        }
        match answer.etag {
            Some(etag) => {
                cache.answers.insert(
                    key,
                    CachedAnswer {
                        etag,
                        body: answer.body.clone(),
                        read: read.now,
                        used: read.now,
                    },
                );
            }
            None => {
                cache.answers.remove(&key);
            }
        }
        Got::Body(answer.body)
    }

    fn cached_body(&self, path: &RestPath, now: DateTime<Utc>) -> Option<Vec<u8>> {
        let key = path.path().ok()?;
        let mut cache = self.cache();
        let cached = cache.answers.get_mut(&key)?;
        cached.used = now;
        Some(cached.body.clone())
    }

    /// When the first page of a run's jobs was last read.
    fn last_read(&self, owner: &str, name: &str, run_id: u64) -> Option<DateTime<Utc>> {
        let path = RestPath::Jobs {
            owner: owner.to_owned(),
            name: name.to_owned(),
            run_id,
            page: 1,
        };
        let key = path.path().ok()?;
        self.cache().answers.get(&key).map(|c| c.read)
    }

    fn forget_unused(&self, now: DateTime<Utc>) {
        self.cache()
            .answers
            .retain(|_, cached| now - cached.used < CACHE_KEEP);
    }
}

/// Whether scopes from `X-OAuth-Scopes` let the token list an
/// organization's runners. The app never asks for this one.
fn can_list_runners(scopes: &[String]) -> bool {
    scopes.iter().any(|s| s == "admin:org")
}

fn org_entry(
    login: &str,
    list: RunnerList,
    message: Option<String>,
    runners: Vec<Runner>,
) -> RunnerOrg {
    RunnerOrg {
        login: login.to_owned(),
        list,
        message,
        runners,
    }
}

fn out_of_calls() -> String {
    "There were too many workflow runs to read at once.".to_owned()
}

fn refusal_sentence(why: &Refusal) -> String {
    match why {
        Refusal::RateLimited { .. } => MSG_RATE_LIMITED.to_owned(),
        Refusal::Unauthorized => "GitHub refused the token.".to_owned(),
        Refusal::Forbidden(_) => "GitHub did not allow reading the workflow runs.".to_owned(),
        Refusal::NotFound => "GitHub did not find it.".to_owned(),
        Refusal::Other(sentence) => sentence.clone(),
    }
}

/// Unique ignoring case, in order.
fn unique(repos: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for repo in repos {
        if !out.iter().any(|r| r.eq_ignore_ascii_case(repo)) {
            out.push(repo.clone());
        }
    }
    out
}

/// Whether a label names one of GitHub's hosted runner images.
fn is_github_hosted_label(label: &str) -> bool {
    let l = label.trim().to_ascii_lowercase();
    l.starts_with("ubuntu-")
        || l.starts_with("windows-")
        || l.starts_with("macos-")
        || l.ends_with("-latest")
}

/// Whether the runner that took `job` is self-hosted: its group is not
/// GitHub's own. `None` while no runner took it.
fn ran_on_self_hosted(job: &JobInfo) -> Option<bool> {
    let group = job.runner_group_name.as_deref()?;
    Some(!group.trim().eq_ignore_ascii_case(GITHUB_HOSTED_GROUP))
}

/// Whether `job` runs, ran, or waits to run on a self-hosted runner.
///
/// The runner that took it says so. While it waits: it asks for
/// `self-hosted`; or what jobs with the same labels ran on (`ran`); or one
/// of its labels is a listed runner's (`listed`); or, with nothing else to
/// go by, none of its labels is a GitHub image (`ubuntu-*`, `windows-*`,
/// `macos-*`, `*-latest`).
fn is_self_hosted(job: &JobInfo, ran: Option<bool>, listed: &[String]) -> bool {
    if let Some(self_hosted) = ran_on_self_hosted(job) {
        return self_hosted;
    }
    let asks = |wanted: &str| job.labels.iter().any(|l| l.eq_ignore_ascii_case(wanted));
    if asks("self-hosted") {
        return true;
    }
    if let Some(self_hosted) = ran {
        return self_hosted;
    }
    listed.iter().any(|l| asks(l))
        || (!job.labels.is_empty() && !job.labels.iter().any(|l| is_github_hosted_label(l)))
}

/// What a job that a runner took says about waits and machines.
fn taken_job(job: &JobInfo) -> Option<TakenJob> {
    job.runner_group_name.as_ref()?;
    let finished = match job.status.as_str() {
        "in_progress" => false,
        "completed" => true,
        _ => return None,
    };
    Some(TakenJob {
        job_id: job.id,
        labels: job.labels.clone(),
        machine: job.runner_name.as_deref().map(|n| machine_of(n).to_owned()),
        queued_at: job.created_at,
        started_at: job.started_at,
        finished_at: if finished {
            Some(job.completed_at.or(job.started_at)?)
        } else {
            None
        },
    })
}

/// The job as the snapshot shows it, when it is queued or running.
fn runner_job(repo: &str, run: &RunInfo, job: &JobInfo) -> Option<RunnerJob> {
    let state = match job.status.as_str() {
        "queued" => RunnerJobState::Queued,
        "in_progress" => RunnerJobState::Running,
        _ => return None,
    };
    let running = state == RunnerJobState::Running;
    Some(RunnerJob {
        repo: repo.to_owned(),
        job_id: job.id,
        name: job.name.clone(),
        workflow: job
            .workflow_name
            .clone()
            .or_else(|| run.name.clone())
            .unwrap_or_default(),
        state,
        labels: job.labels.clone(),
        runner_name: job.runner_name.clone().filter(|_| running),
        queued_at: job.created_at,
        started_at: job.started_at.filter(|_| running),
        url: format!(
            "https://github.com/{repo}/actions/runs/{}/job/{}",
            job.run_id, job.id
        ),
        head_branch: job.head_branch.clone().or_else(|| run.head_branch.clone()),
        pr_number: run.pr_number,
    })
}

/// Running jobs first, longest running first; then queued ones, longest
/// waiting first. Unknown times go last; ties by repo and job id.
fn sort_jobs(jobs: &mut [RunnerJob]) {
    jobs.sort_by(|a, b| {
        let rank = |j: &RunnerJob| u8::from(j.state != RunnerJobState::Running);
        let since = |j: &RunnerJob| match j.state {
            RunnerJobState::Running => j.started_at.or(j.queued_at),
            RunnerJobState::Queued => j.queued_at,
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| match (since(a), since(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| {
                a.repo
                    .to_ascii_lowercase()
                    .cmp(&b.repo.to_ascii_lowercase())
            })
            .then_with(|| a.job_id.cmp(&b.job_id))
    });
}

#[cfg(test)]
mod tests;
