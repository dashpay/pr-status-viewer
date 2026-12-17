//! Tests of the runner, on fakes: a stand-in for T3 Code that starts
//! nothing and sends nothing, made-up T3 projects, a clock the test moves,
//! and the registers of `decisions::testing`. No test here starts a real
//! thread, sends a real message or posts a real comment.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use decisions_client::fixtures::{asking, report_for, restricted};
use decisions_core::action::{ActionKind, ActionResult, ActionState};
use decisions_core::api::{
    ApiError, ConfirmPlanRequest, DecisionView, ErrorCode, ListEventsQuery, LogEntry,
    RecordOutcomeRequest,
};
use decisions_core::decision::ReadAt;
use decisions_core::event::EventKind;
use decisions_core::filing::NewDecision;
use decisions_core::ids::{DecisionId, Repo, ThreadId};
use decisions_core::job::JobState;
use decisions_core::link::{Effect, LinkTarget, NewLink, OnChoice, ThreadEffort, WorkBrief};
use decisions_core::outcome::Answer;
use decisions_core::status::StatusKind;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::grading::NO_USABLE_REPORT;
use super::state::STATE_FILE;
use super::{
    ACTION_RETRY_AFTER, ActPermit, GRADING_GIVE_UP, GRADING_RETRY_AFTER, ProjectSource, Runner,
    RunnerClock, RunnerPaths, RunnerState, StateFile, brief, follow_up_message,
};
use crate::decisions::testing::{
    CommentFails, FakeApp, FakeHubs, Start, VIEWER, World, pr, snapshot, with_thread,
};
use crate::decisions::types::{EventsQuery, FollowUpRequest};
use crate::error::AppResult;
use crate::t3::T3Project;
use crate::t3::actions::{
    ActFailure, REQUEST_OUTPUT_TIMEOUT, StartRequest, T3Actions, ThreadState, parse_thread_show,
};

const PLATFORM: &str = "dashpay/platform";
const PROJECT_ROOT: &str = "/src/platform";
const DEFAULT_REF: &str = "origin/v5.1-dev";

// ----------------------------------------------------------------------
// The fakes.

/// T3 Code, as far as the runner can tell.
#[derive(Default)]
struct T3World {
    starts: Mutex<Vec<StartRequest>>,
    sends: Mutex<Vec<(String, String)>>,
    /// How each thread is doing. A thread not named here is running.
    states: Mutex<HashMap<String, Result<ThreadState, String>>>,
    start_fails: Mutex<Option<ActFailure>>,
    send_fails: Mutex<Option<ActFailure>>,
    /// Called while a message is being sent, to change the world under it.
    during_send: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// Called while a thread is being read, likewise.
    during_read: Mutex<Option<Box<dyn Fn() + Send>>>,
    reads: AtomicUsize,
    /// Every request to a thread to hand in data.
    requests: Mutex<Vec<OutputRequest>>,
    /// What each thread hands in when asked. A thread not named here gives
    /// no answer in time.
    outputs: Mutex<HashMap<String, Result<Value, ActFailure>>>,
    /// While this is set, a request for data waits for a permit of it
    /// before it answers: the thread is still at work on it.
    hold_outputs: Mutex<Option<Arc<Semaphore>>>,
}

/// One request to a thread to hand in data, as the runner made it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OutputRequest {
    thread: String,
    schema_file: PathBuf,
    text: String,
    timeout: Duration,
}

impl T3World {
    fn starts(&self) -> Vec<StartRequest> {
        self.starts.lock().unwrap().clone()
    }

    fn sends(&self) -> Vec<(String, String)> {
        self.sends.lock().unwrap().clone()
    }

    fn set(&self, thread: &str, state: ThreadState) {
        self.states
            .lock()
            .unwrap()
            .insert(thread.to_owned(), Ok(state));
    }

    fn requests(&self) -> Vec<OutputRequest> {
        self.requests.lock().unwrap().clone()
    }

    /// What `thread` hands in when asked for its data again.
    fn hands_in(&self, thread: &str, answer: Result<Value, ActFailure>) {
        self.outputs
            .lock()
            .unwrap()
            .insert(thread.to_owned(), answer);
    }

    /// From now on a request for data does not answer until the gate this
    /// returns is given a permit.
    fn hold_outputs(&self) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(0));
        *self.hold_outputs.lock().unwrap() = Some(Arc::clone(&gate));
        gate
    }
}

struct FakeT3(Arc<T3World>);

impl T3Actions for FakeT3 {
    async fn start_thread(
        &self,
        _permit: &ActPermit,
        request: StartRequest,
    ) -> Result<String, ActFailure> {
        let mut starts = self.0.starts.lock().unwrap();
        starts.push(request);
        match self.0.start_fails.lock().unwrap().clone() {
            Some(failure) => Err(failure),
            None => Ok(format!("thr_{}", starts.len())),
        }
    }

    async fn send_message(
        &self,
        _permit: &ActPermit,
        thread: &str,
        text: &str,
    ) -> Result<(), ActFailure> {
        self.0
            .sends
            .lock()
            .unwrap()
            .push((thread.to_owned(), text.to_owned()));
        if let Some(hook) = self.0.during_send.lock().unwrap().as_ref() {
            hook();
        }
        match self.0.send_fails.lock().unwrap().clone() {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    async fn request_output(
        &self,
        _permit: &ActPermit,
        thread: &str,
        schema_file: &Path,
        text: &str,
        timeout: Duration,
    ) -> Result<Value, ActFailure> {
        self.0.requests.lock().unwrap().push(OutputRequest {
            thread: thread.to_owned(),
            schema_file: schema_file.to_owned(),
            text: text.to_owned(),
            timeout,
        });
        let gate = self.0.hold_outputs.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.acquire().await.unwrap().forget();
        }
        self.0
            .outputs
            .lock()
            .unwrap()
            .get(thread)
            .cloned()
            .unwrap_or_else(|| {
                Err(ActFailure::unclear(
                    "T3 Code gave no answer within 900 seconds when asked to have the thread hand in its data.",
                ))
            })
    }

    async fn thread_state(&self, thread: &str) -> Result<ThreadState, String> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = self.0.during_read.lock().unwrap().as_ref() {
            hook();
        }
        self.0
            .states
            .lock()
            .unwrap()
            .get(thread)
            .cloned()
            .unwrap_or(Ok(ThreadState::Running))
    }
}

struct ProjectsWorld {
    /// `None`: T3 Code is not installed.
    projects: Mutex<Option<Vec<T3Project>>>,
    default_ref: Mutex<Option<String>>,
}

struct FakeProjects(Arc<ProjectsWorld>);

impl ProjectSource for FakeProjects {
    async fn projects(&self) -> AppResult<Option<Vec<T3Project>>> {
        Ok(self.0.projects.lock().unwrap().clone())
    }

    async fn default_ref(&self, _root: &std::path::Path) -> Option<String> {
        self.0.default_ref.lock().unwrap().clone()
    }
}

struct FakeClock(Arc<Mutex<DateTime<Utc>>>);

impl RunnerClock for FakeClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }

    fn today(&self) -> NaiveDate {
        self.now().date_naive()
    }
}

type TestRunner = Runner<FakeApp, FakeHubs, FakeT3, FakeProjects>;

/// The runner with everything around it faked.
struct Bench {
    world: World,
    t3: Arc<T3World>,
    projects: Arc<ProjectsWorld>,
    clock: Arc<Mutex<DateTime<Utc>>>,
    runner: Arc<TestRunner>,
    dir: tempfile::TempDir,
}

impl Bench {
    /// The viewer's desktop, signed in, with the switch on and one T3
    /// project that is a clone of dashpay/platform.
    fn new() -> Self {
        Self::with_switch(true)
    }

    fn with_switch(on: bool) -> Self {
        let world = World::start(Start::default());
        world.app.settings.lock().unwrap().runner.enabled = on;
        let t3 = Arc::new(T3World::default());
        let projects = Arc::new(ProjectsWorld {
            projects: Mutex::new(Some(vec![
                T3Project {
                    root: PathBuf::from("/src/scratch"),
                    repo: None,
                },
                T3Project {
                    root: PathBuf::from(PROJECT_ROOT),
                    repo: Some("Dashpay/Platform".to_owned()),
                },
            ])),
            default_ref: Mutex::new(Some(DEFAULT_REF.to_owned())),
        });
        // The registers read the real clock, so this one starts there.
        let clock = Arc::new(Mutex::new(Utc::now()));
        let dir = tempfile::tempdir().unwrap();
        let runner = Self::runner(&world, &t3, &projects, &clock, &dir);
        world.area.set_runner(runner.clone());
        Self {
            world,
            t3,
            projects,
            clock,
            runner,
            dir,
        }
    }

    fn runner(
        world: &World,
        t3: &Arc<T3World>,
        projects: &Arc<ProjectsWorld>,
        clock: &Arc<Mutex<DateTime<Utc>>>,
        dir: &tempfile::TempDir,
    ) -> Arc<TestRunner> {
        Runner::new(
            Arc::clone(&world.area),
            FakeT3(Arc::clone(t3)),
            FakeProjects(Arc::clone(projects)),
            Arc::new(FakeClock(Arc::clone(clock))),
            RunnerPaths {
                state_file: dir.path().join("data").join(STATE_FILE),
                cache_dir: dir.path().join("cache"),
            },
        )
    }

    /// The app was closed and opened again: a new runner over the same
    /// state file.
    fn restart(&mut self) {
        self.runner = Self::runner(
            &self.world,
            &self.t3,
            &self.projects,
            &self.clock,
            &self.dir,
        );
    }

