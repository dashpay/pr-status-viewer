//! The runner: the part of the app that carries decisions out through T3
//! Code. Desktop only, and off by default.
//!
//! Nothing here runs unless the person has turned on "This computer
//! carries out decisions". With the switch on, one pass every twenty
//! seconds (never two at once):
//!
//! - follows the grading threads in flight and hands in what they return
//!   (`grading.rs`): the report in a finished thread's last message when
//!   it is one, else the report the thread hands in when asked, once, to
//!   hand it in again; and, when "Run the gradings asked for on this
//!   computer" is on, takes the grading jobs someone asked for, at most two
//!   at a time (a job exists only when someone asked: nothing is graded by
//!   itself);
//! - carries out the actions of answers the person confirmed (`actions.rs`):
//!   a message to a waiting thread, the answer to a question card (sent as
//!   a message), a prepared thread, a comment on GitHub;
//! - attaches the pull request of work it started to the decision;
//! - tells the threads a question of the viewer's names its answer, once
//!   it has one (`questions.rs`);
//! - follows the grouping run of the roadmap it holds and hands in its
//!   report; and, when "Group the roadmap on this computer" is on too,
//!   takes a grouping run when one is due and starts ONE thread for it
//!   (`grouping.rs`, with the brief in `grouping_brief.md`);
//! - follows the thread of each run of a roadmap job it holds ("What's
//!   left?" about an epic or a category, QA about an epic, a category or
//!   everything) and hands its report in; and, when the kind's switch
//!   ("Answer “What's left?” on this computer", "Run QA on this
//!   computer") is on too, takes the oldest run of that kind that waits
//!   for the person's computers and starts ONE thread for it
//!   (`roadmap_runs.rs`, with the briefs in `whats_left_brief.md` and
//!   `qa_brief.md`), and sends a QA thread ONE stop message when its
//!   person stopped the run;
//! - follows the thread drafting a meeting and hands its drafts in; and,
//!   when "Draft from meetings on this computer" is on too, starts ONE
//!   thread for the oldest meeting that waits (`meetings.rs`, with the
//!   brief in `meeting_brief.md`). The meeting text is kept on this
//!   computer only, in its own file (`meeting_queue.rs`), and deleted
//!   within a day whatever happens; a pass deletes what is due even with
//!   the switch off.
//!
//! Outside a pass it does five things when the person asks: it keeps a
//! meeting they pasted until it is drafted (`meetings.rs`), it sends
//! their follow-up question to the thread that graded a decision, it
//! starts one thread that prepares a question for a teammate as a decision
//! (`questions.rs`, with the brief in `question_brief.md`), it starts one
//! thread that works on an expectation of theirs ("Task an agent",
//! `expectations.rs`, with the brief in `expectation_brief.md`), and it
//! takes a grouping run of the roadmap at once ("Group now",
//! `grouping.rs`).
//!
//! This is the ONLY code in the app that acts in T3 Code. It does so
//! through the app's one gate, `t3::cli::run`, with an [`ActPermit`] it
//! makes right before each acting call from the settings as they are then.
//! Everything that acts is behind traits ([`T3Actions`], [`ProjectSource`],
//! the hub, `AppSide`) and is tested on fakes: a real thread is never
//! started, and a real message or comment never sent, from tests, examples
//! or scripts.
//!
//! Every step it takes is one plain line in the app log: which job, action,
//! decision and thread. Never a message, a prompt, a report or a token.

mod actions;
pub mod brief;
mod expectations;
mod follow;
mod google;
mod grading;
mod grouping;
pub mod meeting_queue;
mod meetings;
mod permit;
pub mod projects;
mod questions;
mod roadmap_runs;
pub mod state;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use decisions_client::Hub;
use decisions_core::Action;
use decisions_core::api::{AddCommentRequest, ApiError, ErrorCode};
use decisions_core::event::CommentKind;
use decisions_core::ids::{
    ActionId, DecisionId, ExpectationId, GroupingRunId, RoadmapRunId, ThreadId,
};
use decisions_core::limits::MAX_COMMENT_CHARS;
use decisions_core::roadmap::GroupingInput;
use decisions_core::roadmap::runs::RunInput;
use serde_json::Value;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

pub use meeting_queue::{QUEUE_FILE, QueueFile};
pub use permit::ActPermit;
pub use projects::{ProjectSource, T3Projects};
pub use state::{RunnerState, STATE_FILE, StateFile};

