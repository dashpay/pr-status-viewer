//! What the tests of the Decisions area stand on: a stand-in for the rest
//! of the app, the real decisions service run in process (never a real
//! one), a keychain in memory and a recorder of events.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use decisions_client::fixtures::{filing_for, key};
use decisions_client::testing::{TEST_ADDRESS, TestService};
use decisions_client::{
    ClientError, Hub, HubSetup, LocalRegister, Outbox, Service, ServiceAddress,
};
use decisions_core::api::{
    DecisionView, DeviceKind, DeviceToken, Empty, FileDecisionRequest, MeResponse, RegradeRequest,
};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{DecisionId, StoreKind};
use decisions_core::port;
use serde_json::{Value, json};

use super::service::{Decisions, token_account};
use super::source::{AppSide, DecisionsEvents, HubBuilder};
use super::types::DecisionsChange;
use crate::error::{AppError, AppResult};
use crate::github::decisions::{GhPrLife, GhPrObserved, GhRef};
use crate::github::roadmap::{GhCandidate, GhCandidates, GhEpicIssue, GhEpicIssues, GhItemState};
use crate::model::{
    DecisionsSettings, FeedHealth, ProjectSnapshot, PullRequest, Snapshot, SourceHealth, T3Thread,
    T3ThreadState, Viewer,
};
use crate::secrets::{FakeKeychain, SecretStore};
use crate::t3::actions::ActFailure;
use crate::t3::cli::ActPermit;
use crate::t3::remote::act::{RemoteProjects, RemoteStart};

/// The viewer of every test.
pub const VIEWER: &str = "sam";
/// The address the stand-in service is "at".
pub const ADDRESS: &str = TEST_ADDRESS;

/// How a comment on GitHub fails, when a test says it does.
#[derive(Debug, Clone, Copy)]
pub enum CommentFails {
    /// GitHub clearly refused: nothing was posted.
    NotFound,
    /// No clear answer: it may have been posted.
    Network,
}

/// What GitHub knows of pull requests, by lower-cased repository and
/// number: the state and the head commit.
pub type PrStates = HashMap<(String, u64), (GhPrLife, Option<String>)>;

/// The rest of the app, as the area sees it.
#[derive(Default)]
pub struct FakeApp {
    pub snapshot: Mutex<Option<Snapshot>>,
    pub settings: Mutex<DecisionsSettings>,
    /// The config file cannot be written.
    pub save_fails: AtomicBool,
    /// What GitHub knows of pull requests asked about by themselves.
    pub pr_states: Mutex<PrStates>,
    pub state_queries: Mutex<Vec<Vec<GhRef>>>,
    /// GitHub cannot be read.
    pub github_fails: AtomicBool,
    /// The epic issues GitHub has, by lower-cased repository.
    pub epic_issues: Mutex<HashMap<String, Vec<GhEpicIssue>>>,
    /// Every read of a project's epic issues: the repository asked for.
    pub epic_queries: Mutex<Vec<String>>,
    /// Where GitHub says issues and pull requests stand, by (lower-cased
    /// repository, number).
    pub item_states: Mutex<HashMap<(String, u64), GhItemState>>,
    /// Every read of where items stand: what it asked about, one query
    /// each.
    pub item_queries: Mutex<Vec<Vec<GhRef>>>,
    /// The open issues and pull requests GitHub has, by lower-cased
    /// repository.
    pub candidates: Mutex<HashMap<String, GhCandidates>>,
    /// Every read of a project's open issues and pull requests: the
    /// repository asked for.
    pub candidate_queries: Mutex<Vec<String>>,
    /// Called while the open issues and pull requests are being read, to
    /// change the world under the read.
    pub during_candidates: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// Every comment posted: (repository, number, body).
    pub comments: Mutex<Vec<(String, u64, String)>>,
    pub comment_fails: Mutex<Option<CommentFails>>,
    /// The T3 Code on another computer, as far as starting a thread there
    /// goes. `None`: none is set up, or its sign-in only reads.
    pub remote: Mutex<Option<RemoteProjects>>,
    /// Every thread started on the other computer.
    pub remote_starts: Mutex<Vec<RemoteStart>>,
    /// What the next start there fails with.
    pub remote_start_fails: Mutex<Option<ActFailure>>,
}