    fn pass_time(&self, by: TimeDelta) {
        *self.clock.lock().unwrap() += by;
    }

    /// Lets every request for a report that is out come back, as time
    /// would. The next pass picks the answers up.
    async fn settle(&self) {
        self.runner.resubmissions_settled().await;
    }

    /// The requests for a report made so far, once `expected` of them have
    /// reached T3 Code: a request is made by a task of its own, which runs
    /// when the test lets it.
    async fn requests(&self, expected: usize) -> Vec<OutputRequest> {
        for _ in 0..1000 {
            if self.t3.requests().len() >= expected {
                break;
            }
            tokio::task::yield_now().await;
        }
        self.t3.requests()
    }

    /// One pass, then the answers of the requests it made, then the pass
    /// that picks them up.
    async fn pass_until_answered(&self) {
        self.runner.pass().await;
        self.settle().await;
        self.runner.pass().await;
    }

    fn state_file(&self) -> RunnerState {
        StateFile::new(self.dir.path().join("data").join(STATE_FILE)).load()
    }

    fn set_runner(&self, change: impl FnOnce(&mut crate::model::RunnerConfig)) {
        change(&mut self.world.app.settings.lock().unwrap().runner);
    }

    async fn read(&self, id: &DecisionId) -> DecisionView {
        self.world.area.read(id.clone()).await.unwrap().decision
    }

    /// The history of `id`, oldest first.
    async fn history(&self, id: &DecisionId) -> Vec<LogEntry> {
        let query = EventsQuery {
            query: ListEventsQuery {
                decision: Some(id.clone()),
                ..ListEventsQuery::default()
            },
            area: None,
        };
        let mut items = self.world.area.events(query).await.unwrap().items;
        items.reverse();
        items
    }

    async fn status(&self, id: &DecisionId) -> StatusKind {
        self.read(id).await.decision.status.kind()
    }

    /// The state of the grading job of `id`, as the register holds it.
    async fn job(&self, id: &DecisionId) -> JobState {
        let hub = self.world.area.hub().await.unwrap();
        hub.list_jobs(false)
            .await
            .unwrap()
            .value
            .jobs
            .into_iter()
            .rfind(|job| &job.decision == id)
            .unwrap_or_else(|| panic!("{id} has no grading job"))
            .state
    }

    fn job_error(state: &JobState) -> &str {
        match state {
            JobState::Failed { error, .. } => error,
            other => panic!("the job did not fail: {other:?}"),
        }
    }

    /// Answers a graded decision with option A and confirms the plan.
    async fn decide(&self, view: &DecisionView) {
        let id = view.decision.id.clone();
        let answered = self
            .world
            .area
            .record_outcome(
                id.clone(),
                RecordOutcomeRequest {
                    expected_version: view.decision.version,
                    answer: Answer::option("A".parse().unwrap()),
                    note: None,
                },
            )
            .await
            .unwrap();
        self.world
            .area
            .confirm_plan(
                id,
                ConfirmPlanRequest {
                    expected_version: answered.decision.decision.version,
                },
            )
            .await
            .unwrap();
    }

    /// The actions of `id` as the UI is shown them: kind, state and why
    /// each waits.
    async fn actions(&self, id: &DecisionId) -> Vec<(String, String, Option<String>)> {
        self.world
            .area
            .actions(id.clone())
            .await
            .unwrap()
            .actions
            .into_iter()
            .map(|view| {
                let written = serde_json::to_value(&view.action).unwrap();
                (
                    written["kind"]["kind"].as_str().unwrap().to_owned(),
                    written["state"]["state"].as_str().unwrap().to_owned(),
                    view.queued_reason,
                )
            })
            .collect()
    }

    /// Asks again for the failed actions of `id` to run, as Retry does.
    async fn retry(&self, id: &DecisionId) {
        let version = self.read(id).await.decision.version;
        self.world
            .area
            .confirm_plan(
                id.clone(),
                ConfirmPlanRequest {
                    expected_version: version,
                },
            )
            .await
            .unwrap();
    }
}

fn repo() -> Repo {
    Repo::parse(PLATFORM).unwrap()
}

fn thread(id: &str) -> ThreadId {
    ThreadId::parse(id).unwrap()
}

fn brief_for(project: &str) -> WorkBrief {
    WorkBrief {
        title: "Rename the fetch call".to_owned(),
        t3_project: project.to_owned(),
        base_branch: "v5.1-dev".to_owned(),
        provider: "claudeAgent".to_owned(),
        model: "claude-fable-5-2".to_owned(),
        effort: ThreadEffort::High,
        prompt: "Rename fetch_one to fetch in the SDK and open a pull request.".to_owned(),
    }
}

/// Work that is started when option A is chosen.
fn work(project: &str) -> NewLink {
    NewLink {
        on_choice: vec![OnChoice {
            option: "A".parse().unwrap(),
            effect: Effect::Run { text: None },
        }],
        ..NewLink::blocks(LinkTarget::Work {
            brief: brief_for(project),
            started: None,
        })
    }
}

fn with_links(filing: NewDecision, links: Vec<NewLink>) -> NewDecision {
    NewDecision { links, ..filing }
}

fn waits(thread_id: &str) -> NewLink {
    NewLink::blocks(LinkTarget::Thread {
        thread: thread(thread_id),
    })
}

fn code<T: std::fmt::Debug>(result: Result<T, ApiError>) -> ErrorCode {
    result
        .expect_err("the call was expected to be refused")
        .code
}

// ----------------------------------------------------------------------
// The switch.

#[tokio::test]
async fn should_do_nothing_at_all_while_the_switch_is_off() {
    let bench = Bench::with_switch(false);
    let to_grade = bench.world.file("grade", World::filing()).await;
    let decided = bench
        .world
        .waiting(
            "act",
            with_links(
                asking(World::filing(), "Which fetch call should the SDK keep?"),
                vec![waits("thr_waits"), work(PROJECT_ROOT)],
            ),
        )
        .await;
    bench.decide(&decided).await;
    bench.world.service.forget_seen();

    for _ in 0..3 {
        bench.runner.pass().await;
    }
    assert!(bench.t3.starts().is_empty());
    assert!(bench.t3.sends().is_empty());
    assert!(bench.t3.requests().is_empty());
    assert_eq!(bench.t3.reads.load(Ordering::SeqCst), 0);
    // Nothing was taken: not a job, not an action, and the registers were
    // not even asked.
    assert!(
        bench.world.service.calls().is_empty(),
        "{:?}",
        bench.world.service.calls()
    );
    assert_eq!(bench.job(&to_grade.decision.id).await, JobState::Queued);
    assert_eq!(
        bench
            .actions(&decided.decision.id)
            .await
            .iter()
            .map(|(_, state, _)| state.as_str())
            .collect::<Vec<_>>(),
        vec!["planned", "planned"]
    );
    assert!(!bench.dir.path().join("data").exists());

    // A follow-up is refused too, and says how to turn it on.
    let graded = bench.world.grade(&to_grade.decision.id);
    let refused = bench
        .world
        .area
        .ask_follow_up(
            graded.decision.id.clone(),
            FollowUpRequest {
                text: "Why B?".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert!(
        refused
            .message
            .contains("This computer carries out decisions")
    );
    assert!(bench.t3.sends().is_empty());

    // Turned on, the same runner gets to work.
    bench.set_runner(|runner| runner.enabled = true);
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);
    assert_eq!(bench.t3.starts().len(), 1);
}

// ----------------------------------------------------------------------
// Grading.

#[tokio::test]
async fn should_grade_a_decision_from_the_claim_to_the_report_handed_in() {
    let bench = Bench::new();
    bench.set_runner(|runner| {
        runner.grader_provider = "claudeAgent_cliproxy".into();
        runner.grader_model = "claude-fable-5-2".into();
    });
    let commit = "c".repeat(40);
    let filing = NewDecision {
        read_at: vec![
            ReadAt::Commit {
                repo: Repo::parse("dashpay/grovedb").unwrap(),
                commit: "1".repeat(40).parse().unwrap(),
            },
            ReadAt::Commit {
                repo: repo(),
                commit: commit.parse().unwrap(),
            },
        ],
        ..World::filing()
    };
    let filed = bench.world.file("grade", filing).await;
    let id = filed.decision.id.clone();
    assert_eq!(filed.decision.status.kind(), StatusKind::Grading);
    assert_eq!(
        filed
            .decision
            .author_pick
            .as_ref()
            .map(|p| p.option.as_str()),
        Some("A")
    );

    bench.runner.pass().await;
    let starts = bench.t3.starts();
    assert_eq!(starts.len(), 1);
    let start = &starts[0];
    assert_eq!(start.project, PROJECT_ROOT);
    assert_eq!(
        start.title,
        "Grade D-1: Which host should the service run on?"
    );
    assert_eq!(start.provider, "claudeAgent_cliproxy");
    assert_eq!(start.model, "claude-fable-5-2");
    assert_eq!(start.effort, "high");
    // The first commit read in the decision's own repository.
    assert_eq!(start.worktree, commit);
    let schema = start.output_schema.as_ref().expect("a schema file");
    assert_eq!(
        std::fs::read_to_string(schema).unwrap(),
        brief::GRADING_SCHEMA
    );
    assert!(schema.starts_with(bench.dir.path().join("cache")));
    assert!(
        start
            .message
            .contains("Which host should the service run on?")
    );
    assert!(start.message.contains("Your work is read-only"));
    // The grader is never told what the author would pick.
    assert!(!start.message.contains("authorPick"));
    assert!(!start.message.contains("A is the least to operate."));

    // The thread is remembered, in memory and in the file.
    let held = bench.state_file();
    assert_eq!(held.gradings.len(), 1);
    assert_eq!(held.gradings[0].thread.as_str(), "thr_1");
    assert_eq!(held.gradings[0].decision, id);
    assert_eq!(held.gradings[0].read_at.len(), 2);
    assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));

    // While it runs nothing else happens, however often the runner looks.
    bench.runner.pass().await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.status(&id).await, StatusKind::Grading);

    // It finishes with a report.
    let report = report_for(&bench.read(&id).await.decision);
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;
    let graded = bench.read(&id).await;
    assert_eq!(graded.decision.status.kind(), StatusKind::NeedsYou);
    let grading = graded.decision.grading.expect("a grading");
    assert_eq!(grading.report, report);
    assert_eq!(grading.model, "claude-fable-5-2");
    assert_eq!(grading.thread.as_str(), "thr_1");
    assert_eq!(grading.read_at.len(), 2);
    assert!(matches!(bench.job(&id).await, JobState::Done { .. }));
    assert!(bench.state_file().gradings.is_empty());

    // Done is done: no second thread, no second look.
    let reads = bench.t3.reads.load(Ordering::SeqCst);
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.t3.reads.load(Ordering::SeqCst), reads);
    // The report was in the thread's last message: it was never asked for.
    assert!(bench.requests(0).await.is_empty());
}

