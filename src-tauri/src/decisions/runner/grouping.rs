//! Grouping the roadmap: this computer takes a grouping run from the
//! team's register, starts ONE thread for it, and hands in the report the
//! thread returns. The register applies the report. Nobody confirms it.
//!
//! It happens only while two switches are on: "This computer carries out
//! decisions" and "Group the roadmap on this computer". Both are off by
//! default.
//!
//! The thread is an agent with a shell on this computer, and what it
//! groups has titles other people wrote. So:
//!
//! - It is given data only: core's `GroupingInput`, as JSON in one fenced
//!   block of the brief in `grouping_brief.md`, which calls it data and
//!   forbids every tool. The app offers an issue or a pull request only
//!   when its author is the repository's owner, a member or a
//!   collaborator (`github::roadmap::trusted_candidates`), and only its
//!   title, labels, milestone and number: never a body or a comment.
//! - It returns data only: one report, held to the grouping schema. The
//!   runner reads it as core's `GroupingReport` and hands it to the
//!   register. Nothing in a report is run, shown as markup or sent to
//!   GitHub, here or there.
//!
//! When a run starts by itself. On a pass, with both switches on, no run
//! of its own in flight, and nothing asked in the last hour: it notes the
//! time, asks the register whether a run may start (one cheap read), and
//! only then reads the open issues and pull requests from GitHub and
//! claims the run. The register lets one start every 20 hours for the
//! whole team. Refused, it does nothing more for an hour.
//!
//! A claim whose answer is lost is asked again. The claim carries a key
//! this computer makes up and writes to the state file before it asks.
//! When no answer comes (or one that says the register cannot answer
//! right now), the key stays noted, and a later pass claims again with
//! it: the register then answers with the run it already handed out, or
//! takes the claim as new when the first never arrived. Either way the
//! run gets its one thread, instead of standing in the register with
//! none until its hold ends.
//!
//! A run is never left hanging, and never gets two threads. It is noted
//! in the state file before its thread is started, and that the thread is
//! being started is noted before T3 Code is asked. A run found in the
//! file with no thread, after a restart, is failed: a thread may run, and
//! a second one is never started for it. Every start counts against the
//! day's allowance of started threads; when that is used up, no run
//! starts. Its place in the allowance is taken before T3 Code is asked,
//! and given back only when the thread certainly was not started.
//!
//! When a run fails, the register is told whether a thread was ever
//! started for it. A run that certainly had none grouped nothing, and the
//! register does not make the team wait 20 hours for the next one.
//!
//! The thread is followed through `follow.rs`, as a grading thread is,
//! and given up after two hours.

use std::cmp::Reverse;
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use decisions_client::{Hub, HubError, can_wait};
use decisions_core::api::{
    ApiError, ClaimGroupingRequest, CompleteGroupingRequest, ErrorCode, FailGroupingRequest,
    ReadRoadmapQuery,
};
use decisions_core::grading::GraderTier;
use decisions_core::ids::{IdempotencyKey, Repo, ThreadId};
use decisions_core::limits::MAX_GROUPING_CLAIM_CANDIDATES;
use decisions_core::roadmap::grouping::{GithubCandidate, grouping_lease};
use decisions_core::roadmap::{GroupingReport, GroupingState};