impl FakeApp {
    pub fn set_snapshot(&self, snapshot: Snapshot) {
        *self.snapshot.lock().unwrap() = Some(snapshot);
    }

    pub fn state_queries(&self) -> Vec<Vec<GhRef>> {
        self.state_queries.lock().unwrap().clone()
    }

    pub fn comments(&self) -> Vec<(String, u64, String)> {
        self.comments.lock().unwrap().clone()
    }

    pub fn epic_queries(&self) -> Vec<String> {
        self.epic_queries.lock().unwrap().clone()
    }

    pub fn candidate_queries(&self) -> Vec<String> {
        self.candidate_queries.lock().unwrap().clone()
    }

    /// Says which open issues and pull requests GitHub has for `repo`.
    pub fn set_candidates(&self, repo: &str, candidates: GhCandidates) {
        self.candidates
            .lock()
            .unwrap()
            .insert(repo.to_ascii_lowercase(), candidates);
    }

    /// Says which epic issues GitHub has for `repo`.
    pub fn set_epic_issues(&self, repo: &str, issues: Vec<GhEpicIssue>) {
        self.epic_issues
            .lock()
            .unwrap()
            .insert(repo.to_ascii_lowercase(), issues);
    }
}

impl AppSide for FakeApp {
    fn snapshot(&self) -> Option<Snapshot> {
        self.snapshot.lock().unwrap().clone()
    }

    fn settings(&self) -> DecisionsSettings {
        self.settings.lock().unwrap().clone()
    }

    fn change_settings(
        &self,
        change: &mut dyn FnMut(&mut DecisionsSettings),
    ) -> AppResult<DecisionsSettings> {
        if self.save_fails.load(Ordering::SeqCst) {
            return Err(AppError::Config(
                "config.json is not valid JSON. Nothing was saved.".into(),
            ));
        }
        let mut held = self.settings.lock().unwrap();
        change(&mut held);
        Ok(held.clone())
    }

    async fn pull_request_states(&self, prs: &[GhRef]) -> AppResult<Vec<GhPrObserved>> {
        self.state_queries.lock().unwrap().push(prs.to_vec());
        if self.github_fails.load(Ordering::SeqCst) {
            return Err(AppError::Network("GitHub is away".into()));
        }
        let known = self.pr_states.lock().unwrap();
        Ok(prs
            .iter()
            .filter_map(|(repo, number)| {
                let (state, head) = known.get(&(repo.to_ascii_lowercase(), *number))?;
                Some(GhPrObserved {
                    repo: repo.clone(),
                    number: *number,
                    state: *state,
                    head_sha: head.clone(),
                })
            })
            .collect())
    }

    async fn epic_item_states(&self, items: &[GhRef]) -> AppResult<Vec<GhItemState>> {
        self.item_queries.lock().unwrap().push(items.to_vec());
        if self.github_fails.load(Ordering::SeqCst) {
            return Err(AppError::Network("GitHub is away".into()));
        }
        let known = self.item_states.lock().unwrap();
        Ok(items
            .iter()
            .filter_map(|(repo, number)| {
                let mut found = known.get(&(repo.to_ascii_lowercase(), *number))?.clone();
                found.repo = repo.clone();
                Some(found)
            })
            .collect())
    }