#[tokio::test]
async fn should_grade_a_restricted_decision_without_the_service_hearing_of_it() {
    let bench = Bench::new();
    let filed = bench
        .world
        .file(
            "secret",
            asking(
                restricted(World::filing()),
                "Should the unannounced finding be fixed first?",
            ),
        )
        .await;
    let id = filed.decision.id.clone();
    assert_eq!(id, DecisionId::local(1));
    bench.world.service.forget_seen();

    bench.runner.pass().await;
    let starts = bench.t3.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(
        starts[0].title,
        "Grade L-1: Should the unannounced finding be fixed first?"
    );
    // No commit was named: the repository's default branch.
    assert_eq!(starts[0].worktree, DEFAULT_REF);
    let report = report_for(&bench.read(&id).await.decision);
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;
    assert_eq!(bench.status(&id).await, StatusKind::NeedsYou);
    // The service was asked for its own work, and told nothing of this.
    assert!(bench.world.service.decisions().is_empty());
    assert!(
        bench
            .world
            .service
            .calls()
            .iter()
            .all(|call| ["listJobs", "listActions"].contains(call)),
        "{:?}",
        bench.world.service.calls()
    );
}

#[tokio::test]
async fn should_fail_a_grading_with_a_plain_sentence_whatever_goes_wrong_in_its_thread() {
    let cases: Vec<(ThreadState, &str)> = vec![
        (
            ThreadState::Failed {
                reason: Some("The provider gave up.".into()),
            },
            "The grading thread failed: The provider gave up.",
        ),
        (
            ThreadState::Failed { reason: None },
            "The grading thread failed or was stopped.",
        ),
        (
            ThreadState::WaitingForUser,
            "The grading thread stopped to ask a question",
        ),
    ];
    for (state, sentence) in cases {
        let bench = Bench::new();
        let filed = bench.world.file("grade", World::filing()).await;
        let id = filed.decision.id.clone();
        bench.runner.pass().await;
        bench.t3.set("thr_1", state.clone());
        bench.runner.pass().await;
        let job = bench.job(&id).await;
        assert!(
            Bench::job_error(&job).starts_with(sentence),
            "{state:?}: {job:?}"
        );
        assert!(bench.state_file().gradings.is_empty());
        assert_eq!(bench.status(&id).await, StatusKind::Grading);
        // Not started again at once.
        assert_eq!(bench.t3.starts().len(), 1, "{state:?}");
        // A thread that did not finish has no report to hand in again.
        assert!(bench.requests(0).await.is_empty(), "{state:?}");
    }
}

#[tokio::test]
async fn should_hand_in_a_report_the_register_refuses_as_a_failure() {
    let bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    bench.runner.pass().await;
    // A report that reads as one, and grades an option the decision does
    // not have. Core's check finds that in the thread's last message, so
    // the thread is asked to hand its report in again; it hands in the same
    // one, and that is for the register to refuse.
    let mut report = report_for(&bench.read(&id).await.decision);
    report.grades[0].option = "Z".parse().unwrap();
    let report = serde_json::to_value(&report).unwrap();
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(report.clone()),
        },
    );
    bench.t3.hands_in("thr_1", Ok(report));
    bench.pass_until_answered().await;
    assert_eq!(bench.requests(1).await.len(), 1);
    let job = bench.job(&id).await;
    assert!(
        Bench::job_error(&job).starts_with("The register did not accept the grading report:"),
        "{job:?}"
    );
    assert!(bench.read(&id).await.decision.grading.is_none());
    assert!(bench.state_file().gradings.is_empty());
}

// ----------------------------------------------------------------------
// Getting the report: the last message first, then one request.

/// What `t3 thread show --json` prints for a finished thread whose last
/// message is `reply`, read the way the app reads it.
fn finished_saying(reply: &str) -> ThreadState {
    let shown = json!({
        "thread": {
            "threadId": "mcp:dead6979-2e01-4960-a073-a155825f2ebc",
            "status": "completed",
            "latestRunId": "run:thread:mcp%3Adead6979:ordinal:1",
            "activeRunId": null,
            "pendingRequestCount": 0,
        },
        "messages": [
            {"role": "user", "runId": "run:thread:mcp%3Adead6979:ordinal:1", "text": "Grade it."},
            {"role": "assistant", "runId": "run:thread:mcp%3Adead6979:ordinal:1", "text": reply},
        ],
        "error": null,
    });
    parse_thread_show(&shown.to_string()).expect("a thread whose state can be told")
}

#[tokio::test]
async fn should_take_the_report_from_the_last_message_and_ask_for_nothing() {
    let bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    bench.runner.pass().await;
    let report = report_for(&bench.read(&id).await.decision);
    // As a model writes it: a word before the report, between backticks.
    let reply = format!("Submitted: `{}`", serde_json::to_string(&report).unwrap());
    bench.t3.set("thr_1", finished_saying(&reply));

    bench.runner.pass().await;
    assert_eq!(bench.status(&id).await, StatusKind::NeedsYou);
    assert_eq!(
        bench.read(&id).await.decision.grading.unwrap().report,
        report
    );
    assert!(matches!(bench.job(&id).await, JobState::Done { .. }));
    for _ in 0..2 {
        bench.runner.pass().await;
    }
    assert!(bench.requests(0).await.is_empty());
    assert!(bench.t3.sends().is_empty());
}

#[tokio::test]
async fn should_ask_the_thread_once_for_its_report_when_its_last_message_holds_none() {
    /// How a thread that finished looks, given the report it worked out.
    type LastMessage = fn(&Value) -> ThreadState;
    // What the last message holds instead of the report.
    let cases: Vec<(&str, LastMessage)> = vec![
        ("no object at all", |_| finished_saying("Submitted.")),
        ("prose about the submission, as measured", |_| {
            finished_saying("Submitted: `{\"ok\": true, \"note\": \"hello\"}`.")
        }),
        ("a report cut short", |report| {
            let whole = report.to_string();
            finished_saying(&whole[..whole.len() / 2])
        }),
        ("a report that does not fit the decision", |report| {
            let mut other = report.clone();
            other["pick"]["option"] = json!("Z");
            finished_saying(&other.to_string())
        }),
        ("nothing readable", |_| ThreadState::Finished {
            output: None,
        }),
    ];
    for (what, last_message) in cases {
        let bench = Bench::new();
        let filed = bench.world.file("grade", World::filing()).await;
        let id = filed.decision.id.clone();
        bench.runner.pass().await;
        let report = report_for(&bench.read(&id).await.decision);
        let written = serde_json::to_value(&report).unwrap();
        bench.t3.set("thr_1", last_message(&written));
        bench.t3.hands_in("thr_1", Ok(written));

        bench.runner.pass().await;
        // Asked, with the fixed message and the grading schema, and noted
        // in the state file. Nothing is failed and no thread is started.
        let requests = bench.requests(1).await;
        assert_eq!(requests.len(), 1, "{what}");
        assert_eq!(requests[0].thread, "thr_1");
        assert_eq!(requests[0].text, brief::HAND_IN_AGAIN);
        assert_eq!(requests[0].timeout, REQUEST_OUTPUT_TIMEOUT);
        assert_eq!(
            requests[0].schema_file,
            bench.dir.path().join("cache").join(brief::SCHEMA_FILE)
        );
        assert_eq!(
            std::fs::read_to_string(&requests[0].schema_file).unwrap(),
            brief::GRADING_SCHEMA
        );
        let held = bench.state_file();
        assert_eq!(held.gradings.len(), 1, "{what}");
        assert!(held.gradings[0].resubmission_asked_at.is_some(), "{what}");
        assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));

        // Its answer is the report.
        bench.settle().await;
        bench.runner.pass().await;
        assert_eq!(bench.status(&id).await, StatusKind::NeedsYou, "{what}");
        let grading = bench.read(&id).await.decision.grading.expect("a grading");
        assert_eq!(grading.report, report, "{what}");
        assert_eq!(grading.thread.as_str(), "thr_1");
        assert!(matches!(bench.job(&id).await, JobState::Done { .. }));
        assert!(bench.state_file().gradings.is_empty());

        // Once, and no thread was sent a message any other way.
        for _ in 0..3 {
            bench.runner.pass().await;
        }
        assert_eq!(bench.requests(1).await.len(), 1, "{what}");
        assert!(bench.t3.sends().is_empty());
        assert_eq!(bench.t3.starts().len(), 1, "{what}");
    }
}

