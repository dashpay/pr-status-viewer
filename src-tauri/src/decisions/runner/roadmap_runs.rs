//! Runs of roadmap jobs, such as "What's left?": a person asked a question
//! of an epic or a category, the run waits in the team's register for a
//! computer of theirs, and this computer takes it, starts ONE thread for
//! it, and hands in the report the thread returns.
//!
//! It acts only while two switches are on: "This computer carries out
//! decisions" and the switch of the run's kind ("Answer “What's left?” on
//! this computer", `RunnerConfig::answer_whats_left`). Both are off by
//! default. A run in flight is followed to its end whatever the second
//! switch says now, as a grouping is; a thread is started, or asked to
//! hand its report in again, only while both are on.
//!
//! What differs between kinds is in one place, [`Kind`] and the functions
//! beside it: the switch, the model tier and effort, how long a thread is
//! given, the brief, the schema and the request to hand the report in
//! again. A new kind adds an arm to each; the rest is shared.
//!
//! The thread is an agent with a shell on this computer, and what it reads
//! was written by other people. So:
//!
//! - It is given data only: core's input of the run, built by the register
//!   from its own records, as JSON in one fenced block of the brief
//!   (`whats_left_brief.md`), which calls it data. It may read the code in
//!   its worktree and GitHub through `gh`, read-only, and the brief
//!   forbids every write.
//! - It returns data only: one report, held to the kind's schema. The
//!   runner reads it as core's type and hands it to the register, which
//!   checks it against the input and keeps the answer. Nothing in a report
//!   is run, shown as markup or sent anywhere else.
//!
//! When a run is taken. On a pass, with both switches on and no run of
//! that kind held here, at most once a minute (and at once after the
//! person asked on this computer): one read of the runs that wait for this
//! person's computers, then, for the oldest this computer can answer, the
//! day's allowance of started threads, T3 Code's project of the run's
//! repository and the default branch of its clone, the claim, and ONE
//! start. A run whose repository has no T3 Code project here, or whose
//! clone gives no default branch, is not claimed: it waits for another
//! computer of the person's, and the next run is looked at. A claim
//! carries a key written to the state file before it is sent, so a claim
//! whose answer was lost is made again with it; until it has its answer,
//! that claim is the only one made, so its key is never replaced.
//!
//! A run held here is read back from the register every few minutes
//! ([`RUNS_CHECK_EVERY`]), at once when the register announces a change
//! of it, and before a run of its kind that waits is passed over: once the
//! register says it no longer runs (the person stopped it, it was given
//! up, or it ended elsewhere), it is dropped here and this computer is
//! free for the next one.
//!
//! A run is never left hanging, and never gets two threads: it is noted
//! in the state file before its thread is started, and that the thread is
//! being started is noted before T3 Code is asked. A run found with no
//! thread after a restart is failed. Its place in the day's allowance is
//! taken before T3 Code is asked, and given back only when the thread
//! certainly was not started.
//!
//! A run the person stopped gets nothing more from this computer: no
//! request to hand its report in again (the run is read first), and what
//! its thread hands in is refused by the register and dropped here.
//!
//! The thread is followed through `follow.rs`. The state file and the log
//! hold ids and counts only: no title, no report, no input.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use chrono::{DateTime, TimeDelta, Utc};
use decisions_client::{Hub, HubError, can_wait};
use decisions_core::api::{
    ApiError, ClaimRoadmapRunRequest, CompleteRoadmapRunRequest, ErrorCode, FailRoadmapRunRequest,
    ListRoadmapRunsQuery, RoadmapRunView,
};
use decisions_core::grading::GraderTier;
use decisions_core::ids::{IdempotencyKey, Repo, RoadmapRunId, ThreadId};
use decisions_core::roadmap::runs::{
    RunInput, RunKind, RunReport, RunStateKind, WhatsLeftReport, run_lease,
};
use serde_json::Value;