    async fn epic_issues(&self, repo: &str) -> AppResult<GhEpicIssues> {
        self.epic_queries.lock().unwrap().push(repo.to_owned());
        if self.github_fails.load(Ordering::SeqCst) {
            return Err(AppError::Network("GitHub is away".into()));
        }
        let issues = self
            .epic_issues
            .lock()
            .unwrap()
            .get(&repo.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default();
        Ok(GhEpicIssues {
            total: issues.len() as u64,
            issues,
        })
    }

    async fn roadmap_candidates(&self, repo: &str) -> AppResult<GhCandidates> {
        self.candidate_queries.lock().unwrap().push(repo.to_owned());
        if let Some(hook) = self.during_candidates.lock().unwrap().as_ref() {
            hook();
        }
        if self.github_fails.load(Ordering::SeqCst) {
            return Err(AppError::Network("GitHub is away".into()));
        }
        Ok(self
            .candidates
            .lock()
            .unwrap()
            .get(&repo.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default())
    }

    async fn comment(&self, repo: &str, number: u64, body: &str) -> AppResult<Option<String>> {
        match *self.comment_fails.lock().unwrap() {
            Some(CommentFails::NotFound) => {
                return Err(AppError::NotFound(format!(
                    "{repo}#{number} does not exist"
                )));
            }
            Some(CommentFails::Network) => {
                return Err(AppError::Network("the request timed out".into()));
            }
            None => {}
        }
        self.comments
            .lock()
            .unwrap()
            .push((repo.to_owned(), number, body.to_owned()));
        Ok(Some(format!(
            "https://github.com/{repo}/issues/{number}#issuecomment-1"
        )))
    }

    async fn t3_remote_projects(&self) -> Option<RemoteProjects> {
        self.remote.lock().unwrap().clone()
    }

    async fn t3_remote_start(
        &self,
        _permit: &ActPermit,
        start: RemoteStart,
    ) -> Result<String, ActFailure> {
        if let Some(failure) = self.remote_start_fails.lock().unwrap().clone() {
            return Err(failure);
        }
        let mut starts = self.remote_starts.lock().unwrap();
        starts.push(start);
        Ok(format!("thr_remote_{}", starts.len()))
    }
}

/// Builds hubs over the service run in process, with a register in memory
/// where the area asks for one. The register is the same one across
/// rebuilds, as the file on a real computer is.
pub struct FakeHubs {
    pub service: Arc<TestService>,
    pub local: Mutex<Option<LocalRegister>>,
    pub builds: AtomicUsize,
    /// Every setup a hub was built from: whether it had a token, and
    /// whether it had a register on this device.
    pub setups: Mutex<Vec<(bool, bool)>>,
}

impl FakeHubs {
    pub fn new(service: Arc<TestService>) -> Self {
        Self {
            service,
            local: Mutex::new(None),
            builds: AtomicUsize::new(0),
            setups: Mutex::new(Vec::new()),
        }
    }
}

impl HubBuilder for FakeHubs {
    async fn who_is(
        &self,
        address: &ServiceAddress,
        token: &DeviceToken,
    ) -> Result<MeResponse, ClientError> {
        assert_eq!(address.as_str(), ADDRESS, "a token went to another address");
        self.service
            .client(token)
            .call::<port::WhoAmI>(&(), &Empty {})
            .await
    }

    fn build(&self, setup: HubSetup) -> Result<Hub, String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        self.setups
            .lock()
            .unwrap()
            .push((setup.token.is_some(), setup.with_local));
        let service = match (setup.address, setup.token) {
            (None, _) => Service::NotSetUp,
            (Some(_), None) => Service::SignedOut,
            (Some(_), Some(token)) => Service::Ready(self.service.client(&token)),
        };
        let local = if setup.with_local {
            let mut held = self.local.lock().unwrap();
            if held.is_none() {
                *held = Some(
                    LocalRegister::in_memory(setup.login.clone(), setup.kind)
                        .map_err(|e| e.to_string())?,
                );
            }
            held.clone()
        } else {
            None
        };
        let outbox = Outbox::in_memory().map_err(|e| e.to_string())?;
        Ok(Hub::new(service, local, outbox, setup.login))
    }
}

/// Keeps every event the area emits, as the JSON the UI would receive.
#[derive(Default)]
pub struct Recorder {
    pub seen: Mutex<Vec<Value>>,
}

impl Recorder {
    pub fn all(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }

    /// The connection changes, as their `state`.
    pub fn connection_states(&self) -> Vec<String> {
        self.all()
            .iter()
            .filter(|event| event["subject"] == "connection")
            .filter_map(|event| event["connection"]["state"].as_str().map(str::to_owned))
            .collect()
    }