#[tokio::test]
async fn should_fail_a_grading_whose_thread_hands_in_no_report_when_asked_again() {
    let cases: Vec<(Option<Result<Value, ActFailure>>, &str)> = vec![
        // The thread's run failed.
        (
            Some(Err(ActFailure::unclear(
                "The thread's run failed: The provider gave up.",
            ))),
            "The grading thread finished without a usable report. It was asked once to hand the report in again: The thread's run failed: The provider gave up.",
        ),
        // T3 Code was not there to ask.
        (
            Some(Err(ActFailure::not_done(
                "T3 Code's t3 command is not installed on this computer.",
            ))),
            "The grading thread finished without a usable report. It was asked once to hand the report in again: T3 Code's t3 command is not installed on this computer.",
        ),
        // No answer in time.
        (
            None,
            "The grading thread finished without a usable report. It was asked once to hand the report in again: T3 Code gave no answer within 900 seconds",
        ),
        // It handed something in, and that is no report.
        (
            Some(Ok(json!({"ok": true, "note": "hello"}))),
            "The grading thread finished without a usable report. What it handed in when asked again is not a grading report:",
        ),
    ];
    for (answer, sentence) in cases {
        let bench = Bench::new();
        let filed = bench.world.file("grade", World::filing()).await;
        let id = filed.decision.id.clone();
        bench.runner.pass().await;
        bench.t3.set("thr_1", finished_saying("Submitted."));
        if let Some(answer) = answer {
            bench.t3.hands_in("thr_1", answer);
        }

        bench.pass_until_answered().await;
        let job = bench.job(&id).await;
        let error = Bench::job_error(&job);
        assert!(error.starts_with(NO_USABLE_REPORT), "{error}");
        assert!(error.starts_with(sentence), "{error}");
        assert!(bench.state_file().gradings.is_empty());
        assert!(bench.read(&id).await.decision.grading.is_none());
        assert_eq!(bench.status(&id).await, StatusKind::Grading);

        // Asked once, and the thread is not looked at again.
        let reads = bench.t3.reads.load(Ordering::SeqCst);
        for _ in 0..3 {
            bench.runner.pass().await;
        }
        assert_eq!(bench.requests(1).await.len(), 1, "{sentence}");
        assert_eq!(bench.t3.reads.load(Ordering::SeqCst), reads);
        assert_eq!(bench.t3.starts().len(), 1);

        // The job is tried again like any failed grading: a new thread,
        // which gets a request of its own should it need one.
        bench.pass_time(GRADING_RETRY_AFTER);
        bench.runner.pass().await;
        assert_eq!(bench.t3.starts().len(), 2);
        assert_eq!(bench.state_file().gradings[0].resubmission_asked_at, None);
    }
}

#[tokio::test]
async fn should_go_on_with_everything_else_while_a_thread_is_asked_for_its_report() {
    let bench = Bench::new();
    let slow = bench.world.file("slow", World::filing()).await;
    let quick = bench
        .world
        .file("quick", asking(World::filing(), "Another question?"))
        .await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 2);
    let run_of = |id: &DecisionId| {
        bench
            .state_file()
            .gradings
            .into_iter()
            .find(|run| &run.decision == id)
            .expect("a grading in flight")
    };
    let slow_thread = run_of(&slow.decision.id).thread;
    let quick_thread = run_of(&quick.decision.id).thread;

    // The first thread finished without its report in its last message,
    // and takes its time to hand it in again.
    let gate = bench.t3.hold_outputs();
    let report = report_for(&bench.read(&slow.decision.id).await.decision);
    bench
        .t3
        .set(slow_thread.as_str(), finished_saying("Submitted."));
    bench.t3.hands_in(
        slow_thread.as_str(),
        Ok(serde_json::to_value(&report).unwrap()),
    );
    bench.runner.pass().await;
    assert_eq!(bench.requests(1).await.len(), 1);

    // The pass came back, and the next ones do their work: the other
    // grading is handed in, an answer's message is sent.
    let other = report_for(&bench.read(&quick.decision.id).await.decision);
    bench.t3.set(
        quick_thread.as_str(),
        ThreadState::Finished {
            output: Some(serde_json::to_value(&other).unwrap()),
        },
    );
    let decided = bench
        .world
        .waiting(
            "act",
            with_links(
                asking(World::filing(), "Which fetch call should the SDK keep?"),
                vec![waits("thr_waits")],
            ),
        )
        .await;
    bench.decide(&decided).await;
    bench.runner.pass().await;
    assert_eq!(bench.status(&quick.decision.id).await, StatusKind::NeedsYou);
    assert_eq!(bench.t3.sends().len(), 1);
    assert_eq!(bench.t3.sends()[0].0, "thr_waits");

    // The thread that was asked is neither asked again nor read while its
    // answer is out, and this computer's hold on its job is kept up.
    let lease = run_of(&slow.decision.id).lease_until;
    let reads = bench.t3.reads.load(Ordering::SeqCst);
    bench.pass_time(TimeDelta::minutes(50));
    for _ in 0..3 {
        bench.runner.pass().await;
    }
    assert_eq!(bench.requests(1).await.len(), 1);
    assert_eq!(bench.t3.reads.load(Ordering::SeqCst), reads);
    assert!(run_of(&slow.decision.id).lease_until > lease);
    assert!(matches!(
        bench.job(&slow.decision.id).await,
        JobState::Claimed { .. }
    ));
    assert_eq!(bench.status(&slow.decision.id).await, StatusKind::Grading);

    // The answer comes, and the next pass hands it in.
    gate.add_permits(1);
    bench.settle().await;
    bench.runner.pass().await;
    assert_eq!(bench.status(&slow.decision.id).await, StatusKind::NeedsYou);
    assert_eq!(
        bench
            .read(&slow.decision.id)
            .await
            .decision
            .grading
            .unwrap()
            .report,
        report
    );
    assert_eq!(bench.requests(1).await.len(), 1);
}

#[tokio::test]
async fn should_not_ask_a_thread_twice_when_the_app_restarts() {
    // The answer never came: the app was closed while the request was out.
    let asked = || async {
        let bench = Bench::new();
        let filed = bench.world.file("grade", World::filing()).await;
        bench.runner.pass().await;
        bench.t3.hold_outputs();
        bench.t3.set("thr_1", finished_saying("Submitted."));
        bench.runner.pass().await;
        assert_eq!(bench.requests(1).await.len(), 1);
        assert!(
            bench.state_file().gradings[0]
                .resubmission_asked_at
                .is_some()
        );
        (bench, filed.decision.id)
    };

    // The thread's last message still holds no report: the job fails, and
    // the thread is not asked again.
    let (mut bench, id) = asked().await;
    bench.restart();
    bench.pass_until_answered().await;
    assert_eq!(bench.requests(1).await.len(), 1);
    let job = bench.job(&id).await;
    assert_eq!(
        Bench::job_error(&job),
        "The grading thread finished without a usable report. It was asked once to hand the report in again, and PR Status was restarted before the answer came."
    );
    assert!(bench.state_file().gradings.is_empty());

    // The thread is still at work on the request: it is followed, not
    // asked. Its last message then holds the report, which is free to read.
    let (mut bench, id) = asked().await;
    bench.restart();
    bench.t3.set("thr_1", ThreadState::Running);
    for _ in 0..3 {
        bench.runner.pass().await;
    }
    assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));
    let report = report_for(&bench.read(&id).await.decision);
    bench.t3.set(
        "thr_1",
        finished_saying(&format!(
            "Submitted again:\n```json\n{}\n```",
            json!(report)
        )),
    );
    bench.pass_until_answered().await;
    assert_eq!(bench.status(&id).await, StatusKind::NeedsYou);
    assert_eq!(bench.requests(1).await.len(), 1);

    // The thread never finishes the request: given up after the time the
    // request would have waited.
    let (mut bench, id) = asked().await;
    bench.restart();
    bench.t3.set("thr_1", ThreadState::Running);
    bench.pass_time(TimeDelta::minutes(14));
    bench.runner.pass().await;
    assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));
    bench.pass_time(TimeDelta::minutes(1));
    bench.runner.pass().await;
    let job = bench.job(&id).await;
    assert_eq!(
        Bench::job_error(&job),
        "The grading thread finished without a usable report. It was asked once to hand the report in again, and gave none in time."
    );
    assert_eq!(bench.requests(1).await.len(), 1);
}

#[tokio::test]
async fn should_not_ask_for_a_report_once_the_switch_is_off() {
    let bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    bench.runner.pass().await;
    bench.t3.set("thr_1", finished_saying("Submitted."));
    // Turned off while the pass reads the thread.
    let app = Arc::clone(&bench.world.app);
    *bench.t3.during_read.lock().unwrap() = Some(Box::new(move || {
        app.settings.lock().unwrap().runner.enabled = false;
    }));
    bench.pass_until_answered().await;
    assert!(bench.requests(0).await.is_empty());
    // Nothing was noted either: the thread was not asked.
    assert_eq!(bench.state_file().gradings[0].resubmission_asked_at, None);
    assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));

    // Turned on again, it is asked, once.
    *bench.t3.during_read.lock().unwrap() = None;
    bench.set_runner(|runner| runner.enabled = true);
    let report = report_for(&bench.read(&id).await.decision);
    bench
        .t3
        .hands_in("thr_1", Ok(serde_json::to_value(&report).unwrap()));
    bench.pass_until_answered().await;
    assert_eq!(bench.requests(1).await.len(), 1);
    assert_eq!(bench.status(&id).await, StatusKind::NeedsYou);
}