use super::follow::{
    Seen, Watch, asked_before_a_restart, could_not_ask, gave_none, not_a_report_plain,
};
use super::projects::{ProjectSource, for_repo};
use super::state::GroupingThread;
use super::{ACTION_RETRY_AFTER, GRADING_GIVE_UP, Runner, brief};
use crate::config;
use crate::decisions::service::{api, refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::github::roadmap::trusted_candidates;
use crate::t3::actions::{StartRequest, T3Actions};

/// What the grouping thread does, for a sentence about it.
const NOUN: &str = "grouping";
/// The effort the grouping thread runs at.
const GROUPING_EFFORT: &str = "high";
/// This computer does not ask the register for a run by itself more often
/// than this.
pub const GROUPING_ASK_EVERY: TimeDelta = TimeDelta::hours(1);

pub(crate) const MSG_GROUP_RUNNER_OFF: &str = "Turn on \"This computer carries out decisions\" in the Decisions settings to group the roadmap on this computer.";
pub(crate) const MSG_GROUP_SWITCH_OFF: &str = "Turn on \"Group the roadmap on this computer\" in the Decisions settings to group the roadmap here.";
pub(crate) const MSG_GROUP_IN_FLIGHT: &str =
    "This computer is grouping the roadmap already. Wait for that run to end.";
pub(crate) const MSG_GROUP_NOT_YET: &str =
    "The register does not let a grouping run start by itself yet.";

/// What a run is failed with when "Group the roadmap on this computer" is
/// turned off after its thread finished without a usable report: the
/// thread is not asked for it again.
pub(crate) const MSG_GROUP_OFF_BEFORE_ASKING_AGAIN: &str = "\"Group the roadmap on this computer\" was turned off before the grouping thread could be asked to hand its report in again.";

/// A key for one claim of a grouping run: random, and of this computer's
/// own making. `Err` is one plain sentence.
fn new_claim_key() -> Result<IdempotencyKey, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("A key for the claim could not be made: {error}."))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    IdempotencyKey::parse(&format!("grouping-{hex}"))
        .map_err(|error| format!("A key for the claim could not be made: {error}."))
}

/// `name` with a capital first letter, to start a sentence with.
fn sentence_start(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Another computer".to_owned(),
    }
}

/// What came of handing a report in.
enum HandIn {
    /// The register applied it, or the run is no longer this computer's.
    Over,
    /// The register gave no answer, or could not answer right now: the
    /// next pass tries again. The report is still there for it.
    Later,
    /// The register's own check refused the report. What it said of it,
    /// without anything the report held.
    Refused(String),
}

