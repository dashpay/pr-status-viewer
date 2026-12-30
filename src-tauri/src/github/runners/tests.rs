//! The runner reader on a fake REST server: no network.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{TimeZone, Utc};
use pretty_assertions::assert_eq;

use super::parse::{JobInfo, OwnerKind};
use super::rest::{RestAnswer, RestGet, RestPath};
use super::*;
use crate::error::{AppError, AppResult};
use crate::github::parse::RateHeaders;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/github/runners/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 10, 10, 0).unwrap()
}

/// A canned answer.
#[derive(Clone)]
struct Canned {
    status: u16,
    body: Vec<u8>,
    etag: Option<String>,
    rate: RateHeaders,
}

fn ok(body: Vec<u8>) -> Canned {
    Canned {
        status: 200,
        body,
        etag: None,
        rate: RateHeaders::default(),
    }
}

fn ok_tagged(body: Vec<u8>, etag: &str) -> Canned {
    Canned {
        etag: Some(etag.to_owned()),
        ..ok(body)
    }
}

fn status(code: u16, body: &str) -> Canned {
    Canned {
        status: code,
        body: body.as_bytes().to_vec(),
        etag: None,
        rate: RateHeaders::default(),
    }
}

const NO_RUNS: &str = r#"{"total_count":0,"workflow_runs":[]}"#;

#[derive(Default)]
struct FakeRest {
    /// Answers by path; an address with none answers 404.
    answers: Mutex<HashMap<String, Canned>>,
    /// The `X-OAuth-Scopes` header every answer carries; `None`: absent.
    scopes: Mutex<Option<String>>,
    /// Every request: (path, If-None-Match).
    asked: Mutex<Vec<(String, Option<String>)>>,
    /// No answer at all.
    offline: Mutex<bool>,
}

impl FakeRest {
    fn with_scopes(scopes: Option<&str>) -> Self {
        let fake = Self::default();
        *fake.scopes.lock().unwrap() = scopes.map(str::to_owned);
        fake
    }

    fn set(&self, path: &str, canned: Canned) {
        self.answers.lock().unwrap().insert(path.to_owned(), canned);
    }

    fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(p, _)| p.clone())
            .collect()
    }

    fn etags_sent(&self) -> Vec<Option<String>> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// A project with the fixture runs (queued) and jobs, and no running runs.
    fn rocket(&self) {
        self.set(
            "/repos/acme/rocket/actions/runs?status=queued&per_page=100&page=1",
            ok_tagged(fixture("runs_queued.json"), "\"q1\""),
        );
        self.set(
            "/repos/acme/rocket/actions/runs?status=in_progress&per_page=100&page=1",
            ok_tagged(NO_RUNS.as_bytes().to_vec(), "\"p1\""),
        );
        self.set(
            "/repos/acme/rocket/actions/runs/9001/jobs?filter=latest&per_page=100&page=1",
            ok_tagged(fixture("jobs_9001.json"), "\"j1\""),
        );
        self.set(
            "/repos/acme/rocket/actions/runs/9002/jobs?filter=latest&per_page=100&page=1",
            ok(br#"{"total_count":0,"jobs":[]}"#.to_vec()),
        );
    }
}

impl RestGet for FakeRest {
    async fn get(&self, path: &RestPath, etag: Option<&str>) -> AppResult<RestAnswer> {
        let key = path.path()?;
        self.asked
            .lock()
            .unwrap()
            .push((key.clone(), etag.map(str::to_owned)));
        if *self.offline.lock().unwrap() {
            return Err(AppError::Network("connection reset".into()));
        }
        let scopes = self.scopes.lock().unwrap().clone();
        let canned = self.answers.lock().unwrap().get(&key).cloned();
        let Some(canned) = canned else {
            return Ok(RestAnswer {
                status: 404,
                scopes,
                body: br#"{"message":"Not Found"}"#.to_vec(),
                ..RestAnswer::default()
            });
        };
        if canned.status == 200 && canned.etag.is_some() && canned.etag.as_deref() == etag {
            return Ok(RestAnswer {
                status: 304,
                etag: canned.etag,
                scopes,
                ..RestAnswer::default()
            });
        }
        Ok(RestAnswer {
            status: canned.status,
            etag: canned.etag,
            scopes,
            rate: canned.rate,
            limit: Some(5000),
            body: canned.body,
        })
    }
}

