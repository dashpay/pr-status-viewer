//! The seams the Decisions area talks through, as `sync/source.rs` is for
//! the sync engine. The app plugs in the sync engine, the decisions client
//! over the real network and files, and Tauri's events; the tests plug in a
//! stand-in for the rest of the app, the real service run in process, and a
//! recorder.

use std::future::Future;
use std::pin::Pin;

use decisions_client::{
    ClientError, Hub, HubSetup, Outbox, Service, ServiceAddress, ServiceClient,
};
use decisions_core::Action;
use decisions_core::api::{ApiError, DeviceToken, Empty, MeResponse};
use decisions_core::ids::{ActionId, DecisionId, ExpectationId, RoadmapRunId, ThreadId};
use decisions_core::port;
use tauri::{AppHandle, Emitter};

use super::types::{
    BringInMeetingRequest, DecisionsChange, EVENT_DECISIONS_CHANGED, ExpectationTaskingResponse,
    GoogleMeetStatus, GoogleReadingSettings, MeetingQueue, MeetingQueueEntry,
    PrepareQuestionRequest, TaskExpectationRequest,
};
use crate::error::AppResult;
use crate::github::decisions::{GhPrObserved, GhRef};
use crate::github::roadmap::{GhCandidates, GhEpicIssues, GhItemState};
use crate::model::{DecisionsSettings, Snapshot};
use crate::sync::Engine;
use crate::sync::source::{
    ConfigBackend, EventSink, FeedSource, GitHubConnector, T3RemoteSource, T3Source,
};
use crate::t3::actions::ActFailure;
use crate::t3::cli::ActPermit;
use crate::t3::remote::act::{RemoteProjects, RemoteStart};

/// What the Decisions area needs of the rest of the app: the latest
/// snapshot (who the viewer is, the pull requests, the T3 threads tied to
/// them), its own part of the config, and GitHub through the app's client.
pub trait AppSide: Send + Sync + 'static {
    /// The latest snapshot, once there is one.
    fn snapshot(&self) -> Option<Snapshot>;
    /// What the area keeps in the config.
    fn settings(&self) -> DecisionsSettings;
    /// Changes what the area keeps in the config, and saves it.
    fn change_settings(
        &self,
        change: &mut dyn FnMut(&mut DecisionsSettings),
    ) -> AppResult<DecisionsSettings>;
    /// The state and head commit of pull requests the snapshot does not
    /// hold, in one small query. Read-only.
    fn pull_request_states(
        &self,
        prs: &[GhRef],
    ) -> impl Future<Output = AppResult<Vec<GhPrObserved>>> + Send;
    /// The issues of `repo` labelled as roadmap epics, open and closed, in
    /// one small query. Read-only.
    fn epic_issues(&self, repo: &str) -> impl Future<Output = AppResult<GhEpicIssues>> + Send;
    /// Where issues and pull requests that belong to epics stand, in ONE
    /// small query of at most `github::decisions::BATCH`. Read-only.
    fn epic_item_states(
        &self,
        items: &[GhRef],
    ) -> impl Future<Output = AppResult<Vec<GhItemState>>> + Send;
    /// The open issues and open pull requests of `repo`, in two small
    /// queries. Read-only. Only the runner calls it, right before it asks
    /// for a grouping run of the roadmap.
    fn roadmap_candidates(
        &self,
        repo: &str,
    ) -> impl Future<Output = AppResult<GhCandidates>> + Send;
    /// Posts a comment on an issue or pull request as the user, and answers
    /// with its address when GitHub gave one. Only the runner calls it.
    fn comment(
        &self,
        repo: &str,
        number: u64,
        body: &str,
    ) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// The projects of the T3 Code on another computer that a thread can
    /// be started in. `None` when no other computer is set up, or its
    /// sign-in only reads. Read-only.
    fn t3_remote_projects(&self) -> impl Future<Output = Option<RemoteProjects>> + Send;
    /// Starts one thread in the T3 Code on another computer and answers
    /// with its id. Only the runner calls it, with its permit.
    fn t3_remote_start(
        &self,
        permit: &ActPermit,
        start: RemoteStart,
    ) -> impl Future<Output = Result<String, ActFailure>> + Send;
}