    /// The decisions changes were reported for, with how each changed.
    pub fn decision_changes(&self) -> Vec<(String, String)> {
        self.all()
            .iter()
            .filter(|event| event["subject"] == "decision")
            .filter_map(|event| {
                Some((
                    event["decision"].as_str()?.to_owned(),
                    event["change"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }
}

impl DecisionsEvents for Recorder {
    fn changed(&self, change: &DecisionsChange) {
        self.seen
            .lock()
            .unwrap()
            .push(serde_json::to_value(change).unwrap());
    }
}

/// An open pull request as the snapshot lists it.
pub fn pr(repo: &str, number: u64, author: &str) -> PullRequest {
    serde_json::from_value(json!({
        "id": format!("{repo}#{number}"),
        "repo": repo,
        "number": number,
        "title": format!("fix: number {number}"),
        "url": format!("https://github.com/{repo}/pull/{number}"),
        "author": author,
        "isDraft": false,
        "isMine": author.eq_ignore_ascii_case(VIEWER),
        "isFollowed": false,
        "additions": 1,
        "deletions": 1,
        "createdAt": "2026-12-01T00:00:00Z",
        "updatedAt": "2026-12-02T00:00:00Z",
        "headSha": "a".repeat(40),
        "ci": "passing",
        "humans": [],
        "bot": {"state": "none"},
        "findingCounts": {
            "blocking": {"total": 0, "agreed": 0, "notAgreed": 0, "coderabbit": 0},
            "suggestion": {"total": 0, "agreed": 0, "notAgreed": 0, "coderabbit": 0},
            "nitpick": {"total": 0, "agreed": 0, "notAgreed": 0, "coderabbit": 0}
        },
        "baseBranch": "v5.1-dev",
        "unresolvedThreads": 0,
        "merge": {"ready": false, "reason": null},
        "t3Threads": [],
        "needsMe": false
    }))
    .unwrap_or_else(|e| panic!("the test pull request does not fit the model: {e}"))
}

/// An open issue or pull request of a project, as the candidates read
/// gives it: written by someone who stands to the repository as
/// `association` says, and last changed `minutes_ago`.
pub fn candidate(number: u64, title: &str, association: &str, minutes_ago: i64) -> GhCandidate {
    GhCandidate {
        number,
        title: title.to_owned(),
        labels: Vec::new(),
        milestone: None,
        author_association: association.to_owned(),
        updated_at: Utc::now() - chrono::TimeDelta::minutes(minutes_ago),
    }
}

/// The same pull request tied to a T3 Code thread.
pub fn with_thread(mut pr: PullRequest, thread: &str) -> PullRequest {
    pr.t3_threads.push(T3Thread {
        thread_id: thread.to_owned(),
        title: "work".to_owned(),
        state: T3ThreadState::Working,
        last_active_at: None,
        watching: true,
        environment: None,
    });
    pr
}

/// A snapshot of a good sync: the viewer, and the pull requests grouped by
/// repository in the order given.
pub fn snapshot(viewer: Option<&str>, prs: Vec<PullRequest>) -> Snapshot {
    let mut projects: Vec<ProjectSnapshot> = Vec::new();
    for pr in prs {
        match projects.iter_mut().find(|p| p.repo == pr.repo) {
            Some(project) => project.prs.push(pr),
            None => projects.push(ProjectSnapshot {
                repo: pr.repo.clone(),
                open_count: 10,
                prs: vec![pr],
                error: None,
            }),
        }
    }
    Snapshot {
        generated_at: Utc::now(),
        viewer: viewer.map(|login| Viewer {
            login: login.to_owned(),
            avatar_url: None,
        }),
        t3_available: true,
        t3_remote: None,
        runners: None,
        sign_in_required: false,
        github_auth: None,
        projects,
        github: SourceHealth {
            ok: true,
            last_success_at: Some(Utc::now()),
            error: None,
        },
        feed: FeedHealth::default(),
    }
}

/// What a world starts with.
#[derive(Debug, Clone, Copy)]
pub struct Start {
    /// GitHub has said who the viewer is.
    pub viewer: bool,
    /// The service's address is in the config.
    pub address: bool,
    /// The viewer's own device token is in the keychain.
    pub token: bool,
    /// A desktop (a register on this device) or a phone.
    pub desktop: bool,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            viewer: true,
            address: true,
            token: true,
            desktop: true,
        }
    }
}

pub type TestArea = Decisions<FakeApp, FakeHubs>;

/// The area with everything around it faked.
pub struct World {
    pub service: Arc<TestService>,
    pub app: Arc<FakeApp>,
    pub keychain: Arc<FakeKeychain>,
    pub events: Arc<Recorder>,
    pub area: Arc<TestArea>,
    /// The viewer's device token, as the keychain holds it when signed in.
    pub token: String,
}

impl World {
    /// The viewer on their own desktop, signed in to the service.
    pub fn signed_in() -> Self {
        Self::start(Start::default())
    }

    pub fn start(start: Start) -> Self {
        // The first person on the service's list is its admin.
        let service = Arc::new(TestService::new(&[VIEWER, "ana"]));
        let app = Arc::new(FakeApp::default());
        if start.viewer {
            app.set_snapshot(snapshot(Some(VIEWER), Vec::new()));
        }
        if start.address {
            app.settings.lock().unwrap().address = Some(ADDRESS.to_owned());
        }
        let token = service
            .token(VIEWER, "this computer", DeviceKind::Person)
            .expose()
            .to_owned();
        let keychain = Arc::new(FakeKeychain::default());
        if start.token {
            let address = ServiceAddress::parse(ADDRESS).unwrap();
            keychain.set(&token_account(&address), &token).unwrap();
        }
        let events = Arc::new(Recorder::default());
        let area = Decisions::for_platform(
            Arc::clone(&app),
            Arc::clone(&keychain) as Arc<dyn SecretStore>,
            FakeHubs::new(Arc::clone(&service)),
            Arc::clone(&events) as Arc<dyn DecisionsEvents>,
            start.desktop,
        );
        Self {
            service,
            app,
            keychain,
            events,
            area,
            token,
        }
    }

    /// Files a decision through the area, as the new-decision form does.
    pub async fn file(&self, name: &str, filing: NewDecision) -> DecisionView {
        self.area
            .file(FileDecisionRequest {
                key: key(name),
                filing,
                thread: None,
                moved: None,
            })
            .await
            .unwrap_or_else(|e| panic!("{name} was not filed: {e:?}"))
            .decision
    }

    /// Files a decision and asks for its grading, as "Grade" on its page
    /// does: nothing else ever queues a grading job.
    pub async fn file_to_grade(&self, name: &str, filing: NewDecision) -> DecisionView {
        let filed = self.file(name, filing).await;
        self.area
            .request_regrade(filed.decision.id.clone(), RegradeRequest::default())
            .await
            .unwrap_or_else(|e| panic!("no grading of {name} was asked for: {e:?}"))
            .decision
    }

    /// Files a decision for the viewer and grades it. It waits for their
    /// answer from its filing; the grading gives it a grader's pick.
    pub async fn waiting(&self, name: &str, filing: NewDecision) -> DecisionView {
        let filed = self.file(name, filing).await;
        self.grade(&filed.decision.id)
    }

    /// Runs the waiting grading job of a decision by hand, with a valid
    /// report, in the register it lives in.
    pub fn grade(&self, id: &DecisionId) -> DecisionView {
        match id.store() {
            StoreKind::Service => self.service.grade(id, VIEWER, Utc::now()),
            StoreKind::Local => {
                let local = self.local();
                decisions_client::testing::grade(local.register(), id, VIEWER, Utc::now())
            }
        }
    }

    /// The register on this computer, once a hub was built.
    pub fn local(&self) -> LocalRegister {
        self.hubs_local().expect("no hub was built yet")
    }

    fn hubs_local(&self) -> Option<LocalRegister> {
        // The area owns the builder; the register is shared through it.
        self.area.test_local()
    }

    /// A plain team filing for the viewer to answer.
    pub fn filing() -> NewDecision {
        filing_for(VIEWER)
    }

    /// The keychain items, to check what was kept.
    pub fn kept(&self) -> HashMap<String, String> {
        self.keychain.items.lock().unwrap().clone()
    }
}

impl TestArea {
    /// The register in memory that the hubs of this area share.
    pub fn test_local(&self) -> Option<LocalRegister> {
        self.test_hubs().local.lock().unwrap().clone()
    }
}

/// Lets the tasks that follow the registers run: the change feed reads this
/// computer's register at once after a call, and the service's stream as
/// it arrives.
pub async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
}