#[tokio::test]
async fn should_fail_a_grading_that_has_no_t3_project_to_run_in() {
    // No project is a clone of the decision's repository.
    let bench = Bench::new();
    bench
        .projects
        .projects
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .truncate(1);
    let filed = bench.world.file("grade", World::filing()).await;
    bench.runner.pass().await;
    let job = bench.job(&filed.decision.id).await;
    assert_eq!(
        Bench::job_error(&job),
        "No T3 Code project on this computer is a clone of dashpay/platform. Add that repository as a project in T3 Code, then ask for a regrade."
    );
    assert!(bench.t3.starts().is_empty());
    assert!(bench.state_file().gradings.is_empty());

    // The decision names no repository.
    let bench = Bench::new();
    let filed = bench
        .world
        .file(
            "grade",
            NewDecision {
                project: None,
                ..World::filing()
            },
        )
        .await;
    bench.runner.pass().await;
    let job = bench.job(&filed.decision.id).await;
    assert!(
        Bench::job_error(&job).starts_with("The decision names no repository"),
        "{job:?}"
    );
    assert!(bench.t3.starts().is_empty());

    // T3 Code is not installed.
    let bench = Bench::new();
    *bench.projects.projects.lock().unwrap() = None;
    let filed = bench.world.file("grade", World::filing()).await;
    bench.runner.pass().await;
    assert!(
        Bench::job_error(&bench.job(&filed.decision.id).await)
            .starts_with("T3 Code is not installed on this computer"),
    );

    // The clone does not say what its default branch is.
    let bench = Bench::new();
    *bench.projects.default_ref.lock().unwrap() = None;
    let filed = bench.world.file("grade", World::filing()).await;
    bench.runner.pass().await;
    assert!(
        Bench::job_error(&bench.job(&filed.decision.id).await)
            .starts_with("The default branch of dashpay/platform could not be read"),
    );
    assert!(bench.t3.starts().is_empty());
}

#[tokio::test]
async fn should_grade_at_most_two_decisions_at_a_time() {
    let bench = Bench::new();
    let mut ids = Vec::new();
    for name in ["one", "two", "three"] {
        let filed = bench
            .world
            .file(name, asking(World::filing(), &format!("Question {name}?")))
            .await;
        ids.push(filed.decision.id);
    }
    // One more, on this computer only: the limit counts both registers.
    bench.world.file("local", restricted(World::filing())).await;

    bench.runner.pass().await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 2);
    assert_eq!(bench.state_file().gradings.len(), 2);

    // One finishes: there is room for one more.
    let first = bench.state_file().gradings[0].clone();
    let report = report_for(&bench.read(&first.decision).await.decision);
    bench.t3.set(
        first.thread.as_str(),
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 3);
    assert_eq!(bench.state_file().gradings.len(), 2);
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 3);
}

#[tokio::test]
async fn should_not_take_new_gradings_when_told_not_to_and_still_finish_the_ones_in_flight() {
    let bench = Bench::new();
    let first = bench.world.file("one", World::filing()).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);

    bench.set_runner(|runner| runner.grade_new_decisions = false);
    let second = bench
        .world
        .file("two", asking(World::filing(), "Another question?"))
        .await;
    let report = report_for(&bench.read(&first.decision.id).await.decision);
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;
    assert_eq!(bench.status(&first.decision.id).await, StatusKind::NeedsYou);
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.job(&second.decision.id).await, JobState::Queued);
}

#[tokio::test]
async fn should_not_lose_a_running_grading_when_the_app_restarts() {
    let mut bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);

    bench.restart();
    bench.runner.pass().await;
    // The same thread is followed; no second one is started.
    assert_eq!(bench.t3.starts().len(), 1);
    assert!(bench.t3.reads.load(Ordering::SeqCst) >= 1);

    let report = report_for(&bench.read(&id).await.decision);
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;
    assert_eq!(bench.status(&id).await, StatusKind::NeedsYou);
    assert_eq!(
        bench
            .read(&id)
            .await
            .decision
            .grading
            .unwrap()
            .thread
            .as_str(),
        "thr_1"
    );
}

#[tokio::test]
async fn should_renew_its_hold_while_a_grading_runs_and_give_up_after_two_hours() {
    let bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    bench.runner.pass().await;
    let first_lease = bench.state_file().gradings[0].lease_until;

    // Well before the hold runs out nothing is renewed.
    bench.pass_time(TimeDelta::minutes(10));
    bench.runner.pass().await;
    assert_eq!(bench.state_file().gradings[0].lease_until, first_lease);

    // Near its end it is, and the thread is still followed.
    bench.pass_time(TimeDelta::minutes(40));
    bench.runner.pass().await;
    let renewed = bench.state_file().gradings[0].lease_until;
    assert!(
        renewed > first_lease,
        "{renewed} is not after {first_lease}"
    );
    assert!(matches!(bench.job(&id).await, JobState::Claimed { .. }));

    // A thread whose state cannot be read counts as still running.
    bench
        .t3
        .states
        .lock()
        .unwrap()
        .insert("thr_1".into(), Err("T3 Code is not running".into()));
    bench.runner.pass().await;
    assert_eq!(bench.state_file().gradings.len(), 1);

    bench.pass_time(GRADING_GIVE_UP);
    bench.runner.pass().await;
    let job = bench.job(&id).await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert!(
        Bench::job_error(&job).starts_with("The grading did not finish within two hours."),
        "{job:?}"
    );
    assert!(bench.state_file().gradings.is_empty());
}

#[tokio::test]
async fn should_try_a_failed_grading_three_times_in_all_with_a_pause_between() {
    let bench = Bench::new();
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    for attempt in 1..=3_usize {
        bench.runner.pass().await;
        assert_eq!(bench.t3.starts().len(), attempt);
        bench.t3.set(
            &format!("thr_{attempt}"),
            ThreadState::Failed { reason: None },
        );
        bench.runner.pass().await;
        // Failed a moment ago: not started again yet.
        bench.runner.pass().await;
        assert_eq!(bench.t3.starts().len(), attempt);
        bench.pass_time(GRADING_RETRY_AFTER);
    }
    bench.runner.pass().await;
    bench.pass_time(TimeDelta::hours(5));
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 3);
    assert!(matches!(bench.job(&id).await, JobState::Failed { .. }));
}

#[tokio::test]
async fn should_not_start_a_second_grading_thread_when_the_first_may_be_running() {
    let bench = Bench::new();
    *bench.t3.start_fails.lock().unwrap() = Some(ActFailure::unclear(
        "T3 Code gave no answer within 180 seconds when asked to start the thread.",
    ));
    let filed = bench.world.file("grade", World::filing()).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert!(Bench::job_error(&bench.job(&filed.decision.id).await).contains("gave no answer"));
    *bench.t3.start_fails.lock().unwrap() = None;
    bench.pass_time(TimeDelta::hours(1));
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.state_file().stopped_jobs.len(), 1);
}

// ----------------------------------------------------------------------
// Actions.

#[tokio::test]
async fn should_carry_out_each_kind_of_action_once() {
    let bench = Bench::new();
    let links = vec![
        waits("thr_waits"),
        NewLink::blocks(LinkTarget::QuestionCard {
            thread: thread("thr_asks"),
            card: "card_1".parse().unwrap(),
        }),
        work(PROJECT_ROOT),
        NewLink::blocks(LinkTarget::Issue {
            repo: repo(),
            number: 55,
        }),
    ];
    let decision = bench
        .world
        .waiting("act", with_links(World::filing(), links))
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;
    assert_eq!(
        bench.actions(&id).await,
        vec![
            ("messageThread".to_owned(), "planned".to_owned(), None),
            ("answerCard".to_owned(), "planned".to_owned(), None),
            ("startThread".to_owned(), "planned".to_owned(), None),
            ("comment".to_owned(), "planned".to_owned(), None),
        ]
    );

    bench.runner.pass().await;

    // The waiting thread got core's message; the card's thread got its
    // answer as a message.
    let sends = bench.t3.sends();
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[0].0, "thr_waits");
    assert!(sends[0].1.contains("D-1"), "{}", sends[0].1);
    assert_eq!(sends[1].0, "thr_asks");
    assert!(
        sends[1]
            .1
            .starts_with("This is the answer to the question you asked and are waiting on."),
        "{}",
        sends[1].1
    );
    // The prepared thread was started from its brief, as it stands.
    let starts = bench.t3.starts();
    assert_eq!(
        starts,
        vec![StartRequest {
            project: PROJECT_ROOT.to_owned(),
            title: "Rename the fetch call".to_owned(),
            provider: "claudeAgent".to_owned(),
            model: "claude-fable-5-2".to_owned(),
            effort: "high".to_owned(),
            worktree: "v5.1-dev".to_owned(),
            output_schema: None,
            message: "Rename fetch_one to fetch in the SDK and open a pull request.".to_owned(),
        }]
    );
    // The comment went out through the app's GitHub client, as the user.
    let comments = bench.world.app.comments();
    assert_eq!(comments.len(), 1);
    assert_eq!((comments[0].0.as_str(), comments[0].1), (PLATFORM, 55));
    assert!(!comments[0].2.trim().is_empty());

    let done = bench.world.area.actions(id.clone()).await.unwrap().actions;
    let results: Vec<ActionResult> = done
        .iter()
        .map(|view| match &view.action.state {
            ActionState::Done { result, .. } => result.clone(),
            other => panic!("{:?} is not done: {other:?}", view.action.kind),
        })
        .collect();
    assert_eq!(
        results,
        vec![
            ActionResult::Sent,
            ActionResult::Answered,
            ActionResult::ThreadStarted {
                thread: thread("thr_1")
            },
            ActionResult::Commented {
                url: Some("https://github.com/dashpay/platform/issues/55#issuecomment-1".into())
            },
        ]
    );
    // Every action ran, and nothing it blocked is left waiting: the
    // decision is done. The started thread is noted on the link that held
    // its brief.
    let after = bench.read(&id).await.decision;
    assert_eq!(after.status.kind(), StatusKind::Done);
    assert!(after.links.iter().any(|link| matches!(&link.target,
        LinkTarget::Work { started: Some(started), .. } if started.as_str() == "thr_1")));

    // Nothing runs twice.
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 2);
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.world.app.comments().len(), 1);
    assert_eq!(bench.state_file().starts.count, 1);
    assert!(
        bench
            .state_file()
            .actions
            .values()
            .all(|note| note.ran.is_none())
    );
}