impl<G, F, E, S, T, R> AppSide for Engine<G, F, E, S, T, R>
where
    G: GitHubConnector,
    F: FeedSource,
    E: EventSink,
    S: ConfigBackend,
    T: T3Source,
    R: T3RemoteSource,
{
    fn snapshot(&self) -> Option<Snapshot> {
        Engine::snapshot(self)
    }

    fn settings(&self) -> DecisionsSettings {
        self.decisions_settings()
    }

    fn change_settings(
        &self,
        change: &mut dyn FnMut(&mut DecisionsSettings),
    ) -> AppResult<DecisionsSettings> {
        self.update_decisions_settings(|settings| change(settings))
    }

    async fn pull_request_states(&self, prs: &[GhRef]) -> AppResult<Vec<GhPrObserved>> {
        Engine::pull_request_states(self, prs).await
    }

    async fn epic_issues(&self, repo: &str) -> AppResult<GhEpicIssues> {
        Engine::epic_issues(self, repo).await
    }

    async fn epic_item_states(&self, items: &[GhRef]) -> AppResult<Vec<GhItemState>> {
        Engine::epic_item_states(self, items).await
    }

    async fn roadmap_candidates(&self, repo: &str) -> AppResult<GhCandidates> {
        Engine::roadmap_candidates(self, repo).await
    }

    async fn comment(&self, repo: &str, number: u64, body: &str) -> AppResult<Option<String>> {
        self.comment_as_user(repo, number, body).await
    }

    async fn t3_remote_projects(&self) -> Option<RemoteProjects> {
        Engine::t3_remote_projects(self).await
    }

    async fn t3_remote_start(
        &self,
        permit: &ActPermit,
        start: RemoteStart,
    ) -> Result<String, ActFailure> {
        Engine::t3_remote_start(self, permit, start).await
    }
}

/// Makes the hub, and asks the service who a token belongs to before the
/// token is kept.
pub trait HubBuilder: Send + Sync + 'static {
    /// Who the service at `address` knows `token` as. Nothing is kept.
    fn who_is(
        &self,
        address: &ServiceAddress,
        token: &DeviceToken,
    ) -> impl Future<Output = Result<MeResponse, ClientError>> + Send;
    /// The hub for `setup`. Blocking when it opens files: call it off the
    /// async threads.
    fn build(&self, setup: HubSetup) -> Result<Hub, String>;
}

/// The hub over the real network and, on a desktop, the files in the
/// decisions folder of the app's config folder, which the `decide` tool
/// shares.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealHubs;

impl HubBuilder for RealHubs {
    async fn who_is(
        &self,
        address: &ServiceAddress,
        token: &DeviceToken,
    ) -> Result<MeResponse, ClientError> {
        ServiceClient::new(address.clone(), token.clone())?
            .call::<port::WhoAmI>(&(), &Empty {})
            .await
    }

    fn build(&self, setup: HubSetup) -> Result<Hub, String> {
        if setup.with_local {
            let dir = decisions_client::DataDir::for_this_user().map_err(|e| e.to_string())?;
            return Hub::open(&dir, setup).map_err(|e| e.to_string());
        }
        // A phone: no register of its own, and nothing is written to disk.
        // A filing the service cannot be reached for waits in memory.
        let service = match (setup.address, setup.token) {
            (None, _) => Service::NotSetUp,
            (Some(_), None) => Service::SignedOut,
            (Some(address), Some(token)) => {
                Service::Ready(ServiceClient::new(address, token).map_err(|e| e.to_string())?)
            }
        };
        let outbox = Outbox::in_memory().map_err(|e| e.to_string())?;
        Ok(Hub::new(service, None, outbox, setup.login))
    }
}

/// Where the area sends what the UI should see.
pub trait DecisionsEvents: Send + Sync + 'static {
    fn changed(&self, change: &DecisionsChange);
}

/// Emits `decisions-changed` to every webview of the app.
pub struct TauriDecisionsEvents(pub AppHandle);

impl DecisionsEvents for TauriDecisionsEvents {
    fn changed(&self, change: &DecisionsChange) {
        if let Err(e) = self.0.emit(EVENT_DECISIONS_CHANGED, change) {
            log::warn!("could not emit {EVENT_DECISIONS_CHANGED}: {e}");
        }
    }
}