use super::follow::{
    Seen, Watch, asked_before_a_restart, could_not_ask, gave_none, hours_in_words,
    not_a_report_plain,
};
use super::projects::{ProjectSource, for_repo};
use super::state::{PendingRunClaim, RoadmapRunThread};
use super::{GRADING_GIVE_UP, Runner, brief};
use crate::config;
use crate::decisions::service::{refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::model::RunnerConfig;
use crate::t3::T3Project;
use crate::t3::actions::{StartRequest, T3Actions};

/// This computer does not ask the register for the runs that wait for it
/// more often than this, unless the person just asked on this computer.
pub const RUNS_ASK_EVERY: TimeDelta = TimeDelta::minutes(1);

/// A run held here whose thread is at work is read back from the register
/// at least this often, to drop it once it no longer runs there.
pub const RUNS_CHECK_EVERY: TimeDelta = TimeDelta::minutes(5);

/// What is particular to one kind of run.
pub(crate) struct Kind {
    /// What the thread does, for a sentence: `"What's left?"`.
    pub noun: &'static str,
    /// The grader tier whose model the thread runs (`config::grader`).
    pub tier: GraderTier,
    /// The effort the thread runs at.
    pub effort: &'static str,
    /// How long the thread is given before the run is given up.
    pub give_up: TimeDelta,
    /// The switch's words, for a sentence.
    pub switch: &'static str,
}

/// What is particular to `kind`. A new kind adds an arm here and in the
/// functions below.
pub(crate) fn kind_of(kind: RunKind) -> Kind {
    match kind {
        RunKind::WhatsLeft => Kind {
            noun: "\"What's left?\"",
            tier: GraderTier::Standard,
            effort: "high",
            give_up: GRADING_GIVE_UP,
            switch: "Answer “What's left?” on this computer",
        },
    }
}

/// True when the person turned on the switch of `kind`.
pub(crate) fn switch_on(kind: RunKind, settings: &RunnerConfig) -> bool {
    match kind {
        RunKind::WhatsLeft => settings.answer_whats_left,
    }
}

/// The schema the thread's report is held to, written to the cache folder.
fn schema_file(kind: RunKind, cache_dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    match kind {
        RunKind::WhatsLeft => brief::whats_left_schema_file(cache_dir),
    }
}

/// The fixed request to hand the report in again.
fn hand_in_again(kind: RunKind) -> &'static str {
    match kind {
        RunKind::WhatsLeft => brief::WHATS_LEFT_HAND_IN_AGAIN,
    }
}

/// The brief the thread is started with, from what the register gave.
fn render(input: &RunInput, base: &str) -> Result<String, String> {
    match input {
        RunInput::WhatsLeft(input) => brief::render_whats_left(input, base),
    }
}

/// The title of the thread: ids only.
fn title(run: &RoadmapRunView) -> String {
    match run.kind {
        RunKind::WhatsLeft => brief::whats_left_title(&run.scope),
    }
}

/// `value` read as a report of `kind`, when it is one.
fn read_report(kind: RunKind, value: Value) -> Option<RunReport> {
    match kind {
        RunKind::WhatsLeft => serde_json::from_value::<WhatsLeftReport>(value)
            .ok()
            .map(RunReport::WhatsLeft),
    }
}

/// A sentence for the one switch that is off, or `None` when both are on.
pub(crate) fn switch_off(kind: RunKind, settings: &RunnerConfig) -> Option<String> {
    if !settings.enabled {
        return Some(format!(
            "Turn on \"This computer carries out decisions\" in the Decisions settings to answer {} here.",
            kind_of(kind).noun
        ));
    }
    if !switch_on(kind, settings) {
        return Some(format!(
            "Turn on \"{}\" in the Decisions settings.",
            kind_of(kind).switch
        ));
    }
    None
}

/// A key for one claim of a run: random, and of this computer's own
/// making. `Err` is one plain sentence.
fn new_claim_key() -> Result<IdempotencyKey, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("A key for the claim could not be made: {error}."))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    IdempotencyKey::parse(&format!("roadmap-run-{hex}"))
        .map_err(|error| format!("A key for the claim could not be made: {error}."))
}

/// What came of handing a report in.
enum HandIn {
    /// The register kept it, or the run is no longer this computer's (it
    /// was stopped, or given up).
    Over,
    /// The register gave no answer, or could not answer right now: the
    /// next pass tries again.
    Later,
    /// The register's own check refused the report. What it said of it,
    /// without anything the report held.
    Refused(String),
}

fn refused_report(noun: &str, refused: &ApiError) -> String {
    match refused.problems.first() {
        Some(first) => format!(
            "The register did not accept the {noun} report: {} of its entries cannot be used, the first at {}.",
            refused.problems.len(),
            first.field
        ),
        None => format!("The register did not accept the {noun} report."),
    }
}