#[tokio::test]
async fn should_leave_releasing_another_decision_to_the_register() {
    let bench = Bench::new();
    // The decision released is graded again, which is not what this is
    // about.
    bench.set_runner(|runner| runner.grade_new_decisions = false);
    let waiting = bench
        .world
        .waiting("later", asking(World::filing(), "What comes after?"))
        .await;
    let first = bench
        .world
        .waiting(
            "first",
            with_links(
                World::filing(),
                vec![NewLink::blocks(LinkTarget::Decision {
                    decision: waiting.decision.id.clone(),
                })],
            ),
        )
        .await;
    bench.decide(&first).await;
    let actions = bench
        .world
        .area
        .actions(first.decision.id.clone())
        .await
        .unwrap();
    assert!(matches!(
        actions.actions[0].action.kind,
        ActionKind::ReleaseDecision { .. }
    ));
    assert!(matches!(
        actions.actions[0].action.state,
        ActionState::Done {
            result: ActionResult::Released,
            ..
        }
    ));
    bench.runner.pass().await;
    assert!(bench.t3.sends().is_empty() && bench.t3.starts().is_empty());
}

#[tokio::test]
async fn should_hold_a_start_back_while_the_viewer_has_five_open_pull_requests_there() {
    let bench = Bench::new();
    let mine = |count: u64| {
        let mut prs: Vec<_> = (1..=count).map(|n| pr(PLATFORM, n, VIEWER)).collect();
        // Other people's, and the viewer's elsewhere, hold none of the slots.
        prs.push(pr(PLATFORM, 90, "ana"));
        prs.push(pr("dashpay/grovedb", 91, VIEWER));
        snapshot(Some(VIEWER), prs)
    };
    bench.world.app.set_snapshot(mine(5));
    let decision = bench
        .world
        .waiting(
            "act",
            with_links(
                World::filing(),
                vec![work(PROJECT_ROOT), waits("thr_waits")],
            ),
        )
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;

    bench.runner.pass().await;
    assert!(bench.t3.starts().is_empty());
    // The start waits, unclaimed, and says why. The message went out.
    assert_eq!(
        bench.actions(&id).await,
        vec![
            (
                "startThread".to_owned(),
                "planned".to_owned(),
                Some("Waiting for a free pull request slot in Dashpay/Platform.".to_owned())
            ),
            ("messageThread".to_owned(), "done".to_owned(), None),
        ]
    );
    assert_eq!(bench.state_file().starts.count, 0);

    // One merges: there is a slot.
    bench.world.app.set_snapshot(mine(4));
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(
        bench.actions(&id).await[0],
        ("startThread".to_owned(), "done".to_owned(), None)
    );
}

#[tokio::test]
async fn should_hold_starts_back_once_todays_allowance_is_used_up() {
    let bench = Bench::new();
    bench.set_runner(|runner| runner.max_starts_per_day = 1);
    let mut ids = Vec::new();
    for name in ["one", "two"] {
        let decision = bench
            .world
            .waiting(
                name,
                with_links(
                    asking(World::filing(), &format!("Question {name}?")),
                    vec![work(PROJECT_ROOT)],
                ),
            )
            .await;
        bench.decide(&decision).await;
        ids.push(decision.decision.id);
    }

    bench.runner.pass().await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    let states: Vec<_> = [
        bench.actions(&ids[0]).await.remove(0),
        bench.actions(&ids[1]).await.remove(0),
    ]
    .into_iter()
    .map(|(_, state, reason)| (state, reason))
    .collect();
    assert!(states.contains(&("done".to_owned(), None)), "{states:?}");
    assert!(
        states.contains(&(
            "planned".to_owned(),
            Some("Today's limit of 1 started threads is reached.".to_owned())
        )),
        "{states:?}"
    );
    assert_eq!(bench.state_file().starts.count, 1);

    // The count is kept across a restart, and starts afresh the next day.
    let mut bench = bench;
    bench.restart();
    bench.world.area.set_runner(bench.runner.clone());
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    bench.pass_time(TimeDelta::days(1));
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 2);
    assert_eq!(bench.state_file().starts.count, 1);

    // A grading thread is not counted against the allowance.
    bench
        .world
        .file("grade", asking(World::filing(), "One more?"))
        .await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 3);
    assert_eq!(bench.state_file().starts.count, 1);
}

#[tokio::test]
async fn should_try_a_failed_action_three_times_then_stop_until_the_person_asks_again() {
    let bench = Bench::new();
    *bench.t3.send_fails.lock().unwrap() = Some(ActFailure::not_done(
        "T3 Code could not send the message: it is not running.",
    ));
    let decision = bench
        .world
        .waiting("act", with_links(World::filing(), vec![waits("thr_waits")]))
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;

    for attempt in 1..=3_usize {
        bench.runner.pass().await;
        assert_eq!(bench.t3.sends().len(), attempt);
        // It failed a moment ago: not tried again yet.
        bench.runner.pass().await;
        assert_eq!(bench.t3.sends().len(), attempt);
        bench.pass_time(ACTION_RETRY_AFTER);
    }
    let failed = bench.world.area.actions(id.clone()).await.unwrap().actions;
    assert_eq!(failed[0].action.attempts, 3);
    match &failed[0].action.state {
        ActionState::Failed { error, .. } => {
            assert_eq!(
                error,
                "T3 Code could not send the message: it is not running."
            );
        }
        other => panic!("{other:?}"),
    }
    // Three times in all: left failed from here on.
    for _ in 0..3 {
        bench.pass_time(TimeDelta::hours(1));
        bench.runner.pass().await;
    }
    assert_eq!(bench.t3.sends().len(), 3);

    // Retry. T3 Code runs again by now.
    *bench.t3.send_fails.lock().unwrap() = None;
    bench.retry(&id).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 4);
    assert_eq!(
        bench.actions(&id).await,
        vec![("messageThread".to_owned(), "done".to_owned(), None)]
    );
    assert_eq!(bench.status(&id).await, StatusKind::Done);
}

#[tokio::test]
async fn should_not_repeat_by_itself_what_may_have_happened() {
    let bench = Bench::new();
    *bench.t3.send_fails.lock().unwrap() = Some(ActFailure::unclear(
        "T3 Code gave no answer within 60 seconds when asked to send the message.",
    ));
    bench
        .world
        .app
        .comment_fails
        .lock()
        .unwrap()
        .replace(CommentFails::Network);
    let decision = bench
        .world
        .waiting(
            "act",
            with_links(
                World::filing(),
                vec![
                    waits("thr_waits"),
                    NewLink::blocks(LinkTarget::Issue {
                        repo: repo(),
                        number: 55,
                    }),
                ],
            ),
        )
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);
    let failed = bench.world.area.actions(id.clone()).await.unwrap().actions;
    assert!(
        failed
            .iter()
            .all(|view| matches!(view.action.state, ActionState::Failed { .. }))
    );
    match &failed[1].action.state {
        ActionState::Failed { error, .. } => assert!(
            error.starts_with("The comment on dashpay/platform#55 was not posted:"),
            "{error}"
        ),
        other => panic!("{other:?}"),
    }

    // Both are left alone, however long the runner waits.
    *bench.t3.send_fails.lock().unwrap() = None;
    *bench.world.app.comment_fails.lock().unwrap() = None;
    bench.pass_time(TimeDelta::hours(2));
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);
    assert!(bench.world.app.comments().is_empty());
    assert!(bench.state_file().actions.values().all(|note| note.stopped));

    // The person looked, and asks for them again.
    bench.retry(&id).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 2);
    assert_eq!(bench.world.app.comments().len(), 1);
}

#[tokio::test]
async fn should_try_again_a_comment_github_clearly_refused() {
    let bench = Bench::new();
    bench
        .world
        .app
        .comment_fails
        .lock()
        .unwrap()
        .replace(CommentFails::NotFound);
    let decision = bench
        .world
        .waiting(
            "act",
            with_links(
                World::filing(),
                vec![NewLink::blocks(LinkTarget::Issue {
                    repo: repo(),
                    number: 55,
                })],
            ),
        )
        .await;
    bench.decide(&decision).await;
    bench.runner.pass().await;
    assert!(
        bench
            .state_file()
            .actions
            .values()
            .all(|note| !note.stopped)
    );
    *bench.world.app.comment_fails.lock().unwrap() = None;
    bench.pass_time(ACTION_RETRY_AFTER);
    bench.runner.pass().await;
    assert_eq!(bench.world.app.comments().len(), 1);
}