fn job(status: &str, labels: &[&str], group: Option<&str>) -> JobInfo {
    JobInfo {
        id: 1,
        run_id: 2,
        name: "Job".into(),
        workflow_name: None,
        status: status.into(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        runner_name: group.map(|_| "runner".to_owned()),
        runner_group_name: group.map(str::to_owned),
        created_at: None,
        started_at: None,
        completed_at: None,
        head_branch: None,
    }
}

fn projects(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn jobs_of(read: &RunnersRead, repo: &str) -> Vec<u64> {
    read.projects
        .iter()
        .find(|(r, _)| r == repo)
        .map(|(_, outcome)| match outcome {
            ProjectJobs::Read(found) => found.jobs.iter().map(|j| j.job_id).collect(),
            ProjectJobs::Failed(why) => panic!("{repo} failed: {why}"),
        })
        .unwrap_or_default()
}

// ---- Which jobs are self-hosted ----

#[test]
fn the_runner_that_took_a_job_says_whether_it_is_self_hosted() {
    for status in ["in_progress", "completed"] {
        let own = job(status, &["ubuntu-latest"], Some("rocket-small"));
        assert!(is_self_hosted(&own, Some(false), &[]));
        let github = job(status, &["self-hosted"], Some("GitHub Actions"));
        assert!(!is_self_hosted(&github, Some(true), &[]));
    }
}

#[test]
fn a_waiting_job_is_judged_by_its_labels() {
    let waits = |labels: &[&str], ran, listed: &[&str]| {
        let listed: Vec<String> = listed.iter().map(|l| (*l).to_owned()).collect();
        is_self_hosted(&job("queued", labels, None), ran, &listed)
    };
    // It says so.
    assert!(waits(&["self-hosted", "linux"], None, &[]));
    assert!(waits(&["Self-Hosted"], Some(false), &[]));
    // Jobs with these labels ran before: a name alone does not say, GitHub's
    // own runners can have any.
    assert!(!waits(&["xcode-27"], Some(false), &[]));
    assert!(waits(&["ubuntu-22.04-gpu"], Some(true), &[]));
    // A listed runner's label, even one that looks like a GitHub image.
    assert!(waits(&["ubuntu-22.04-gpu"], None, &["ubuntu-22.04-gpu"]));
    // Nothing else to go by: not a GitHub image.
    assert!(waits(&["rocket-x64-small"], None, &[]));
    for image in [
        "ubuntu-latest",
        "ubuntu-24.04-arm",
        "windows-2022",
        "macos-latest-xlarge",
        "custom-latest",
    ] {
        assert!(!waits(&[image], None, &[]), "{image}");
    }
    // Asking for nothing at all: not known to be self-hosted.
    assert!(!waits(&[], None, &[]));
}

#[test]
fn jobs_sort_running_then_queued_longest_first() {
    let t = |m| Utc.with_ymd_and_hms(2026, 12, 1, 10, m, 0).unwrap();
    let mk = |id, state, queued: Option<u32>, started: Option<u32>| RunnerJob {
        repo: "acme/rocket".into(),
        job_id: id,
        name: String::new(),
        workflow: String::new(),
        state,
        labels: vec![],
        runner_name: None,
        queued_at: queued.map(t),
        started_at: started.map(t),
        url: String::new(),
        head_branch: None,
        pr_number: None,
    };
    let mut jobs = vec![
        mk(1, RunnerJobState::Queued, Some(5), None),
        mk(2, RunnerJobState::Running, Some(0), Some(8)),
        mk(3, RunnerJobState::Queued, Some(1), None),
        mk(4, RunnerJobState::Running, Some(0), Some(2)),
        mk(5, RunnerJobState::Queued, None, None),
    ];
    sort_jobs(&mut jobs);
    let ids: Vec<u64> = jobs.iter().map(|j| j.job_id).collect();
    assert_eq!(ids, vec![4, 2, 3, 1, 5]);
}

// ---- Reading ----

#[tokio::test]
async fn reads_the_self_hosted_jobs_of_a_project() {
    let rest = FakeRest::with_scopes(Some("repo, read:org"));
    rest.rocket();
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;

    // The running self-hosted job, then the queued one; the GitHub-hosted
    // and the finished job are left out.
    assert_eq!(jobs_of(&read, "acme/rocket"), vec![50001, 50002]);
    let ProjectJobs::Read(FoundJobs { jobs, taken, .. }) = &read.projects[0].1 else {
        panic!("read");
    };
    // The running and the finished one say which machines there are.
    let machines: Vec<_> = taken.iter().map(|t| t.machine.as_deref()).collect();
    assert_eq!(machines, [Some("hostalpha-small"), Some("hostbeta-small")]);
    let running = &jobs[0];
    assert_eq!(running.state, RunnerJobState::Running);
    assert_eq!(running.workflow, "Tests");
    assert_eq!(running.pr_number, Some(77));
    assert_eq!(running.head_branch.as_deref(), Some("feat/faster"));
    assert_eq!(
        running.url,
        "https://github.com/acme/rocket/actions/runs/9001/job/50001"
    );
    let queued = &jobs[1];
    assert_eq!(queued.state, RunnerJobState::Queued);
    assert_eq!(queued.runner_name, None);
    assert_eq!(queued.started_at, None);

    // The owner is an organization (from the runs), and the token lacks the
    // scope: no call to the runner list.
    assert_eq!(
        read.orgs,
        vec![(
            "acme".to_owned(),
            Some(RunnerOrg {
                login: "acme".into(),
                list: RunnerList::Unavailable,
                message: None,
                runners: vec![],
            })
        )]
    );
    let asked = reader.rest.asked();
    assert!(!asked.iter().any(|p| p.starts_with("/orgs/")), "{asked:?}");
    assert!(!asked.iter().any(|p| p.starts_with("/users/")), "{asked:?}");
    // Queued runs, running runs, then each queued run's jobs.
    assert_eq!(read.calls, 4);
    assert_eq!(read.rate_limited_until, None);
}

#[tokio::test]
async fn unchanged_lists_are_asked_with_their_etags() {
    let rest = FakeRest::with_scopes(Some("repo"));
    rest.rocket();
    let reader = RunnerReader::new(rest);
    let first = reader.read(&projects(&["acme/rocket"]), now()).await;
    let second = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(first.projects, second.projects);
    assert_eq!(first.not_modified, 0);
    // The three tagged lists come back "not modified".
    assert_eq!(second.not_modified, 3);
    let sent = reader.rest.etags_sent();
    // The run whose jobs came untagged is read first: it has no cached copy.
    assert_eq!(
        &sent[4..],
        &[
            Some("\"q1\"".to_owned()),
            Some("\"p1\"".to_owned()),
            None,
            Some("\"j1\"".to_owned()),
        ]
    );
}

#[tokio::test]
async fn lists_an_organizations_runners_when_the_token_has_the_scope() {
    let rest = FakeRest::with_scopes(Some("repo, read:org, admin:org"));
    rest.rocket();
    rest.set(
        "/orgs/acme/actions/runners?per_page=100&page=1",
        ok(fixture("org_runners.json")),
    );
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    let (_, org) = &read.orgs[0];
    let org = org.as_ref().unwrap();
    assert_eq!(org.list, RunnerList::Listed);
    let names: Vec<&str> = org.runners.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "hostalpha-small-a1b2c3",
            "hostbeta-small-d4e5f6",
            "hostgamma-big-778899"
        ]
    );
}