use super::service::{Decisions, api, invalid, refusal};
use super::source::{AppSide, Boxed, HubBuilder, OpenUrl, RunnerSide};
use super::types::{
    BringInMeetingRequest, ExpectationTaskingResponse, GoogleMeetStatus, GoogleReadingSettings,
    MeetingQueue, MeetingQueueEntry, PrepareQuestionRequest, TaskExpectationRequest,
};
use crate::model::RunnerConfig;
use crate::t3::actions::{ActFailure, T3Actions};

/// How often the runner looks for work.
pub const PASS_EVERY: Duration = Duration::from_secs(20);
/// How long it waits after being woken, so that a burst of changes is one
/// pass.
const WAKE_GAP: Duration = Duration::from_secs(2);
/// How many times in all an action, or a grading job, is tried before the
/// runner leaves it failed. An action is tried again after that only when
/// the person asks (Retry); a grading when a regrade is asked for.
pub const MAX_ATTEMPTS: u32 = 3;
/// The viewer's own open pull requests in one repository at which prepared
/// work waits: the review policy's five slots.
pub const PULL_REQUEST_SLOTS: usize = 5;
/// A grading is given up when its thread has not finished in this long.
pub const GRADING_GIVE_UP: TimeDelta = TimeDelta::hours(2);
/// A grading job's hold is renewed when less than this is left of it.
const RENEW_WHEN_LEFT: TimeDelta = TimeDelta::minutes(15);
/// An action that failed is not tried again sooner than this, so that
/// whatever was wrong (T3 Code not running, the network away) has a chance
/// to pass. A retry the person asks for runs at once.
pub const ACTION_RETRY_AFTER: TimeDelta = TimeDelta::minutes(5);
/// The same for a grading that failed: a new thread costs money.
pub const GRADING_RETRY_AFTER: TimeDelta = TimeDelta::minutes(10);

/// The time, for what the runner counts by day and by the hour.
pub trait RunnerClock: Send + Sync + 'static {
    fn now(&self) -> DateTime<Utc>;
    /// Today's date in this computer's time zone: the daily cap's day.
    fn today(&self) -> NaiveDate;
}

/// The computer's own clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl RunnerClock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn today(&self) -> NaiveDate {
        chrono::Local::now().date_naive()
    }
}

/// Where the runner keeps its files.
#[derive(Debug, Clone)]
pub struct RunnerPaths {
    /// The state file, in the app's data folder.
    pub state_file: PathBuf,
    /// The app's cache folder, for the grading schema.
    pub cache_dir: PathBuf,
    /// The file of the meetings on this computer, in the app's data
    /// folder. The one place a meeting's text is kept.
    pub meetings_file: PathBuf,
}

/// A thread that was asked to hand its report in again, and what came of
/// it. See `follow.rs`.
enum Resubmission {
    /// Asked. The task that waits for the answer.
    Waiting(JoinHandle<Result<Value, ActFailure>>),
    /// The answer, kept until the job has ended: a report that could not
    /// be handed in (the register was away) is handed in on a later pass.
    Answered(Result<Value, ActFailure>),
}