/// A future a trait object hands out.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Opens a link in the person's browser. The same type as
/// `google::OpenBrowser`, named here because this seam is built for a
/// phone too.
pub type OpenUrl = Box<dyn FnOnce(&str) -> AppResult<()> + Send>;

/// What the commands ask of the runner, the part of the app that carries
/// decisions out through T3 Code. A phone has none.
pub trait RunnerSide: Send + Sync + 'static {
    /// Why the runner is holding `action` back, when it is.
    fn queued_reason(&self, action: &ActionId) -> Option<String>;
    /// The person asked again for these failed actions to run: forget that
    /// the runner gave up on them.
    fn retry(&self, failed: &[Action]);
    /// The runner's settings changed, or there may be new work: look now.
    fn wake(&self);
    /// Sends the person's question to the thread that graded `decision`.
    fn ask_follow_up<'a>(
        &'a self,
        hub: &'a Hub,
        decision: &'a DecisionId,
        text: &'a str,
    ) -> Boxed<'a, Result<(), ApiError>>;
    /// Starts one thread that prepares the person's question as a decision
    /// for whoever is asked. Answers with the thread.
    fn prepare_question<'a>(
        &'a self,
        hub: &'a Hub,
        request: &'a PrepareQuestionRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>>;
    /// What "Task an agent" has to offer for one expectation on this
    /// computer: T3 Code's projects, and the threads already started for
    /// it here. Reads only.
    fn expectation_tasking<'a>(
        &'a self,
        id: &'a ExpectationId,
    ) -> Boxed<'a, ExpectationTaskingResponse>;
    /// Starts one thread that works on an expectation of the viewer's, in
    /// the T3 Code project they chose. Answers with the thread.
    fn task_expectation<'a>(
        &'a self,
        hub: &'a Hub,
        request: &'a TaskExpectationRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>>;
    /// The person asked for a run of a roadmap job ("What's left?") on
    /// this computer: look for runs that wait at once, not within the
    /// minute. Nothing else.
    fn look_for_roadmap_runs(&self) {
        self.wake();
    }
    /// The register announced a change of the run of a roadmap job `run`:
    /// a run held here is read back on the next pass, to drop it once it
    /// no longer runs. Nothing else; the runner is woken beside it.
    fn roadmap_run_changed(&self, _run: &RoadmapRunId) {}
    /// The person pressed "Group now": takes a grouping run of the
    /// roadmap at once and starts its one thread. `Err` says in one
    /// sentence why no thread runs.
    fn group_roadmap_now<'a>(&'a self, hub: &'a Hub) -> Boxed<'a, Result<(), ApiError>>;
    /// Keeps a meeting the person pasted on this computer until a thread
    /// has drafted it. Refused unless both switches are on.
    fn bring_in_meeting(
        &self,
        request: &BringInMeetingRequest,
    ) -> Result<MeetingQueueEntry, ApiError>;
    /// The meetings on this computer, without their text.
    fn meeting_queue(&self) -> MeetingQueue;
    /// Deletes a meeting from this computer now.
    fn forget_meeting(&self, id: &str) -> Result<(), ApiError>;
    /// The person pressed "Draft it" on a meeting read from Google Meet.
    fn draft_meeting(&self, id: &str) -> Result<MeetingQueueEntry, ApiError>;
    /// What Settings shows of Google Meet.
    fn google_status(&self) -> GoogleMeetStatus;
    /// Asks the team's service for the team's Google client when it was
    /// not asked lately, so that what Settings shows next is current. It
    /// never fails: a service that is away changes nothing.
    fn refresh_google<'a>(&'a self) -> Boxed<'a, ()>;
    /// Signs in to Google, opening its consent page with `open`.
    fn google_sign_in<'a>(&'a self, open: OpenUrl)
    -> Boxed<'a, Result<GoogleMeetStatus, ApiError>>;
    /// Signs out of Google.
    fn google_sign_out<'a>(&'a self) -> Boxed<'a, Result<GoogleMeetStatus, ApiError>>;
    /// Saves which meetings are read from Google.
    fn set_google_reading(
        &self,
        settings: &GoogleReadingSettings,
    ) -> Result<GoogleMeetStatus, ApiError>;
}