#[tokio::test]
async fn a_queued_job_matching_a_listed_runner_label_counts() {
    let rest = FakeRest::with_scopes(Some("admin:org"));
    rest.rocket();
    // The runner list has a runner labelled like a GitHub image.
    rest.set(
        "/orgs/acme/actions/runners?per_page=100&page=1",
        ok(br#"{"total_count":1,"runners":[{"id":1,"name":"gpu-box","os":"Linux","status":"online","busy":false,"labels":[{"name":"ubuntu-22.04-gpu"}]}]}"#.to_vec()),
    );
    rest.set(
        "/repos/acme/rocket/actions/runs/9002/jobs?filter=latest&per_page=100&page=1",
        ok(br#"{"total_count":1,"jobs":[{"id":60001,"run_id":9002,"name":"GPU","status":"queued","labels":["ubuntu-22.04-gpu"]}]}"#.to_vec()),
    );
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(jobs_of(&read, "acme/rocket"), vec![50001, 50002, 60001]);
}

#[tokio::test]
async fn a_refused_runner_list_is_normal_and_asked_for_hourly() {
    // A token with the scope whose person is no admin, and a fine-grained
    // one, which does not say its scopes.
    for scopes in [Some("repo, admin:org"), None] {
        let rest = FakeRest::with_scopes(scopes);
        rest.rocket();
        rest.set(
            "/orgs/acme/actions/runners?per_page=100&page=1",
            status(403, r#"{"message":"You must be an org admin."}"#),
        );
        let reader = RunnerReader::new(rest);
        let asked = |reader: &RunnerReader<FakeRest>| {
            let asked = reader.rest.asked();
            asked.iter().filter(|p| p.starts_with("/orgs/")).count()
        };
        for (minutes, times) in [(0, 1), (59, 1), (60, 2)] {
            let at = now() + chrono::Duration::minutes(minutes);
            let read = reader.read(&projects(&["acme/rocket"]), at).await;
            let org = read.orgs[0].1.as_ref().unwrap();
            assert_eq!(org.list, RunnerList::Unavailable);
            assert_eq!(org.message, None);
            assert_eq!(read.rate_limited_until, None);
            assert_eq!(asked(&reader), times, "{scopes:?} after {minutes} min");
        }
    }
}

#[tokio::test]
async fn a_waiting_job_goes_by_what_ran_with_its_labels() {
    let rest = FakeRest::with_scopes(Some("repo"));
    rest.rocket();
    // GitHub's own runners with a name of their own, and jobs waiting for
    // them and for the project's.
    rest.set(
        "/repos/acme/rocket/actions/runs/9002/jobs?filter=latest&per_page=100&page=1",
        ok(br#"{"total_count":3,"jobs":[
            {"id":60001,"run_id":9002,"name":"App","status":"queued","labels":["xcode-27"]},
            {"id":60002,"run_id":9002,"name":"App","status":"completed","labels":["xcode-27"],
             "runner_name":"GitHub Actions 7","runner_group_name":"GitHub Actions"},
            {"id":60003,"run_id":9002,"name":"Small","status":"queued","labels":["rocket-x64-small"]}
        ]}"#
        .to_vec()),
    );
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(jobs_of(&read, "acme/rocket"), vec![50001, 50002, 60003]);
}

#[tokio::test]
async fn a_read_leaves_a_fifth_of_the_hours_requests_alone() {
    let rest = FakeRest::with_scopes(Some("repo"));
    rest.rocket();
    let reset = Utc.with_ymd_and_hms(2026, 12, 1, 10, 40, 0).unwrap();
    let low = |remaining| Canned {
        rate: RateHeaders {
            remaining: Some(remaining),
            reset: Some(reset.timestamp()),
            retry_after: None,
        },
        ..ok(NO_RUNS.as_bytes().to_vec())
    };
    let queued = "/repos/acme/rocket/actions/runs?status=queued&per_page=100&page=1";
    rest.set(queued, low(1000));
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    // Both run lists, and what kind of account the owner is.
    assert_eq!((read.calls, read.rate_limited_until), (3, None));
    reader.rest.set(queued, low(999));
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!((read.calls, read.rate_limited_until), (1, Some(reset)));
}

#[tokio::test]
async fn a_user_account_has_no_runner_list() {
    let rest = FakeRest::with_scopes(Some("repo, admin:org"));
    // No runs, so the owner's kind is asked once.
    rest.set(
        "/repos/someone/tool/actions/runs?status=queued&per_page=100&page=1",
        ok(NO_RUNS.as_bytes().to_vec()),
    );
    rest.set(
        "/repos/someone/tool/actions/runs?status=in_progress&per_page=100&page=1",
        ok(NO_RUNS.as_bytes().to_vec()),
    );
    rest.set(
        "/users/someone",
        ok(br#"{"login":"someone","type":"User"}"#.to_vec()),
    );
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["someone/tool"]), now()).await;
    assert!(read.orgs.is_empty());
    assert_eq!(jobs_of(&read, "someone/tool"), Vec::<u64>::new());
    reader.read(&projects(&["someone/tool"]), now()).await;
    let user_calls = reader
        .rest
        .asked()
        .iter()
        .filter(|p| p.starts_with("/users/"))
        .count();
    assert_eq!(user_calls, 1, "the kind is cached");
    assert_eq!(reader.cache().owners.get("someone"), Some(&OwnerKind::User));
}