/// The runner. Always held in an `Arc`.
pub struct Runner<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> {
    area: Arc<Decisions<A, B>>,
    t3: T,
    projects: P,
    clock: Arc<dyn RunnerClock>,
    file: StateFile,
    cache_dir: PathBuf,
    state: Mutex<RunnerState>,
    /// Why each action that waits is waiting, by action id. Rebuilt on
    /// every pass.
    queued: Mutex<HashMap<String, String>>,
    /// The threads asked to hand their report in again, by the id of the
    /// grading job or the grouping run, for as long as that is in flight.
    /// In memory only: a report is never written to the state file, which
    /// notes just that the thread was asked.
    resubmissions: Mutex<HashMap<String, Resubmission>>,
    /// What the thread of the grouping run this computer holds was given,
    /// to check its report against. In memory only: it holds titles, and
    /// the state file holds none. After a restart the register checks.
    grouping_input: Mutex<Option<(GroupingRunId, GroupingInput)>>,
    /// Held while a grouping run is being started or looked at, so that a
    /// pass and "Group now" never both start one.
    grouping_gate: tokio::sync::Mutex<()>,
    /// The meetings on this computer, as their file holds them.
    meetings: Mutex<meeting_queue::MeetingQueueFile>,
    meetings_file: QueueFile,
    /// Why each meeting that waits is waiting, by id. Rebuilt on every
    /// pass.
    meeting_waits: Mutex<HashMap<String, String>>,
    /// Held while a drafting thread is being started or looked at.
    meetings_gate: tokio::sync::Mutex<()>,
    /// What the thread of each roadmap run this computer holds was given,
    /// by run id, to check its report against. In memory only: it holds
    /// titles, and the state file holds none. After a restart the register
    /// checks.
    run_inputs: Mutex<HashMap<String, RunInput>>,
    /// When each roadmap run this computer holds was last read from the
    /// register, by run id, by this computer's clock. In memory only: after
    /// a restart each is read at once. A change of a run announced by the
    /// register removes its entry, so it is read on the next pass.
    run_reads: Mutex<HashMap<String, DateTime<Utc>>>,
    /// Held while roadmap runs are being taken or looked at.
    runs_gate: tokio::sync::Mutex<()>,
    /// Set when the person asked for a roadmap run on this computer: the
    /// next pass looks for it at once.
    runs_look_now: AtomicBool,
    /// The Google Meet client, once the app has given it one.
    google: Mutex<Option<Arc<dyn crate::google::GoogleMeet>>>,
    /// The team's Google OAuth client, as the team's service last handed
    /// it out. In memory only.
    team_google: Mutex<google::TeamGoogle>,
    /// Held while the team's service is asked for that client, so that two
    /// askings never overlap.
    team_google_gate: tokio::sync::Mutex<()>,
    wake: Notify,
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// The runner, with what the state file holds from the last run.
    pub fn new(
        area: Arc<Decisions<A, B>>,
        t3: T,
        projects: P,
        clock: Arc<dyn RunnerClock>,
        paths: RunnerPaths,
    ) -> Arc<Self> {
        let file = StateFile::new(paths.state_file);
        let mut state = file.load();
        state.prune(clock.now());
        let meetings_file = QueueFile::new(paths.meetings_file);
        let mut meetings = meetings_file.load();
        if meetings.prune(clock.now()) > 0
            && let Err(error) = meetings_file.save(&meetings)
        {
            log::warn!(
                "decisions runner: {} could not be written: {error}",
                meetings_file.path().display()
            );
        }
        Arc::new(Self {
            area,
            t3,
            projects,
            clock,
            file,
            cache_dir: paths.cache_dir,
            state: Mutex::new(state),
            queued: Mutex::new(HashMap::new()),
            resubmissions: Mutex::new(HashMap::new()),
            grouping_input: Mutex::new(None),
            grouping_gate: tokio::sync::Mutex::new(()),
            meetings: Mutex::new(meetings),
            meetings_file,
            meeting_waits: Mutex::new(HashMap::new()),
            meetings_gate: tokio::sync::Mutex::new(()),
            run_inputs: Mutex::new(HashMap::new()),
            run_reads: Mutex::new(HashMap::new()),
            runs_gate: tokio::sync::Mutex::new(()),
            runs_look_now: AtomicBool::new(false),
            google: Mutex::new(None),
            team_google: Mutex::new(google::TeamGoogle::default()),
            team_google_gate: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, RunnerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn queued(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.queued
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn resubmissions(&self) -> MutexGuard<'_, HashMap<String, Resubmission>> {
        self.resubmissions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn grouping_input(&self) -> MutexGuard<'_, Option<(GroupingRunId, GroupingInput)>> {
        self.grouping_input
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn run_inputs(&self) -> MutexGuard<'_, HashMap<String, RunInput>> {
        self.run_inputs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn run_reads(&self) -> MutexGuard<'_, HashMap<String, DateTime<Utc>>> {
        self.run_reads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Waits until every request to hand a report in again has its answer,
    /// as time would bring about. The next pass then picks the answers up.
    /// A request that never answers fails the test instead of hanging it.
    #[cfg(test)]
    async fn resubmissions_settled(&self) {
        for _ in 0..100_000 {
            let waiting = self
                .resubmissions()
                .values()
                .any(|held| matches!(held, Resubmission::Waiting(task) if !task.is_finished()));
            if !waiting {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("a request to hand a report in again never came back");
    }

    /// Changes the state and writes the file. A file that cannot be
    /// written is said in the log; the runner goes on with what it holds
    /// in memory.
    fn change<R>(&self, change: impl FnOnce(&mut RunnerState) -> R) -> R {
        let (result, snapshot) = {
            let mut state = self.state();
            let result = change(&mut state);
            (result, state.clone())
        };
        if let Err(error) = self.file.save(&snapshot) {
            log::warn!(
                "decisions runner: {} could not be written: {error}",
                self.file.path().display()
            );
        }
        result
    }

    fn settings(&self) -> RunnerConfig {
        self.area.app.settings().runner
    }

    /// The proof that the switch is on, from the settings as they are now.
    /// Asked for right before every acting call.
    fn permit(&self) -> Option<ActPermit> {
        ActPermit::when_enabled(&self.settings())
    }

    /// Runs for as long as the app does: a pass every [`PASS_EVERY`], and
    /// one soon after being woken. One pass at a time.
    pub async fn run(self: Arc<Self>) {
        loop {
            self.pass().await;
            tokio::select! {
                () = tokio::time::sleep(PASS_EVERY) => {}
                () = self.wake.notified() => tokio::time::sleep(WAKE_GAP).await,
            }
        }
    }

    /// One pass. Does nothing at all while the switch is off.
    ///
    /// A pass does its T3 Code calls one after the other, and each of them
    /// is short (a read gives up after 20 s, a start after three minutes).
    /// The one call that is not, asking a grading thread to hand its report
    /// in again, runs as a task of its own, which is why a pass needs the
    /// `Arc` (see `ask_again` in `grading.rs`).
    pub async fn pass(self: &Arc<Self>) {
        // A meeting's text is deleted on time whatever the switches say.
        self.forget_old_meetings();
        let settings = self.settings();
        if !settings.enabled {
            self.queued().clear();
            return;
        }
        // No hub before GitHub has said who the viewer is.
        let Ok(hub) = self.area.hub().await else {
            return;
        };
        self.follow_gradings(&hub).await;
        if settings.grade_new_decisions {
            self.start_gradings(&hub).await;
        }
        self.run_actions(&hub).await;
        self.attach_pull_requests(&hub).await;
        self.tell_answers(&hub).await;
        // A run in flight is followed to its end whatever the second
        // switch says now. A new one starts only while it is on.
        self.follow_grouping(&hub).await;
        if settings.group_roadmap {
            self.start_grouping_when_due(&hub).await;
        }
        // The same for meetings: the thread in flight is followed to its
        // end, and a new one starts only while the second switch is on.
        self.follow_meetings(&hub).await;
        if settings.draft_meetings {
            self.read_google(&settings).await;
            self.start_drafting_when_due(&hub).await;
        }
        // And for runs of roadmap jobs ("What's left?"): each run held is
        // followed to its end, and a new one is taken only while the
        // switch of its kind is on.
        self.roadmap_runs(&hub, &settings).await;
    }

    /// Sends the person's question to the thread that graded `decision`,
    /// with how to reply so that the reply lands on the decision, and puts
    /// the question itself on the decision's history, where the page shows
    /// it with the reply under it. The message goes first: a question that
    /// could not be sent is not recorded as asked.
    async fn follow_up(
        &self,
        hub: &Hub,
        decision: &DecisionId,
        text: &str,
    ) -> Result<(), ApiError> {
        if !self.settings().enabled {
            return Err(refusal(
                ErrorCode::NotAllowed,
                "Turn on \"This computer carries out decisions\" in the Decisions settings to ask the grader a follow-up.",
            ));
        }
        let held = hub.read(decision).await.map_err(api)?.decision.decision;
        let Some(grading) = held.grading else {
            return Err(refusal(
                ErrorCode::InvalidTransition,
                "There is no grading to ask about yet.",
            ));
        };
        let length = text.chars().count();
        if length > MAX_COMMENT_CHARS {
            return Err(invalid(
                "text",
                format!(
                    "The question is {length} characters long; the most is {MAX_COMMENT_CHARS}."
                ),
            ));
        }
        let Some(permit) = self.permit() else {
            return Err(refusal(
                ErrorCode::NotAllowed,
                "\"This computer carries out decisions\" was turned off.",
            ));
        };
        let message = follow_up_message(decision, text);
        self.t3
            .send_message(&permit, grading.thread.as_str(), &message)
            .await
            .map_err(|failure| refusal(ErrorCode::Unavailable, failure.message))?;
        log::info!(
            "decisions runner: sent a follow-up question about {decision} to thread {}",
            grading.thread
        );
        hub.comment(
            decision,
            AddCommentRequest {
                kind: CommentKind::Question,
                text: text.to_owned(),
            },
        )
        .await
        .map_err(|error| {
            let error = api(error);
            refusal(
                error.code,
                format!(
                    "The question was sent to the grader, but it could not be put on the decision: {}",
                    error.message
                ),
            )
        })?;
        Ok(())
    }
}

/// How long a reply the grader is asked for: under the register's limit
/// for a comment, with room to spare for a count that is a little off.
const REPLY_CHARS: usize = 3_500;

/// The person's question, and how the grader is to reply to it.
pub(crate) fn follow_up_message(decision: &DecisionId, question: &str) -> String {
    format!(
        "{}\n\nThis is a question from the person who has to take decision {decision}, which you graded. They want to work the answer out themselves, so help them think: say what you know, what you checked and what you are not sure of, and do not just repeat your pick. Stay read-only, as before. Reply in plain words, in at most {REPLY_CHARS} characters, by running `decide comment {decision} --reply -` with your reply on standard input. It shows under the question on the decision. That reply is the one thing you may write. Do not change the decision or your grading.",
        question.trim()
    )
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> RunnerSide for Runner<A, B, T, P> {
    fn queued_reason(&self, action: &ActionId) -> Option<String> {
        self.queued().get(action.as_str()).cloned()
    }

    fn retry(&self, failed: &[Action]) {
        if failed.is_empty() {
            return;
        }
        let now = self.clock.now();
        self.change(|state| {
            for action in failed {
                let note = state
                    .actions
                    .entry(action.id.as_str().to_owned())
                    .or_default();
                note.forgiven = action.attempts;
                note.stopped = false;
                note.at = Some(now);
            }
        });
        log::info!(
            "decisions runner: the person asked for {} failed action(s) of {} to be tried again",
            failed.len(),
            failed[0].decision
        );
    }

    fn wake(&self) {
        self.wake.notify_one();
    }

    fn look_for_roadmap_runs(&self) {
        self.look_for_runs_now();
    }

    fn roadmap_run_changed(&self, run: &RoadmapRunId) {
        Runner::roadmap_run_changed(self, run);
    }

    fn ask_follow_up<'a>(
        &'a self,
        hub: &'a Hub,
        decision: &'a DecisionId,
        text: &'a str,
    ) -> Boxed<'a, Result<(), ApiError>> {
        Box::pin(self.follow_up(hub, decision, text))
    }

    fn prepare_question<'a>(
        &'a self,
        hub: &'a Hub,
        request: &'a PrepareQuestionRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>> {
        Box::pin(self.prepare(hub, request))
    }

    fn expectation_tasking<'a>(
        &'a self,
        id: &'a ExpectationId,
    ) -> Boxed<'a, ExpectationTaskingResponse> {
        Box::pin(self.tasking(id))
    }

    fn task_expectation<'a>(
        &'a self,
        hub: &'a Hub,
        request: &'a TaskExpectationRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>> {
        Box::pin(self.task(hub, request))
    }

    fn group_roadmap_now<'a>(&'a self, hub: &'a Hub) -> Boxed<'a, Result<(), ApiError>> {
        Box::pin(self.group_now(hub))
    }

    fn bring_in_meeting(
        &self,
        request: &BringInMeetingRequest,
    ) -> Result<MeetingQueueEntry, ApiError> {
        self.bring_in(request)
    }

    fn meeting_queue(&self) -> MeetingQueue {
        self.queue()
    }

    fn forget_meeting(&self, id: &str) -> Result<(), ApiError> {
        self.forget(id)
    }

    fn draft_meeting(&self, id: &str) -> Result<MeetingQueueEntry, ApiError> {
        self.approve(id)
    }

    fn google_status(&self) -> GoogleMeetStatus {
        Runner::google_status(self)
    }

    fn refresh_google<'a>(&'a self) -> Boxed<'a, ()> {
        Box::pin(Runner::refresh_google(self))
    }

    fn google_sign_in<'a>(
        &'a self,
        open: OpenUrl,
    ) -> Boxed<'a, Result<GoogleMeetStatus, ApiError>> {
        Box::pin(Runner::google_sign_in(self, open))
    }

    fn google_sign_out<'a>(&'a self) -> Boxed<'a, Result<GoogleMeetStatus, ApiError>> {
        Box::pin(Runner::google_sign_out(self))
    }

    fn set_google_reading(
        &self,
        settings: &GoogleReadingSettings,
    ) -> Result<GoogleMeetStatus, ApiError> {
        self.set_reading(settings)
    }
}