#[tokio::test]
async fn should_report_an_action_that_ran_instead_of_running_it_again() {
    let bench = Bench::new();
    let decision = bench
        .world
        .waiting("act", with_links(World::filing(), vec![waits("thr_waits")]))
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;

    // The network goes away while the message is being sent: it is sent,
    // and the register cannot be told.
    let cut = Arc::new(AtomicBool::new(true));
    let service = Arc::clone(&bench.world.service);
    let once = Arc::clone(&cut);
    *bench.t3.during_send.lock().unwrap() = Some(Box::new(move || {
        if once.swap(false, Ordering::SeqCst) {
            service.set_reachable(false);
        }
    }));
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);
    let noted = bench.state_file();
    assert_eq!(
        noted.actions.values().next().unwrap().ran,
        Some(ActionResult::Sent)
    );

    // Still away: nothing more happens.
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);

    // Back: the result is reported, and the message is not sent twice.
    bench.world.service.set_reachable(true);
    bench.runner.pass().await;
    assert_eq!(bench.t3.sends().len(), 1);
    assert_eq!(
        bench.actions(&id).await,
        vec![("messageThread".to_owned(), "done".to_owned(), None)]
    );
    assert!(
        bench
            .state_file()
            .actions
            .values()
            .all(|note| note.ran.is_none())
    );
}

#[tokio::test]
async fn should_find_the_project_by_the_decisions_repository_when_the_brief_names_none_here() {
    let bench = Bench::new();
    let decision = bench
        .world
        .waiting(
            "act",
            with_links(World::filing(), vec![work("project-id-from-elsewhere")]),
        )
        .await;
    bench.decide(&decision).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 1);
    assert_eq!(bench.t3.starts()[0].project, PROJECT_ROOT);

    // A path inside a project is handed on as the brief wrote it.
    let inside = bench
        .world
        .waiting(
            "inside",
            with_links(
                asking(World::filing(), "And this one?"),
                vec![work("/src/scratch/notes")],
            ),
        )
        .await;
    bench.decide(&inside).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts()[1].project, "/src/scratch/notes");

    // Nowhere to start it: the action fails and says so.
    bench
        .projects
        .projects
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .clear();
    let nowhere = bench
        .world
        .waiting(
            "nowhere",
            with_links(
                asking(World::filing(), "And this?"),
                vec![work("/src/gone")],
            ),
        )
        .await;
    bench.decide(&nowhere).await;
    bench.runner.pass().await;
    assert_eq!(bench.t3.starts().len(), 2);
    let failed = bench
        .world
        .area
        .actions(nowhere.decision.id.clone())
        .await
        .unwrap()
        .actions;
    match &failed[0].action.state {
        ActionState::Failed { error, .. } => assert_eq!(
            error,
            "\"/src/gone\" is not a T3 Code project folder on this computer, and no T3 Code project here is a clone of dashpay/platform."
        ),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn should_attach_the_pull_request_of_work_it_started_to_the_decision_once() {
    let bench = Bench::new();
    let decision = bench
        .world
        .waiting("act", with_links(World::filing(), vec![work(PROJECT_ROOT)]))
        .await;
    let id = decision.decision.id.clone();
    bench.decide(&decision).await;
    bench.runner.pass().await;
    assert_eq!(bench.state_file().started.len(), 1);
    let pull_requests = |view: &DecisionView| -> Vec<u64> {
        view.decision
            .links
            .iter()
            .filter_map(|link| match &link.target {
                LinkTarget::PullRequest { number, .. } => Some(*number),
                _ => None,
            })
            .collect()
    };
    assert!(pull_requests(&bench.read(&id).await).is_empty());

    // The thread opens a pull request; T3 Code ties the two, and the app's
    // snapshot shows it. Another thread's pull request is not this one's.
    bench.world.app.set_snapshot(snapshot(
        Some(VIEWER),
        vec![
            with_thread(pr(PLATFORM, 77, VIEWER), "thr_1"),
            with_thread(pr(PLATFORM, 78, VIEWER), "thr_other"),
        ],
    ));
    bench.runner.pass().await;
    assert_eq!(pull_requests(&bench.read(&id).await), vec![77]);
    let version = bench.read(&id).await.decision.version;
    bench.runner.pass().await;
    bench.runner.pass().await;
    assert_eq!(pull_requests(&bench.read(&id).await), vec![77]);
    assert_eq!(bench.read(&id).await.decision.version, version);
    assert_eq!(
        bench.state_file().started[0].linked,
        vec!["dashpay/platform#77".to_owned()]
    );
}

// ----------------------------------------------------------------------
// The follow-up.

#[tokio::test]
async fn should_send_a_follow_up_to_the_thread_that_graded_and_say_how_to_answer() {
    let bench = Bench::new();
    let ask = |text: &str| FollowUpRequest { text: text.into() };
    let filed = bench.world.file("grade", World::filing()).await;
    let id = filed.decision.id.clone();
    // Not graded yet: there is nobody to ask.
    assert_eq!(
        code(
            bench
                .world
                .area
                .ask_follow_up(id.clone(), ask("Why B?"))
                .await
        ),
        ErrorCode::InvalidTransition
    );
    assert_eq!(
        code(
            bench
                .world
                .area
                .ask_follow_up(DecisionId::service(99), ask("Why B?"))
                .await
        ),
        ErrorCode::NotFound
    );

    // Graded by a thread on this computer.
    bench.runner.pass().await;
    let report = report_for(&bench.read(&id).await.decision);
    bench.t3.set(
        "thr_1",
        ThreadState::Finished {
            output: Some(serde_json::to_value(&report).unwrap()),
        },
    );
    bench.runner.pass().await;

    bench
        .world
        .area
        .ask_follow_up(id.clone(), ask("  Why B and not A?  "))
        .await
        .unwrap();
    let sends = bench.t3.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0, "thr_1");
    assert_eq!(sends[0].1, follow_up_message(&id, "Why B and not A?"));
    assert!(sends[0].1.starts_with("Why B and not A?\n\n"));
    assert!(sends[0].1.contains("`decide comment D-1 --reply -`"));
    assert!(sends[0].1.contains("Stay read-only"));
    assert!(sends[0].1.contains("do not just repeat your pick"));
    // The question is on the decision, as the person's, marked as one.
    let questions = |history: Vec<LogEntry>| -> Vec<(String, Option<String>)> {
        history
            .into_iter()
            .filter(|entry| entry.event.kind == EventKind::Commented)
            .map(|entry| {
                let detail = entry.event.detail.unwrap();
                (
                    detail["text"].as_str().unwrap().to_owned(),
                    detail["kind"].as_str().map(str::to_owned),
                )
            })
            .collect()
    };
    let asked = vec![("Why B and not A?".to_owned(), Some("question".to_owned()))];
    assert_eq!(questions(bench.history(&id).await), asked);

    // Too long to keep as a comment: refused before anything is sent.
    let long = "x".repeat(4_001);
    assert_eq!(
        code(bench.world.area.ask_follow_up(id.clone(), ask(&long)).await),
        ErrorCode::InvalidInput
    );
    assert_eq!(bench.t3.sends().len(), 1);

    // T3 Code cannot be reached: the person is told, in its words.
    *bench.t3.send_fails.lock().unwrap() = Some(ActFailure::not_done(
        "T3 Code could not send the message: it is not running.",
    ));
    let refused = bench
        .world
        .area
        .ask_follow_up(id.clone(), ask("And C?"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(
        refused.message,
        "T3 Code could not send the message: it is not running."
    );
    // A question that was not sent is not recorded as asked.
    assert_eq!(questions(bench.history(&id).await), asked);
}

// ----------------------------------------------------------------------
// The gate in `t3::cli`, against a stand-in for the `t3` command: a shell
// script in a temporary folder that notes what it was run with. Never the
// real command.

#[cfg(unix)]
mod gate {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::super::{ActPermit, brief};
    use crate::t3::actions::{
        REQUEST_OUTPUT_TIMEOUT, StartRequest, T3Actions, T3CliActions, ThreadState,
        request_output_args,
    };
    use crate::t3::cli::{self, ALLOWED_SUBCOMMANDS, Call, CallError, Subcommand};

    /// The id T3 Code gave the one real thread the formats were measured
    /// on: it has a colon in it.
    const THREAD: &str = "mcp:dead6979-2e01-4960-a073-a155825f2ebc";
    /// What `--wait --json` printed for that thread, byte for byte.
    const WAITED: &str = r#"{"threadId":"mcp:dead6979-2e01-4960-a073-a155825f2ebc","runId":"run:thread:mcp%3Adead6979-2e01-4960-a073-a155825f2ebc:ordinal:1","status":"completed","reply":"Submitted: `{\"ok\": true, \"note\": \"hello\"}`.","error":null,"output":{"ok":true,"note":"hello"}}"#;

    /// A script that appends its arguments to `args.txt`, keeps what it is
    /// sent on standard input in `stdin.txt`, and prints what the real
    /// command prints for each subcommand. A `send` that waits prints
    /// `waited.json` and exits with the status in `exit.txt` (0 when that
    /// is not there).
    fn stand_in(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("t3");
        let body = format!(
            r#"#!/bin/sh
echo "$*" >> '{dir}/args.txt'
case "$2" in
  start)
    cat > '{dir}/stdin.txt'
    echo '{{"threadId":"{THREAD}","projectId":"p_1","runId":"run_1"}}' ;;
  send)
    cat > '{dir}/stdin.txt'
    case "$*" in
      *--wait*)
        cat '{dir}/waited.json'
        exit "$(cat '{dir}/exit.txt' 2>/dev/null || echo 0)" ;;
      *)
        echo '{{"threadId":"{THREAD}","link":"t3://thread","messageId":"m_1","runId":"run_2","status":"starting","delivery":"started"}}' ;;
    esac ;;
  show)
    echo '{{"thread":{{"threadId":"{THREAD}","status":"running","latestRunId":"run_1","activeRunId":"run_1","pendingRequestCount":0}},"messages":[],"error":null}}' ;;
  list)
    echo '[]' ;;