#[tokio::test]
async fn a_rate_limit_stops_the_read() {
    let rest = FakeRest::with_scopes(Some("repo, admin:org"));
    rest.rocket();
    let reset = Utc.with_ymd_and_hms(2026, 12, 1, 10, 40, 0).unwrap();
    rest.set(
        "/repos/acme/rocket/actions/runs?status=in_progress&per_page=100&page=1",
        Canned {
            rate: RateHeaders {
                remaining: Some(0),
                reset: Some(reset.timestamp()),
                retry_after: None,
            },
            ..status(403, r#"{"message":"API rate limit exceeded for user."}"#)
        },
    );
    rest.set(
        "/repos/acme/lander/actions/runs?status=queued&per_page=100&page=1",
        ok(NO_RUNS.as_bytes().to_vec()),
    );
    let reader = RunnerReader::new(rest);
    let read = reader
        .read(&projects(&["acme/rocket", "acme/lander"]), now())
        .await;
    assert_eq!(read.rate_limited_until, Some(reset));
    for (_, outcome) in &read.projects {
        assert_eq!(outcome, &ProjectJobs::Failed(MSG_RATE_LIMITED.to_owned()));
    }
    // The org was not read: its last listing stands.
    assert_eq!(read.orgs, vec![("acme".to_owned(), None)]);
    // Queued (rocket, lander), running (rocket, refused); nothing after.
    assert_eq!(read.calls, 3);
}

#[tokio::test]
async fn never_more_than_the_call_budget() {
    let rest = FakeRest::with_scopes(Some("repo"));
    // 60 queued runs, each with one queued self-hosted job.
    let runs: Vec<String> = (1..=60)
        .map(|i| {
            format!(
                r#"{{"id":{i},"name":"Tests","created_at":"2026-12-01T10:00:{:02}Z","repository":{{"owner":{{"login":"acme","type":"Organization"}}}}}}"#,
                i % 60
            )
        })
        .collect();
    rest.set(
        "/repos/acme/rocket/actions/runs?status=queued&per_page=100&page=1",
        ok(format!(
            r#"{{"total_count":60,"workflow_runs":[{}]}}"#,
            runs.join(",")
        )
        .into_bytes()),
    );
    rest.set(
        "/repos/acme/rocket/actions/runs?status=in_progress&per_page=100&page=1",
        ok(NO_RUNS.as_bytes().to_vec()),
    );
    for i in 1..=60 {
        rest.set(
            &format!("/repos/acme/rocket/actions/runs/{i}/jobs?filter=latest&per_page=100&page=1"),
            ok_tagged(
                format!(r#"{{"total_count":1,"jobs":[{{"id":{},"run_id":{i},"name":"Build","status":"queued","labels":["self-hosted"]}}]}}"#, 1000 + i).into_bytes(),
                &format!("\"{i}\""),
            ),
        );
    }
    let reader = RunnerReader::new(rest);
    let first = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(first.calls, MAX_CALLS);
    assert_eq!(jobs_of(&first, "acme/rocket").len(), 38);
    let not_read = |read: &RunnersRead| match &read.projects[0].1 {
        ProjectJobs::Read(found) => found.runs_not_read,
        ProjectJobs::Failed(why) => panic!("{why}"),
    };
    assert_eq!(not_read(&first), 22);
    // The next read takes the runs not read yet first, and keeps the jobs
    // read last time for the rest.
    let second = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(second.calls, MAX_CALLS);
    assert_eq!(jobs_of(&second, "acme/rocket").len(), 60);
    assert_eq!(not_read(&second), 0);
}

#[tokio::test]
async fn many_queued_runs_do_not_keep_a_running_one_from_being_read() {
    let rest = FakeRest::with_scopes(Some("repo"));
    let run = |id: u64| {
        format!(
            r#"{{"id":{id},"repository":{{"owner":{{"login":"acme","type":"Organization"}}}}}}"#
        )
    };
    let runs = |ids: std::ops::RangeInclusive<u64>| {
        let list: Vec<String> = ids.map(run).collect();
        let body = format!(
            r#"{{"total_count":{},"workflow_runs":[{}]}}"#,
            list.len(),
            list.join(",")
        );
        ok(body.into_bytes())
    };
    let list =
        |status| format!("/repos/acme/rocket/actions/runs?status={status}&per_page=100&page=1");
    rest.set(&list("queued"), runs(1..=50));
    rest.set(&list("in_progress"), runs(51..=51));
    for id in 1..=51 {
        let status = if id == 51 { "in_progress" } else { "queued" };
        rest.set(
            &format!("/repos/acme/rocket/actions/runs/{id}/jobs?filter=latest&per_page=100&page=1"),
            ok_tagged(
                format!(r#"{{"total_count":1,"jobs":[{{"id":{id},"run_id":{id},"name":"Build","status":"{status}","labels":["self-hosted"]}}]}}"#).into_bytes(),
                &format!("\"{id}\""),
            ),
        );
    }
    let reader = RunnerReader::new(rest);
    let first = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert!(!jobs_of(&first, "acme/rocket").contains(&51));
    let second = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert!(jobs_of(&second, "acme/rocket").contains(&51));
    assert_eq!(jobs_of(&second, "acme/rocket").len(), 51);
}

#[tokio::test]
async fn offline_fails_every_project_without_touching_the_orgs() {
    let rest = FakeRest::with_scopes(Some("repo"));
    *rest.offline.lock().unwrap() = true;
    let reader = RunnerReader::new(rest);
    let read = reader.read(&projects(&["acme/rocket"]), now()).await;
    assert_eq!(
        read.projects[0].1,
        ProjectJobs::Failed("GitHub could not be reached.".into())
    );
    // The owner's kind could not be told: no org entry.
    assert!(read.orgs.is_empty());
    // One request is enough to find out.
    assert_eq!((read.calls, read.unreachable), (1, true));
}

#[tokio::test]
async fn nothing_but_get_requests_to_read_endpoints() {
    let rest = FakeRest::with_scopes(Some("admin:org"));
    rest.rocket();
    let reader = RunnerReader::new(rest);
    reader.read(&projects(&["acme/rocket"]), now()).await;
    for path in reader.rest.asked() {
        assert!(
            path.starts_with("/repos/acme/rocket/actions/runs")
                || path.starts_with("/orgs/acme/actions/runners?")
                || path.starts_with("/users/"),
            "{path}"
        );
    }
}