/// A run that waits and that this computer may take.
struct Waiting {
    run: RoadmapRunId,
    kind: RunKind,
    /// The repository its thread would run in, as the list of runs that
    /// wait said. `None` for a claim sent before with no answer: its
    /// answer says.
    repo: Option<Repo>,
    /// The key of a claim sent before with no answer, to send again.
    key: Option<IdempotencyKey>,
}

/// The T3 Code project of `repo` among `projects` and the branch its
/// thread starts from, the default branch of that clone. `Err` is why a
/// thread for a run in `repo` cannot be started on `computer`, as one
/// plain sentence.
async fn place_for<P: ProjectSource>(
    source: &P,
    projects: &[T3Project],
    repo: &Repo,
    computer: Option<&str>,
) -> Result<(T3Project, String), String> {
    let Some(project) = for_repo(projects, repo.as_str()) else {
        return Err(format!(
            "{} has no T3 Code project that is a clone of {repo}, so the thread could not be started there.",
            sentence_start(computer)
        ));
    };
    let Some(base) = source.default_ref(&project.root).await else {
        return Err(format!(
            "The default branch could not be read from the clone of {repo} at {}, so the thread has nothing to start from.",
            project.root.display()
        ));
    };
    Ok((project.clone(), base))
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// The person asked for a run on this computer: the next pass looks
    /// for it at once instead of within the minute.
    pub(super) fn look_for_runs_now(&self) {
        self.runs_look_now.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// One pass over runs of roadmap jobs: follows each run held here to
    /// its end, then takes a run that waits, for each kind whose switch is
    /// on and that holds none here.
    pub(super) async fn roadmap_runs(self: &Arc<Self>, hub: &Hub, settings: &RunnerConfig) {
        let Ok(_gate) = self.runs_gate.try_lock() else {
            return;
        };
        let held = self.state().roadmap_runs.held.clone();
        for run in &held {
            if self.follow_run(hub, run).await {
                self.forget_run(run);
            }
        }
        if RunKind::ALL.iter().any(|kind| switch_on(*kind, settings)) {
            self.take_waiting_runs(hub, settings).await;
        }
    }

    /// Drops everything kept of a run that has ended.
    fn forget_run(&self, run: &RoadmapRunThread) {
        self.forget_resubmission(run.run.as_str());
        self.run_inputs().remove(run.run.as_str());
        self.run_reads().remove(run.run.as_str());
        self.change(|state| {
            state.roadmap_runs.held.retain(|held| held.run != run.run);
        });
    }

    /// The thread of `run`, as it is followed.
    fn run_watch<'a>(run: &'a RoadmapRunThread, thread: &'a ThreadId) -> Watch<'a> {
        let kind = kind_of(run.kind);
        Watch {
            key: run.run.as_str(),
            thread,
            noun: kind.noun,
            what: format!("roadmap run {}", run.run),
            started_at: run.claimed_at,
            resubmission_asked_at: run.resubmission_asked_at,
            give_up: kind.give_up,
        }
    }

    /// One look at a run this computer holds. True when it has ended, or
    /// is no longer this computer's.
    async fn follow_run(self: &Arc<Self>, hub: &Hub, run: &RoadmapRunThread) -> bool {
        let now = self.clock.now();
        let noun = kind_of(run.kind).noun;
        if let Some(why) = &run.failing {
            // It failed here and the register has not heard. Once the
            // hold has run out the register gives the run up by itself.
            if now - run.claimed_at >= run_lease() {
                return true;
            }
            return self.fail_run(hub, run, why.clone()).await;
        }
        let Some(thread) = &run.thread else {
            let why = if run.starting {
                format!(
                    "PR Status was restarted while the {noun} thread was being started. A thread may run in T3 Code. Nothing it returns is used."
                )
            } else {
                format!("PR Status was restarted before the {noun} thread was started.")
            };
            log::info!(
                "decisions runner: roadmap run {} was found without a thread after a restart; it is failed, and no thread is started for it",
                run.run
            );
            return self.fail_run(hub, run, why).await;
        };
        let watch = Self::run_watch(run, thread);
        match self.look(&watch, now).await {
            // Its thread is at work: the register says whether the run
            // still runs, every few minutes and after a change of it.
            Seen::Running | Seen::Waiting => {
                self.ended_in_the_register(hub, run, now, RUNS_CHECK_EVERY)
                    .await
            }
            Seen::Failed(why) => self.fail_run(hub, run, why).await,
            Seen::HandedIn(Err(failure)) => {
                self.fail_run(hub, run, gave_none(noun, &failure)).await
            }
            Seen::HandedIn(Ok(output)) => match read_report(run.kind, output) {
                Some(report) => match self.hand_in_run(hub, run, thread, report).await {
                    HandIn::Over => true,
                    HandIn::Later => false,
                    HandIn::Refused(why) => self.fail_run(hub, run, why).await,
                },
                // Nothing of what it handed in goes into the failure.
                None => self.fail_run(hub, run, not_a_report_plain(noun)).await,
            },
            Seen::Finished(reply) => {
                let report = reply
                    .and_then(|found| read_report(run.kind, found))
                    .filter(|report| self.run_fits_its_input(run, report));
                let refused = match report {
                    Some(report) => match self.hand_in_run(hub, run, thread, report).await {
                        HandIn::Over => return true,
                        HandIn::Later => return false,
                        HandIn::Refused(why) => Some(why),
                    },
                    None => None,
                };
                if run.resubmission_asked_at.is_some() {
                    // Asked before: a thread is never asked twice.
                    let why = refused.unwrap_or_else(|| asked_before_a_restart(noun));
                    return self.fail_run(hub, run, why).await;
                }
                self.ask_the_run_thread_again(hub, run, &watch, now).await
            }
        }
    }

    /// A change of `run` was announced: the next look at it reads it from
    /// the register, whenever it was read last.
    pub(super) fn roadmap_run_changed(&self, run: &RoadmapRunId) {
        self.run_reads().remove(run.as_str());
    }

    /// True when the register, read again, says that `run` no longer
    /// runs: the person stopped it, it was given up, or it ended
    /// elsewhere. Then nothing more is done for it here, and what its
    /// thread hands in is dropped. It is read only when it was not read
    /// within `every`, or a change of it was announced since. A register
    /// that cannot say leaves the run as it is.
    async fn ended_in_the_register(
        &self,
        hub: &Hub,
        run: &RoadmapRunThread,
        now: DateTime<Utc>,
        every: TimeDelta,
    ) -> bool {
        let due = self
            .run_reads()
            .get(run.run.as_str())
            .is_none_or(|at| now - *at >= every);
        if !due {
            return false;
        }
        let read = match hub.roadmap_run(&run.run).await {
            Ok(read) => read.run,
            Err(error) => {
                log::debug!(
                    "decisions runner: roadmap run {} could not be read back: {error}",
                    run.run
                );
                return false;
            }
        };
        self.run_reads().insert(run.run.as_str().to_owned(), now);
        let state = read.state.kind();
        if state == RunStateKind::Running {
            return false;
        }
        log::info!(
            "decisions runner: roadmap run {} is {} in the register; it is dropped here, and nothing its thread hands in is used",
            run.run,
            state.label()
        );
        true
    }

    /// Before a run of `kind` that waits is passed over because this
    /// computer holds one of that kind: each held run of that kind whose
    /// thread is at work is read back (unless it was within the minute),
    /// and dropped when it no longer runs. True when none of that kind is
    /// held any more.
    async fn drop_ended_runs(&self, hub: &Hub, kind: RunKind, now: DateTime<Utc>) -> bool {
        let held: Vec<RoadmapRunThread> = self
            .state()
            .roadmap_runs
            .held
            .iter()
            .filter(|held| held.kind == kind && held.thread.is_some() && held.failing.is_none())
            .cloned()
            .collect();
        for run in &held {
            if self
                .ended_in_the_register(hub, run, now, RUNS_ASK_EVERY)
                .await
            {
                self.forget_run(run);
            }
        }
        !self.holds(kind)
    }

    /// True while this computer holds a run of `kind`.
    fn holds(&self, kind: RunKind) -> bool {
        self.state()
            .roadmap_runs
            .held
            .iter()
            .any(|held| held.kind == kind)
    }

    /// True unless the report can be seen here not to fit what the thread
    /// was given. After a restart the input is no longer held: the
    /// register, which keeps it, then says.
    fn run_fits_its_input(&self, run: &RoadmapRunThread, report: &RunReport) -> bool {
        match self.run_inputs().get(run.run.as_str()) {
            Some(input) => report.answer(input).is_ok(),
            None => true,
        }
    }

    /// Asks the finished thread, once, to hand its report in again. Only
    /// while both switches are on, and only while the run still runs: a
    /// run the person stopped is asked nothing and dropped. True when the
    /// run has ended here.
    async fn ask_the_run_thread_again(
        self: &Arc<Self>,
        hub: &Hub,
        run: &RoadmapRunThread,
        watch: &Watch<'_>,
        now: DateTime<Utc>,
    ) -> bool {
        let noun = kind_of(run.kind).noun;
        match hub.roadmap_run(&run.run).await {
            Ok(read) if read.run.state.kind() == RunStateKind::Running => {}
            Ok(_) => {
                log::info!(
                    "decisions runner: roadmap run {} is no longer running; its thread is not asked for its report again",
                    run.run
                );
                return true;
            }
            // The register cannot say just now: ask on a later pass.
            Err(error) if can_wait(&error) => return false,
            Err(_) => return true,
        }
        let schema = match schema_file(run.kind, &self.cache_dir) {
            Ok(schema) => schema,
            Err(why) => return self.fail_run(hub, run, could_not_ask(noun, &why)).await,
        };
        if let Some(off) = switch_off(run.kind, &self.settings()) {
            log::info!(
                "decisions runner: roadmap run {} is failed: a switch was turned off before its thread could be asked for the report again",
                run.run
            );
            return self
                .fail_run(
                    hub,
                    run,
                    format!("The thread could not be asked to hand its report in again. {off}"),
                )
                .await;
        }
        let id = run.run.clone();
        self.ask_again(watch, schema, hand_in_again(run.kind), move |state| {
            if let Some(held) = state
                .roadmap_runs
                .held
                .iter_mut()
                .find(|held| held.run == id)
            {
                held.resubmission_asked_at = Some(now);
            }
        });
        false
    }

    async fn hand_in_run(
        &self,
        hub: &Hub,
        run: &RoadmapRunThread,
        thread: &ThreadId,
        report: RunReport,
    ) -> HandIn {
        let request = CompleteRoadmapRunRequest {
            report,
            thread: thread.clone(),
            model: run.model.clone(),
        };
        match hub.complete_roadmap_run(&run.run, request).await {
            Ok(_) => {
                log::info!(
                    "decisions runner: handed in roadmap run {} from thread {thread}",
                    run.run
                );
                HandIn::Over
            }
            Err(error) if can_wait(&error) => {
                log::debug!(
                    "decisions runner: the report of roadmap run {} could not be handed in yet: {error}",
                    run.run
                );
                HandIn::Later
            }
            Err(HubError::Api(refused)) if refused.code == ErrorCode::InvalidInput => {
                log::info!(
                    "decisions runner: the register did not accept the report of roadmap run {}",
                    run.run
                );
                HandIn::Refused(refused_report(kind_of(run.kind).noun, &refused))
            }
            Err(HubError::Api(refused)) => {
                // Stopped, given up, or another computer's: dropped.
                log::info!(
                    "decisions runner: the report of roadmap run {} was not taken ({}); it is dropped",
                    run.run,
                    refused.code
                );
                HandIn::Over
            }
            Err(_) => HandIn::Later,
        }
    }

    /// Tells the register that the run failed. True when the run has
    /// ended: the register knows, or the run is no longer this
    /// computer's. When the register gives no answer, or cannot answer
    /// right now, the reason is kept and it is told on a later pass.
    async fn fail_run(&self, hub: &Hub, run: &RoadmapRunThread, why: String) -> bool {
        let request = FailRoadmapRunRequest {
            error: why.clone(),
            thread: run.thread.clone(),
        };
        match hub.fail_roadmap_run(&run.run, request).await {
            Ok(_) => {
                log::info!(
                    "decisions runner: reported roadmap run {} as failed",
                    run.run
                );
                true
            }
            Err(refused @ HubError::Api(_)) if !can_wait(&refused) => {
                log::info!(
                    "decisions runner: roadmap run {} is no longer this computer's ({})",
                    run.run,
                    refused.into_api_error().code
                );
                true
            }
            Err(_) => {
                self.change(|state| {
                    if let Some(held) = state
                        .roadmap_runs
                        .held
                        .iter_mut()
                        .find(|held| held.run == run.run)
                    {
                        held.failing = Some(why);
                    }
                });
                false
            }
        }
    }

    /// Fails a run whose thread never came to be followed, and forgets it
    /// once the register knows. Until then the reason stays in the state
    /// file, and a later pass tells the register.
    async fn end_run_failed(&self, hub: &Hub, run: &RoadmapRunThread, why: String) {
        self.change(|state| {
            if let Some(held) = state
                .roadmap_runs
                .held
                .iter_mut()
                .find(|held| held.run == run.run)
            {
                held.failing = Some(why.clone());
            }
        });
        if self.fail_run(hub, run, why).await {
            self.forget_run(run);
        }
    }

    /// Asks the register for the runs that wait for this person's
    /// computers, at most once a minute unless the person just asked here,
    /// and takes the oldest this computer can answer of each kind whose
    /// switch is on and that holds none here.
    ///
    /// A claim whose answer was lost is made again first, and alone: while
    /// it has no answer it may have gone through, so no other claim is
    /// made, and its key is never replaced, until it has one.
    async fn take_waiting_runs(&self, hub: &Hub, settings: &RunnerConfig) {
        let now = self.clock.now();
        let pending = self.state().roadmap_runs.claim.clone();
        let asked_now = self.runs_look_now.swap(false, Ordering::SeqCst);
        let asked_lately = self
            .state()
            .roadmap_runs
            .asked_at
            .is_some_and(|at| now - at < RUNS_ASK_EVERY);
        // A claim whose answer was lost is made again on the next look, not
        // on every pass: a minute is short enough for it.
        if asked_lately && !asked_now {
            return;
        }
        self.change(|state| state.roadmap_runs.asked_at = Some(now));

        if let Some(pending) = pending {
            let waiting = Waiting {
                run: pending.run.clone(),
                kind: pending.kind,
                repo: None,
                key: Some(pending.key),
            };
            if let Err(not) = self.take_run(hub, waiting).await {
                log::info!(
                    "decisions runner: the claim of roadmap run {} was not settled ({})",
                    pending.run,
                    not.why.code
                );
            }
            return;
        }

        let listed = match hub
            .roadmap_runs(ListRoadmapRunsQuery {
                waiting: true,
                ..ListRoadmapRunsQuery::default()
            })
            .await
        {
            Ok(listed) => listed.scopes,
            Err(error) => {
                log::debug!("decisions runner: the runs that wait could not be read: {error}");
                return;
            }
        };
        for scope in listed {
            let run = scope.latest;
            if !switch_on(run.kind, settings) {
                continue;
            }
            if self.holds(run.kind) && !self.drop_ended_runs(hub, run.kind, now).await {
                continue;
            }
            let waiting = Waiting {
                run: run.id.clone(),
                kind: run.kind,
                repo: Some(run.repo),
                key: None,
            };
            let Err(not) = self.take_run(hub, waiting).await else {
                continue;
            };
            log::info!(
                "decisions runner: roadmap run {} was not taken ({})",
                run.id,
                not.why.code
            );
            // A claim with no answer is settled before anything else is
            // claimed. And when nothing can be taken here now (a switch,
            // the day's allowance, T3 Code), or a run was taken and got no
            // thread, the pass looks no further.
            if !not.only_this || self.state().roadmap_runs.claim.is_some() {
                break;
            }
        }
    }

    /// T3 Code's projects on this computer. `Err` is why none can be
    /// read, as one plain sentence.
    async fn t3_projects(&self) -> Result<Vec<T3Project>, ApiError> {
        match self.projects.projects().await {
            Ok(Some(projects)) => Ok(projects),
            Ok(None) => Err(refusal(
                ErrorCode::Unavailable,
                "T3 Code is not installed on this computer, so no thread can be started here.",
            )),
            Err(error) => Err(refusal(
                ErrorCode::Unavailable,
                format!(
                    "T3 Code's projects could not be read: {}",
                    sentence(&error.to_string())
                ),
            )),
        }
    }

    /// Takes one run and starts its thread. `Err` is why no thread runs.
    ///
    /// A new claim is made only when a thread could start for the run
    /// here: both switches, the day's allowance, T3 Code, and a project of
    /// the run's repository whose clone gives its default branch.
    /// Otherwise nothing is claimed, and the run waits for tomorrow or for
    /// another computer of the person's. A run this computer holds and
    /// cannot start a thread for (a claim made again, or something that
    /// changed after the claim) is failed with the sentence that says why.
    async fn take_run(&self, hub: &Hub, waiting: Waiting) -> Result<ThreadId, NotTaken> {
        let settings = self.settings();
        let kind = kind_of(waiting.kind);
        if let Some(off) = switch_off(waiting.kind, &settings) {
            return Err(NotTaken::here(refusal(ErrorCode::NotAllowed, off)));
        }
        // The day's allowance, as for every other started thread. The run
        // is not taken while it is used up: it waits for tomorrow, or for
        // another computer of the person's.
        let cap = config::starts_per_day(&settings);
        let today = self.clock.today();
        if self.state().starts_on(today) >= cap {
            return Err(NotTaken::here(refusal(
                ErrorCode::RateLimited,
                format!("Today's limit of {cap} started threads is reached."),
            )));
        }
        let projects = self.t3_projects().await.map_err(NotTaken::here)?;
        let schema = schema_file(waiting.kind, &self.cache_dir)
            .map_err(|why| NotTaken::here(refusal(ErrorCode::Unavailable, why)))?;
        // Where its thread would run, for a run not claimed yet: one this
        // computer cannot answer is left for another.
        let place = match &waiting.repo {
            Some(repo) => match place_for(&self.projects, &projects, repo, None).await {
                Ok(place) => Some(place),
                Err(why) => {
                    log::info!(
                        "decisions runner: roadmap run {} is left for another computer: this one cannot start its thread",
                        waiting.run
                    );
                    return Err(NotTaken::this_one(refusal(ErrorCode::NotFound, why)));
                }
            },
            None => None,
        };

        // The key of the claim, noted before the register is asked.
        let key = match waiting.key.clone() {
            Some(key) => key,
            None => {
                let key = new_claim_key()
                    .map_err(|why| NotTaken::here(refusal(ErrorCode::Unavailable, why)))?;
                let pending = PendingRunClaim {
                    run: waiting.run.clone(),
                    kind: waiting.kind,
                    key: key.clone(),
                };
                self.change(|state| state.roadmap_runs.claim = Some(pending));
                key
            }
        };
        let claimed = match hub
            .claim_roadmap_run(&waiting.run, ClaimRoadmapRunRequest { key })
            .await
        {
            Ok(claimed) => claimed,
            Err(refused @ HubError::Api(_)) if !can_wait(&refused) => {
                self.change(|state| state.roadmap_runs.claim = None);
                let refused = refused.into_api_error();
                log::info!(
                    "decisions runner: the register gave no roadmap run {} ({})",
                    waiting.run,
                    refused.code
                );
                return Err(NotTaken::this_one(refused));
            }
            Err(other) => {
                log::info!(
                    "decisions runner: the claim of roadmap run {} got no answer; it is asked again with the same key",
                    waiting.run
                );
                return Err(NotTaken::here(other.into_api_error()));
            }
        };
        let now = self.clock.now();
        let (provider, model) = config::grader(&settings, kind.tier);
        let run = RoadmapRunThread {
            run: claimed.run.id.clone(),
            kind: waiting.kind,
            thread: None,
            starting: false,
            model: model.clone(),
            // When the register gave it: a claim answered again late is
            // given up no later than its first answer would have been.
            claimed_at: claimed.run.started_at.unwrap_or(now),
            resubmission_asked_at: None,
            failing: None,
        };
        // Noted before anything is started for it. The claim has its
        // answer, so its key is done with. It was read just now.
        self.change(|state| {
            state.roadmap_runs.held.push(run.clone());
            state.roadmap_runs.claim = None;
        });
        self.run_reads().insert(run.run.as_str().to_owned(), now);
        log::info!(
            "decisions runner: took roadmap run {} ({:?})",
            run.run,
            waiting.kind
        );
        let failed = |why: String| NotTaken::here(refusal(ErrorCode::Unavailable, why));
        // Too little of the hold is left for the thread's time: the
        // register would give the run up while its thread still works.
        // Failed now, before a thread is started or a start is used.
        if claimed.lease_until - now < kind.give_up {
            let why = format!(
                "This computer's claim was answered with less than {} of its hold left, too little for the thread, so none was started.",
                hours_in_words(kind.give_up)
            );
            log::info!(
                "decisions runner: roadmap run {} is failed: its claim was answered too late in its hold",
                run.run
            );
            self.end_run_failed(hub, &run, why.clone()).await;
            return Err(failed(why));
        }
        let repo = claimed.run.repo.clone();
        let place = match place {
            Some(place) if waiting.repo.as_ref() == Some(&repo) => Ok(place),
            _ => {
                place_for(
                    &self.projects,
                    &projects,
                    &repo,
                    claimed.run.computer.as_deref(),
                )
                .await
            }
        };
        let (project, base) = match place {
            Ok(place) => place,
            Err(why) => {
                self.end_run_failed(hub, &run, why.clone()).await;
                return Err(failed(why));
            }
        };
        let message = match render(&claimed.input, &base) {
            Ok(message) => message,
            Err(why) => {
                self.end_run_failed(hub, &run, why.clone()).await;
                return Err(failed(why));
            }
        };
        self.run_inputs()
            .insert(run.run.as_str().to_owned(), claimed.input.clone());

        let request = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: title(&claimed.run),
            provider,
            model,
            effort: kind.effort.to_owned(),
            worktree: base,
            output_schema: Some(schema),
            message,
        };
        // Both switches as they are now: one may have been turned off
        // meanwhile.
        if let Some(off) = switch_off(waiting.kind, &self.settings()) {
            let why = format!("A switch was turned off before the thread started. {off}");
            self.end_run_failed(hub, &run, why.clone()).await;
            return Err(NotTaken::here(refusal(ErrorCode::NotAllowed, why)));
        }
        // The proof that the first switch is on, made right before the
        // call from the settings as they are now, and used at once.
        let Some(permit) = self.permit() else {
            let why =
                "\"This computer carries out decisions\" was turned off before the thread started.";
            self.end_run_failed(hub, &run, why.to_owned()).await;
            return Err(NotTaken::here(refusal(ErrorCode::NotAllowed, why)));
        };
        // A place in the day's allowance is taken, and that the thread is
        // being started is noted, in one step before T3 Code is asked.
        let room = self.change(|state| {
            if !state.take_start(today, cap) {
                return false;
            }
            if let Some(held) = state
                .roadmap_runs
                .held
                .iter_mut()
                .find(|held| held.run == run.run)
            {
                held.starting = true;
            }
            true
        });
        if !room {
            let why = format!(
                "Today's limit of {cap} started threads was reached before the thread started."
            );
            self.end_run_failed(hub, &run, why.clone()).await;
            return Err(NotTaken::here(refusal(ErrorCode::RateLimited, why)));
        }
        match self.t3.start_thread(&permit, request).await {
            Ok(started) => match ThreadId::parse(&started) {
                Ok(thread) => {
                    self.change(|state| {
                        if let Some(held) = state
                            .roadmap_runs
                            .held
                            .iter_mut()
                            .find(|held| held.run == run.run)
                        {
                            held.thread = Some(thread.clone());
                            held.starting = false;
                        }
                    });
                    log::info!(
                        "decisions runner: started thread {thread} for roadmap run {}",
                        run.run
                    );
                    Ok(thread)
                }
                Err(_) => {
                    let why = "T3 Code started a thread for the run but gave it an id that cannot be kept. Look in T3 Code. Nothing that thread returns is used.";
                    self.end_run_failed(hub, &run, why.to_owned()).await;
                    Err(failed(why.to_owned()))
                }
            },
            Err(failure) => {
                if !failure.may_have_happened {
                    self.change(|state| {
                        state.give_back_start(today);
                        if let Some(held) = state
                            .roadmap_runs
                            .held
                            .iter_mut()
                            .find(|held| held.run == run.run)
                        {
                            held.starting = false;
                        }
                    });
                }
                log::info!(
                    "decisions runner: the thread for roadmap run {} was not started{}",
                    run.run,
                    if failure.may_have_happened {
                        "; it may run all the same"
                    } else {
                        ""
                    }
                );
                self.end_run_failed(hub, &run, failure.message.clone())
                    .await;
                Err(failed(failure.message))
            }
        }
    }
}

/// Why [`Runner::take_run`] started no thread.
struct NotTaken {
    /// Why, as one plain sentence.
    why: ApiError,
    /// True when only this run could not be taken: this computer cannot
    /// answer it, or the register gave it to no one here. Another run that
    /// waits may be taken in the same pass.
    only_this: bool,
}

impl NotTaken {
    /// Nothing more is taken in this pass: a switch, the day's allowance,
    /// T3 Code, a claim with no answer, or a run that was taken and got no
    /// thread.
    fn here(why: ApiError) -> Self {
        Self {
            why,
            only_this: false,
        }
    }

    fn this_one(why: ApiError) -> Self {
        Self {
            why,
            only_this: true,
        }
    }
}

/// `computer` with a capital first letter, to start a sentence with.
fn sentence_start(computer: Option<&str>) -> String {
    let name = computer.unwrap_or("This computer");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "This computer".to_owned(),
    }
}