esac
"#,
            dir = dir.display()
        );
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("waited.json"), WAITED).unwrap();
        script
    }

    /// What the stand-in answers a `send` that waits with.
    fn answers(dir: &Path, exit: i32, printed: &str) {
        std::fs::write(dir.join("waited.json"), printed).unwrap();
        std::fs::write(dir.join("exit.txt"), exit.to_string()).unwrap();
    }

    fn ran(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("args.txt"))
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    fn call(subcommand: Subcommand, args: &[&str], stdin: Option<&'static str>) -> Call<'static> {
        Call {
            subcommand,
            args: args.iter().map(Into::into).collect(),
            stdin,
            timeout: Duration::from_secs(20),
        }
    }

    #[test]
    fn should_allow_exactly_four_subcommands_and_know_which_two_act() {
        let listed: Vec<(String, bool)> = ALLOWED_SUBCOMMANDS
            .iter()
            .map(|sub| (sub.words().join(" "), sub.acts()))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("thread list".to_owned(), false),
                ("thread show".to_owned(), false),
                ("thread start".to_owned(), true),
                ("thread send".to_owned(), true),
            ]
        );
    }

    #[tokio::test]
    async fn should_refuse_to_act_without_a_permit_and_start_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let script = stand_in(dir.path());
        for acting in [Subcommand::ThreadStart, Subcommand::ThreadSend] {
            let refused = cli::run(&script, call(acting, &["x", "-"], Some("hello")), None)
                .await
                .unwrap_err();
            assert!(matches!(refused, CallError::NotPermitted(_)), "{refused:?}");
            assert!(
                refused
                    .to_string()
                    .contains("This computer carries out decisions")
            );
        }
        // The call that asks a thread to hand its report in again is a
        // `thread send` like any other: refused, argument for argument.
        let refused = cli::run(
            &script,
            Call {
                subcommand: Subcommand::ThreadSend,
                args: request_output_args(THREAD, &dir.path().join("grading.schema.json")),
                stdin: Some(brief::HAND_IN_AGAIN),
                timeout: REQUEST_OUTPUT_TIMEOUT,
            },
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(refused, CallError::NotPermitted("thread send".to_owned()));
        // The command was never started: it noted nothing.
        assert!(ran(dir.path()).is_empty());
        assert!(!dir.path().join("stdin.txt").exists());

        // Reading needs no permit.
        let listed = cli::run(
            &script,
            call(Subcommand::ThreadList, &["--json"], None),
            None,
        )
        .await
        .unwrap();
        assert_eq!(listed.trim(), "[]");
        cli::run(
            &script,
            call(Subcommand::ThreadShow, &["thr_1", "--json"], None),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            ran(dir.path()),
            vec!["thread list --json", "thread show thr_1 --json"]
        );
    }

    #[tokio::test]
    async fn should_act_with_a_permit_and_send_the_message_on_standard_input() {
        let dir = tempfile::tempdir().unwrap();
        let t3 = T3CliActions::at(stand_in(dir.path()));
        let permit = ActPermit::for_tests();

        let thread = t3
            .start_thread(
                &permit,
                StartRequest {
                    project: "/src/platform".into(),
                    title: "Grade D-12: Which host?".into(),
                    provider: "claudeAgent".into(),
                    model: "claude-fable-5-2".into(),
                    effort: "xhigh".into(),
                    worktree: "origin/v5.1-dev".into(),
                    output_schema: Some(PathBuf::from("/cache/grading.schema.json")),
                    message: "The brief, which is long\nand has lines.".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(thread, THREAD);
        assert_eq!(
            ran(dir.path()),
            vec![
                "thread start /src/platform - --title Grade D-12: Which host? --provider claudeAgent --model claude-fable-5-2 --option effort=xhigh --worktree origin/v5.1-dev --output-schema /cache/grading.schema.json --json"
            ]
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("stdin.txt")).unwrap(),
            "The brief, which is long\nand has lines."
        );

        t3.send_message(&permit, THREAD, "The answer is B.")
            .await
            .unwrap();
        assert_eq!(ran(dir.path())[1], format!("thread send {THREAD} - --json"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("stdin.txt")).unwrap(),
            "The answer is B."
        );

        assert_eq!(t3.thread_state(THREAD).await.unwrap(), ThreadState::Running);
        assert_eq!(
            ran(dir.path())[2],
            format!("thread show {THREAD} --json --messages 4")
        );

        // What could be read as a flag never reaches the command line.
        let refused = t3.send_message(&permit, "--help", "x").await.unwrap_err();
        assert!(!refused.may_have_happened);
        assert!(t3.thread_state("-x").await.is_err());
        assert_eq!(ran(dir.path()).len(), 3);
    }

    #[tokio::test]
    async fn should_ask_a_thread_for_its_data_and_wait_for_what_it_hands_in() {
        let dir = tempfile::tempdir().unwrap();
        let t3 = T3CliActions::at(stand_in(dir.path()));
        let permit = ActPermit::for_tests();
        let schema = dir.path().join("grading.schema.json");
        let ask = || {
            t3.request_output(
                &permit,
                THREAD,
                &schema,
                brief::HAND_IN_AGAIN,
                Duration::from_secs(20),
            )
        };

        // The measured answer: the data is `output`, not the reply.
        assert_eq!(ask().await, Ok(json!({"ok": true, "note": "hello"})));
        assert_eq!(
            ran(dir.path()),
            vec![format!(
                "thread send {THREAD} - --output-schema {} --wait --json",
                schema.display()
            )]
        );
        // The message went on standard input, never on the command line.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("stdin.txt")).unwrap(),
            brief::HAND_IN_AGAIN
        );

        // The run failed: exit status 1, with T3 Code's reason.
        answers(
            dir.path(),
            1,
            r#"{"threadId":"t","runId":"r","status":"failed","reply":null,"error":"The provider gave up.","output":null}"#,
        );
        let failed = ask().await.unwrap_err();
        assert_eq!(
            failed.message,
            "The thread's run failed: The provider gave up."
        );
        assert!(failed.may_have_happened);

        // The thread stopped to ask something: exit status 2.
        answers(
            dir.path(),
            2,
            r#"{"threadId":"t","runId":"r","status":"waiting","reply":null,"error":null,"output":null}"#,
        );
        let waits = ask().await.unwrap_err();
        assert_eq!(
            waits.message,
            "The thread is waiting for an answer, so it handed nothing in."
        );
        assert!(waits.may_have_happened);

        // The command itself failed and printed nothing: its own words.
        answers(dir.path(), 1, "");
        let broken = ask().await.unwrap_err();
        assert!(
            broken
                .message
                .starts_with("T3 Code could not have the thread hand in its data:"),
            "{}",
            broken.message
        );

        // What could be read as a flag never reaches the command line, and
        // nothing is sent without a message.
        let before = ran(dir.path()).len();
        for (thread, schema, text) in [
            ("--help", schema.as_path(), "x"),
            (THREAD, Path::new("--wait"), "x"),
            (THREAD, schema.as_path(), " \n"),
        ] {
            let refused = t3
                .request_output(&permit, thread, schema, text, Duration::from_secs(20))
                .await
                .unwrap_err();
            assert!(!refused.may_have_happened, "{}", refused.message);
        }
        assert_eq!(ran(dir.path()).len(), before);
    }

    #[tokio::test]
    async fn should_say_a_call_may_have_happened_when_the_command_gave_no_answer_in_time() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let slow = dir.path().join("t3");
        std::fs::write(&slow, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
        let permit = ActPermit::for_tests();
        // A thread that takes longer than the wait allows to hand its data
        // in: the message was sent, so the outcome is unclear.
        let unanswered = T3CliActions::at(slow.clone())
            .request_output(
                &permit,
                THREAD,
                &dir.path().join("grading.schema.json"),
                brief::HAND_IN_AGAIN,
                Duration::from_millis(300),
            )
            .await
            .unwrap_err();
        assert!(unanswered.may_have_happened);
        assert!(
            unanswered.message.contains("gave no answer within"),
            "{}",
            unanswered.message
        );
        let timed_out = cli::run(
            &slow,
            Call {
                subcommand: Subcommand::ThreadSend,
                args: vec!["thr_1".into(), "-".into()],
                stdin: Some("hello"),
                timeout: Duration::from_millis(300),
            },
            Some(&permit),
        )
        .await
        .unwrap_err();
        assert_eq!(timed_out, CallError::TimedOut(0));

        // A command that is not there did nothing, for certain.
        let missing = T3CliActions::at(dir.path().join("nowhere"));
        let failed = missing
            .send_message(&permit, "thr_1", "hello")
            .await
            .unwrap_err();
        assert!(!failed.may_have_happened);
        assert!(
            failed.message.contains("not installed"),
            "{}",
            failed.message
        );
    }
}