/// What the register found wrong with a report, as a sentence that holds
/// nothing the report itself said: how many problems, and where the first
/// one is.
fn refused_report(refused: &ApiError) -> String {
    match refused.problems.first() {
        Some(first) => format!(
            "The register did not accept the grouping report: {} of its entries cannot be used, the first at {}.",
            refused.problems.len(),
            first.field
        ),
        None => "The register did not accept the grouping report.".to_owned(),
    }
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// The thread of `run`, as it is followed.
    fn grouping_watch<'a>(run: &'a GroupingThread, thread: &'a ThreadId) -> Watch<'a> {
        Watch {
            key: run.run.as_str(),
            thread,
            noun: NOUN,
            what: format!("grouping run {}", run.run),
            started_at: run.claimed_at,
            resubmission_asked_at: run.resubmission_asked_at,
            give_up: GRADING_GIVE_UP,
        }
    }

    /// Looks once at the grouping run this computer holds, when it holds
    /// one. Not while a run is being started.
    pub(super) async fn follow_grouping(self: &Arc<Self>, hub: &Hub) {
        let Ok(_gate) = self.grouping_gate.try_lock() else {
            return;
        };
        let Some(run) = self.state().grouping.run.clone() else {
            return;
        };
        if self.follow_grouping_run(hub, &run).await {
            self.forget_grouping(&run);
        }
    }

    /// Drops everything kept of a run that has ended.
    fn forget_grouping(&self, run: &GroupingThread) {
        self.forget_resubmission(run.run.as_str());
        *self.grouping_input() = None;
        self.change(|state| {
            if state
                .grouping
                .run
                .as_ref()
                .is_some_and(|held| held.run == run.run)
            {
                state.grouping.run = None;
            }
        });
    }

    /// One look at the run. True when it has ended, or is no longer this
    /// computer's.
    async fn follow_grouping_run(self: &Arc<Self>, hub: &Hub, run: &GroupingThread) -> bool {
        let now = self.clock.now();
        if let Some(why) = &run.failing {
            // It failed here and the register has not heard. Once the
            // hold has run out the register gives the run up by itself.
            if now - run.claimed_at >= grouping_lease() {
                return true;
            }
            return self.fail_grouping(hub, run, why.clone()).await;
        }
        let Some(thread) = &run.thread else {
            // Nothing starts a thread while this runs, so the app was
            // stopped between taking the run and hearing from T3 Code.
            let why = if run.starting {
                // A thread may run, and no second one is started for the
                // run. Its place in the day's allowance was taken in the
                // same step that noted the start, so it is counted
                // already.
                "PR Status was restarted while the grouping thread was being started. A thread may run in T3 Code. Nothing it returns is used."
            } else {
                "PR Status was restarted before the grouping thread was started."
            };
            log::info!(
                "decisions runner: grouping run {} was found without a thread after a restart; it is failed, and no thread is started for it",
                run.run
            );
            return self.fail_grouping(hub, run, why.to_owned()).await;
        };
        let watch = Self::grouping_watch(run, thread);
        match self.look(&watch, now).await {
            Seen::Running | Seen::Waiting => false,
            Seen::Failed(why) | Seen::GaveUp(why) => self.fail_grouping(hub, run, why).await,
            Seen::HandedIn(Err(failure)) => {
                self.fail_grouping(hub, run, gave_none(NOUN, &failure))
                    .await
            }
            Seen::HandedIn(Ok(output)) => match serde_json::from_value::<GroupingReport>(output) {
                Ok(report) => match self.hand_in_grouping(hub, run, thread, report).await {
                    HandIn::Over => true,
                    HandIn::Later => false,
                    HandIn::Refused(why) => self.fail_grouping(hub, run, why).await,
                },
                Err(_) => {
                    // Nothing of what it handed in goes into the failure.
                    self.fail_grouping(hub, run, not_a_report_plain(NOUN)).await
                }
            },
            Seen::Finished(reply) => {
                // The report is the one in the last message when that
                // reads as a grouping report and fits what the thread was
                // given.
                let report = reply
                    .and_then(|found| serde_json::from_value::<GroupingReport>(found).ok())
                    .filter(|report| self.fits_the_input(run, report));
                let refused = match report {
                    Some(report) => match self.hand_in_grouping(hub, run, thread, report).await {
                        HandIn::Over => return true,
                        HandIn::Later => return false,
                        HandIn::Refused(why) => Some(why),
                    },
                    None => None,
                };
                if run.resubmission_asked_at.is_some() {
                    // Asked before, in an earlier run of the app or in
                    // this one. A thread is never asked twice.
                    let why = refused.unwrap_or_else(|| asked_before_a_restart(NOUN));
                    return self.fail_grouping(hub, run, why).await;
                }
                self.ask_the_grouping_thread_again(hub, run, &watch, now)
                    .await
            }
        }
    }

    /// True unless the report can be seen here not to fit what the thread
    /// was given. After a restart the input is no longer held: the
    /// register, which keeps it, then says.
    fn fits_the_input(&self, run: &GroupingThread, report: &GroupingReport) -> bool {
        match self.grouping_input().as_ref() {
            Some((held, input)) if held == &run.run => report.problems(input).is_empty(),
            _ => true,
        }
    }

    /// Asks the finished thread, once, to hand its report in again
    /// (`follow::ask_again`), held to the grouping schema. Only while
    /// "Group the roadmap on this computer" is on: with it off the run is
    /// failed instead. True when the run has ended because it could not,
    /// or may not, be asked.
    async fn ask_the_grouping_thread_again(
        self: &Arc<Self>,
        hub: &Hub,
        run: &GroupingThread,
        watch: &Watch<'_>,
        now: DateTime<Utc>,
    ) -> bool {
        let schema = match brief::grouping_schema_file(&self.cache_dir) {
            Ok(schema) => schema,
            Err(why) => {
                return self
                    .fail_grouping(hub, run, could_not_ask(NOUN, &why))
                    .await;
            }
        };
        // Asking is acting in T3 Code for the grouping, which needs both
        // switches. A report that is there is handed in with the second
        // one off; a thread is not asked for one. `ask_again` checks the
        // first switch, right before the call.
        if !self.settings().group_roadmap {
            log::info!(
                "decisions runner: grouping run {} is failed: the grouping was switched off before its thread could be asked for the report again",
                run.run
            );
            return self
                .fail_grouping(hub, run, MSG_GROUP_OFF_BEFORE_ASKING_AGAIN.to_owned())
                .await;
        }
        self.ask_again(watch, schema, brief::GROUPING_HAND_IN_AGAIN, |state| {
            if let Some(held) = state.grouping.run.as_mut() {
                held.resubmission_asked_at = Some(now);
            }
        });
        false
    }

    async fn hand_in_grouping(
        &self,
        hub: &Hub,
        run: &GroupingThread,
        thread: &ThreadId,
        report: GroupingReport,
    ) -> HandIn {
        let request = CompleteGroupingRequest {
            report,
            thread: thread.clone(),
            model: run.model.clone(),
        };
        match hub.complete_grouping(&run.run, request).await {
            Ok(done) => {
                let (made, joined, skipped) = match &done.grouping.state {
                    GroupingState::Done { outcome, .. } => (
                        outcome.epics_made.len(),
                        outcome.joined,
                        outcome.skipped.total(),
                    ),
                    _ => (0, 0, 0),
                };
                log::info!(
                    "decisions runner: handed in grouping run {} from thread {thread} ({made} epics made, {joined} items joined, {skipped} skipped)",
                    run.run
                );
                HandIn::Over
            }
            // A failure that passes says nothing about the run. The report
            // is kept (in the thread's last message, or in what the runner
            // holds of its answer) and handed in on a later pass.
            Err(error) if can_wait(&error) => {
                log::debug!(
                    "decisions runner: the report of grouping run {} could not be handed in yet: {error}",
                    run.run
                );
                HandIn::Later
            }
            Err(HubError::Api(refused)) if refused.code == ErrorCode::InvalidInput => {
                log::info!(
                    "decisions runner: the register did not accept the report of grouping run {}",
                    run.run
                );
                HandIn::Refused(refused_report(&refused))
            }
            Err(HubError::Api(refused)) => {
                log::info!(
                    "decisions runner: the report of grouping run {} was not taken ({}); the run is no longer this computer's",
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
    async fn fail_grouping(&self, hub: &Hub, run: &GroupingThread, why: String) -> bool {
        // Sure that no thread was ever started: none is known for the
        // run, and T3 Code was never asked for one, or clearly refused.
        // The note is read as it is now, not as the caller last saw it.
        let no_thread = self
            .state()
            .grouping
            .run
            .as_ref()
            .filter(|held| held.run == run.run)
            .is_some_and(|held| held.thread.is_none() && !held.starting);
        let request = FailGroupingRequest {
            error: why.clone(),
            thread: run.thread.clone(),
            no_thread,
        };
        match hub.fail_grouping(&run.run, request).await {
            Ok(_) => {
                log::info!(
                    "decisions runner: reported grouping run {} as failed",
                    run.run
                );
                true
            }
            // The register's own word: the run is over there, or it is
            // another computer's.
            Err(refused @ HubError::Api(_)) if !can_wait(&refused) => {
                log::info!(
                    "decisions runner: grouping run {} is no longer this computer's ({})",
                    run.run,
                    refused.into_api_error().code
                );
                true
            }
            // No answer, or a failure that passes: the register still
            // holds the run, so it is told on a later pass.
            Err(_) => {
                self.change(|state| {
                    if let Some(held) = state.grouping.run.as_mut()
                        && held.run == run.run
                    {
                        held.failing = Some(why);
                    }
                });
                false
            }
        }
    }

    /// Starts a grouping run by itself when one is due: both switches on
    /// (the pass checked them), no run of this computer's in flight, and
    /// nothing asked in the last hour. A claim whose answer never came is
    /// asked again [`ACTION_RETRY_AFTER`] after the last try.
    pub(super) async fn start_grouping_when_due(&self, hub: &Hub) {
        let now = self.clock.now();
        {
            let state = self.state();
            // A claim that got no answer is asked again after a short
            // pause, not after the hour: the register may hold a run for
            // this computer that has no thread yet.
            let pause = if state.grouping.claim_key.is_some() {
                ACTION_RETRY_AFTER
            } else {
                GROUPING_ASK_EVERY
            };
            let asked_lately = state.grouping.asked_at.is_some_and(|at| now - at < pause);
            if state.grouping.run.is_some() || asked_lately {
                return;
            }
        }
        let Ok(_gate) = self.grouping_gate.try_lock() else {
            return;
        };
        // Noted before anything is asked: whatever comes of it, this
        // computer does not try again within the hour, or within the
        // short pause when a claim is left without an answer.
        self.change(|state| state.grouping.asked_at = Some(now));
        if let Err(refused) = self.start_grouping(hub, false).await {
            log::info!(
                "decisions runner: no grouping run was started ({})",
                refused.code
            );
        }
    }

    /// The person pressed "Group now": tries at once, and says in one
    /// sentence why not when it cannot.
    pub(super) async fn group_now(&self, hub: &Hub) -> Result<(), ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_GROUP_RUNNER_OFF));
        }
        if !settings.group_roadmap {
            return Err(refusal(ErrorCode::NotAllowed, MSG_GROUP_SWITCH_OFF));
        }
        // One start at a time: a pass that is starting a run, or looking
        // at one, finishes first.
        let _gate = self.grouping_gate.lock().await;
        self.start_grouping(hub, true).await.map(drop)
    }

    /// Takes a grouping run and starts its thread. The caller holds the
    /// gate. `Err` is why no thread runs, as one plain sentence.
    async fn start_grouping(&self, hub: &Hub, by_person: bool) -> Result<ThreadId, ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_GROUP_RUNNER_OFF));
        }
        if !settings.group_roadmap {
            return Err(refusal(ErrorCode::NotAllowed, MSG_GROUP_SWITCH_OFF));
        }
        if self.state().grouping.run.is_some() {
            return Err(refusal(ErrorCode::InvalidTransition, MSG_GROUP_IN_FLIGHT));
        }
        // The day's allowance, as for every other started thread.
        let cap = config::starts_per_day(&settings);
        let today = self.clock.today();
        if self.state().starts_on(today) >= cap {
            return Err(refusal(
                ErrorCode::RateLimited,
                format!("Today's limit of {cap} started threads is reached."),
            ));
        }

        // Where the thread would run: the T3 project of the first tracked
        // project that has one. Found before anything is claimed.
        let tracked: Vec<String> = self
            .area
            .app
            .snapshot()
            .filter(|snapshot| snapshot.github.ok)
            .map(|snapshot| {
                snapshot
                    .projects
                    .iter()
                    .filter(|project| project.error.is_none())
                    .map(|project| project.repo.clone())
                    .collect()
            })
            .unwrap_or_default();
        if tracked.is_empty() {
            return Err(refusal(
                ErrorCode::Unavailable,
                "The tracked projects could not be read from GitHub just now, so there is nothing to group from.",
            ));
        }
        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => {
                return Err(refusal(
                    ErrorCode::Unavailable,
                    "T3 Code is not installed on this computer, so no thread can be started here.",
                ));
            }
            Err(error) => {
                return Err(refusal(
                    ErrorCode::Unavailable,
                    format!(
                        "T3 Code's projects could not be read: {}",
                        sentence(&error.to_string())
                    ),
                ));
            }
        };
        let Some(project) = tracked.iter().find_map(|repo| for_repo(&projects, repo)) else {
            return Err(refusal(
                ErrorCode::Unavailable,
                "No T3 Code project on this computer is a clone of a tracked project, so there is nowhere to start the grouping thread.",
            ));
        };
        let Some(base) = self.projects.default_ref(&project.root).await else {
            return Err(refusal(
                ErrorCode::Unavailable,
                format!(
                    "The default branch could not be read from the clone at {}, so the grouping thread has nothing to start from.",
                    project.root.display()
                ),
            ));
        };
        let schema = brief::grouping_schema_file(&self.cache_dir)
            .map_err(|why| refusal(ErrorCode::Unavailable, why))?;

        // One cheap read of the register first. It says whether the
        // service answers at all, and what the register said of the last
        // run: GitHub is read only when a run is about to be claimed. The
        // register decides again when the run is claimed.
        let roadmap = hub
            .roadmap(ReadRoadmapQuery::default())
            .await
            .map_err(api)?;
        // The key of a claim that got no answer. The run the register
        // shows as running may then be this computer's own, so what the
        // read says of the last run is not acted on: the claim is made
        // again with the key, and the register says.
        let noted = self.state().grouping.claim_key.clone();
        if let Some(last) = roadmap.last_grouping.as_ref().filter(|_| noted.is_none()) {
            if matches!(last.state, GroupingState::Running) {
                return Err(refusal(
                    ErrorCode::InvalidTransition,
                    format!(
                        "{} is grouping the roadmap now. Wait for that run to end.",
                        sentence_start(&last.computer)
                    ),
                ));
            }
            let next = if by_person {
                last.next_by_person_at
            } else {
                last.next_allowed_at
            };
            if let Some(next) = next {
                let why = if by_person {
                    format!(
                        "The register does not let a person start a grouping run before {}.",
                        next.format("%H:%M UTC on %-d %B")
                    )
                } else {
                    MSG_GROUP_NOT_YET.to_owned()
                };
                return Err(refusal(ErrorCode::InvalidTransition, why));
            }
        }

        // The open issues and pull requests of every tracked project, by
        // the project's own people only.
        let mut candidates: Vec<GithubCandidate> = Vec::new();
        let mut untrusted: u32 = 0;
        let mut left_out: u32 = 0;
        let mut read = 0_usize;
        for name in &tracked {
            let Ok(repo) = Repo::parse(name) else {
                continue;
            };
            let found = self
                .area
                .app
                .roadmap_candidates(name)
                .await
                .map_err(|error| {
                    refusal(
                        ErrorCode::Unavailable,
                        format!(
                            "The open issues and pull requests could not be read from GitHub: {}",
                            sentence(&error.to_string())
                        ),
                    )
                })?;
            read += 1;
            let offered = trusted_candidates(&repo, &found);
            untrusted = untrusted.saturating_add(offered.untrusted);
            left_out = left_out.saturating_add(offered.not_read);
            candidates.extend(offered.candidates);
        }
        candidates.sort_by_key(|candidate| Reverse(candidate.updated_at));
        let over = candidates
            .len()
            .saturating_sub(MAX_GROUPING_CLAIM_CANDIDATES);
        left_out = left_out.saturating_add(u32::try_from(over).unwrap_or(u32::MAX));
        candidates.truncate(MAX_GROUPING_CLAIM_CANDIDATES);
        log::info!(
            "decisions runner: read the open issues and pull requests of {read} projects for grouping ({} offered, {untrusted} left out as written by someone outside the project)",
            candidates.len()
        );

        // The key of the claim, noted before the register is asked:
        // should its answer be lost, a later pass asks again with it.
        let key = match noted {
            Some(key) => key,
            None => {
                let key = new_claim_key().map_err(|why| refusal(ErrorCode::Unavailable, why))?;
                self.change(|state| state.grouping.claim_key = Some(key.clone()));
                key
            }
        };
        let claimed = match hub
            .claim_grouping(ClaimGroupingRequest {
                key,
                candidates,
                untrusted_count: untrusted,
                left_out_count: left_out,
                requested_by_person: by_person,
            })
            .await
        {
            Ok(claimed) => claimed,
            // The register's own no: there is no run for this claim.
            Err(refused @ HubError::Api(_)) if !can_wait(&refused) => {
                self.change(|state| state.grouping.claim_key = None);
                let refused = api(refused);
                log::info!(
                    "decisions runner: the register gave no grouping run ({})",
                    refused.code
                );
                return Err(refused);
            }
            // No answer, or one that says nothing about the claim: the
            // register may hold a run for this computer now. The key
            // stays noted, and the claim is made again with it.
            Err(other) => {
                log::info!(
                    "decisions runner: the claim of a grouping run got no answer; it is asked again with the same key"
                );
                return Err(api(other));
            }
        };
        let (provider, model) = config::grader(&settings, GraderTier::Top);
        let run = GroupingThread {
            run: claimed.run.clone(),
            thread: None,
            starting: false,
            model: model.clone(),
            claimed_at: self.clock.now(),
            resubmission_asked_at: None,
            failing: None,
        };
        // Noted before anything is started for it. The claim has its
        // answer, so its key is done with.
        self.change(|state| {
            state.grouping.run = Some(run.clone());
            state.grouping.claim_key = None;
        });
        log::info!(
            "decisions runner: took grouping run {} ({} candidates, {} epics)",
            run.run,
            claimed.input.candidates.len(),
            claimed.input.epics.len()
        );
        let message = match brief::render_grouping(&claimed.input) {
            Ok(message) => message,
            Err(why) => {
                self.end_grouping_failed(hub, &run, why.clone()).await;
                return Err(refusal(ErrorCode::Unavailable, why));
            }
        };
        *self.grouping_input() = Some((run.run.clone(), claimed.input));

        let request = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: brief::GROUPING_TITLE.to_owned(),
            provider,
            model,
            effort: GROUPING_EFFORT.to_owned(),
            worktree: base,
            output_schema: Some(schema),
            message,
        };
        // Both switches as they are now: one may have been turned off
        // meanwhile.
        if !self.settings().group_roadmap {
            let why = "\"Group the roadmap on this computer\" was turned off before the grouping thread started.";
            self.end_grouping_failed(hub, &run, why.to_owned()).await;
            return Err(refusal(ErrorCode::NotAllowed, why));
        }
        // The proof that the first switch is on, made right before the
        // call from the settings as they are now, and used at once.
        let Some(permit) = self.permit() else {
            let why = "\"This computer carries out decisions\" was turned off before the grouping thread started.";
            self.end_grouping_failed(hub, &run, why.to_owned()).await;
            return Err(refusal(ErrorCode::NotAllowed, why));
        };
        // The day's allowance once more, and this time a place in it is
        // taken: another thread may have been started while GitHub and
        // the register were asked, and one may start beside this one. In
        // the same step it is noted that the thread is being started,
        // before T3 Code is asked: should the app stop now, a thread may
        // run, and a second one is never started for the run. Writing
        // the note does not wait on anything.
        let room = self.change(|state| {
            if !state.take_start(today, cap) {
                return false;
            }
            if let Some(held) = state.grouping.run.as_mut() {
                held.starting = true;
            }
            true
        });
        if !room {
            let why = format!(
                "Today's limit of {cap} started threads was reached before the grouping thread started."
            );
            self.end_grouping_failed(hub, &run, why.clone()).await;
            return Err(refusal(ErrorCode::RateLimited, why));
        }
        match self.t3.start_thread(&permit, request).await {
            Ok(started) => match ThreadId::parse(&started) {
                Ok(thread) => {
                    self.change(|state| {
                        if let Some(held) = state.grouping.run.as_mut() {
                            held.thread = Some(thread.clone());
                            held.starting = false;
                        }
                    });
                    log::info!(
                        "decisions runner: started thread {thread} for grouping run {}{}",
                        run.run,
                        if by_person {
                            ", which the person asked for"
                        } else {
                            ""
                        }
                    );
                    Ok(thread)
                }
                Err(_) => {
                    let why = "T3 Code started a thread for the grouping but gave it an id that cannot be kept. Look in T3 Code. Nothing that thread returns is used.";
                    self.end_grouping_failed(hub, &run, why.to_owned()).await;
                    Err(refusal(ErrorCode::Unavailable, why))
                }
            },
            Err(failure) => {
                if !failure.may_have_happened {
                    // Certainly no thread: its place in today's allowance
                    // is given back, and the run is one that never had a
                    // thread. A start with no clear answer keeps both: a
                    // thread may run.
                    self.change(|state| {
                        state.give_back_start(today);
                        if let Some(held) = state.grouping.run.as_mut() {
                            held.starting = false;
                        }
                    });
                }
                log::info!(
                    "decisions runner: the thread for grouping run {} was not started{}",
                    run.run,
                    if failure.may_have_happened {
                        "; it may run all the same"
                    } else {
                        ""
                    }
                );
                self.end_grouping_failed(hub, &run, failure.message.clone())
                    .await;
                Err(refusal(ErrorCode::Unavailable, failure.message))
            }
        }
    }

    /// Fails a run whose thread never came to be followed, and forgets it
    /// once the register knows. Until then the reason stays in the state
    /// file, and a later pass tells the register.
    async fn end_grouping_failed(&self, hub: &Hub, run: &GroupingThread, why: String) {
        // The reason is kept first: whatever becomes of the call, nothing
        // is started for this run again.
        self.change(|state| {
            if let Some(held) = state.grouping.run.as_mut()
                && held.run == run.run
            {
                held.failing = Some(why.clone());
            }
        });
        if self.fail_grouping(hub, run, why).await {
            self.forget_grouping(run);
        }
    }
}
