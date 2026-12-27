//! Grading: a grading job is taken, a thread is started for it in the T3
//! project of the decision's repository, and what the thread returns is
//! handed in as the decision's grading.
//!
//! A job is never left hanging: once taken it ends as a grading handed in,
//! as a failure reported with one plain sentence, or as "no longer ours"
//! when the register says so. The thread of a job is remembered in the
//! state file, so a restart of the app does not lose a running grading.
//!
//! How the report is got is in `follow.rs`, which the thread that groups
//! the roadmap is followed through as well: the finished thread's last
//! message first, then ONE request to hand the report in again. Here, a
//! JSON object in the last message is the report when it reads as core's
//! `GradingReport` and passes core's own check of a report against the
//! decision.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use decisions_client::{Hub, HubError, can_wait};
use decisions_core::api::{
    ClaimJobResponse, ClaimRequest, CompleteJobRequest, ErrorCode, FailRequest,
};
use decisions_core::grading::GradingReport;
use decisions_core::ids::ThreadId;
use decisions_core::job::{GradingJob, JobState};
use decisions_core::limits::MAX_GRADINGS_AT_ONCE;
use serde_json::Value;

use super::follow::{Seen, Watch, asked_before_a_restart, could_not_ask, gave_none, not_a_report};
use super::projects::{ProjectSource, for_repo};
use super::state::GradingRun;
use super::{GRADING_GIVE_UP, GRADING_RETRY_AFTER, MAX_ATTEMPTS, RENEW_WHEN_LEFT, Runner, brief};
use crate::config;
use crate::decisions::source::{AppSide, HubBuilder};
use crate::t3::actions::{StartRequest, T3Actions};

/// How the failure of a job begins when its thread finished and no report
/// could be got from it. What was tried follows it. The same words
/// `follow::no_usable_report` gives for a grading.
#[cfg(test)]
pub(super) const NO_USABLE_REPORT: &str = "The grading thread finished without a usable report.";
/// What a grading thread does, for a sentence about it.
const NOUN: &str = "grading";

/// The grading thread of `run`, as it is followed.
fn watch_of(run: &GradingRun) -> Watch<'_> {
    Watch {
        key: run.job.as_str(),
        thread: &run.thread,
        noun: NOUN,
        what: format!("grading job {} of {}", run.job, run.decision),
        started_at: run.started_at,
        resubmission_asked_at: run.resubmission_asked_at,
        give_up: GRADING_GIVE_UP,
    }
}

/// What becomes of a grading in flight after one look at it.
enum Next {
    /// It goes on. The run as it is now.
    Keep(GradingRun),
    /// It ended, or is no longer this computer's.
    Forget,
}

/// The register could not be asked just now: the next pass looks again.
struct Later;

/// When this computer's hold on `job` runs out.
fn lease_end(job: &GradingJob, fallback: DateTime<Utc>) -> DateTime<Utc> {
    match &job.state {
        JobState::Claimed { claim } => claim.expires_at,
        _ => fallback,
    }
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// Looks at every grading thread in flight once.
    pub(super) async fn follow_gradings(self: &Arc<Self>, hub: &Hub) {
        let runs = self.state().gradings.clone();
        for run in runs {
            let job = run.job.clone();
            match self.follow_grading(hub, run).await {
                Next::Keep(updated) => self.change(|state| {
                    if let Some(held) = state.gradings.iter_mut().find(|held| held.job == job) {
                        *held = updated;
                    }
                }),
                Next::Forget => {
                    self.forget_resubmission(job.as_str());
                    self.change(|state| state.gradings.retain(|held| held.job != job));
                }
            }
        }
    }

    async fn follow_grading(self: &Arc<Self>, hub: &Hub, run: GradingRun) -> Next {
        let now = self.clock.now();
        let seen = self.look(&watch_of(&run), now).await;
        match seen {
            // While a request to hand the report in again is out the
            // thread is not read: the hold on the job is kept.
            Seen::Waiting | Seen::Running => self.renew(hub, run, now).await,
            Seen::HandedIn(Ok(output)) => match serde_json::from_value::<GradingReport>(output) {
                Ok(report) => self.hand_in(hub, run, report).await,
                Err(error) => {
                    log::info!(
                        "decisions runner: thread {} of {} was asked to hand its report in again and handed in something else",
                        run.thread,
                        run.decision
                    );
                    self.fail_grading(hub, run, not_a_report(NOUN, &error))
                        .await
                }
            },
            Seen::HandedIn(Err(failure)) => {
                self.fail_grading(hub, run, gave_none(NOUN, &failure)).await
            }
            Seen::Finished(reply) => self.finished(hub, run, reply, now).await,
            Seen::Failed(why) | Seen::GaveUp(why) => self.fail_grading(hub, run, why).await,
        }
    }

    /// A grading thread has finished. Its report is the one in its last
    /// message when that holds one; else the thread is asked, once, to hand
    /// it in again.
    async fn finished(
        self: &Arc<Self>,
        hub: &Hub,
        run: GradingRun,
        reply: Option<Value>,
        now: DateTime<Utc>,
    ) -> Next {
        match self.report_in_reply(hub, &run, reply).await {
            Ok(Some(report)) => return self.hand_in(hub, run, report).await,
            Ok(None) => {}
            Err(Later) => return Next::Keep(run),
        }
        if run.resubmission_asked_at.is_some() {
            // Asked in an earlier run of the app, and the answer went with
            // it. What the thread's last message holds now is no report
            // either, and a thread is never asked twice.
            log::info!(
                "decisions runner: thread {} of {} was asked to hand its report in again before a restart, and its last message holds none",
                run.thread,
                run.decision
            );
            return self
                .fail_grading(hub, run, asked_before_a_restart(NOUN))
                .await;
        }
        self.ask_for_the_report_again(hub, run, now).await
    }

    /// The report in a finished thread's last message, when what was found
    /// there reads as a grading report with every score AND passes core's
    /// own check of a report against the decision. `None` when it does
    /// not: nothing was found, it is not a report, a score is missing
    /// (nothing held that message to the schema, and a report without the
    /// long term value would be graded as one from before it), or it does
    /// not fit the decision (it grades an option the decision does not
    /// have, say).
    async fn report_in_reply(
        &self,
        hub: &Hub,
        run: &GradingRun,
        reply: Option<Value>,
    ) -> Result<Option<GradingReport>, Later> {
        let Some(report) = reply
            .and_then(|found| serde_json::from_value::<GradingReport>(found).ok())
            .filter(GradingReport::has_every_score)
        else {
            return Ok(None);
        };
        match hub.read(&run.decision).await {
            Ok(read) => Ok(report
                .problems(&read.decision.decision)
                .is_empty()
                .then_some(report)),
            // The register gave no answer, or could not answer right now.
            Err(error) if can_wait(&error) => Err(Later),
            // The register will not show the decision, so there is nothing
            // to check the report against here. Handing it in gets the
            // register's own word on the report and on the job.
            Err(HubError::Api(_)) => Ok(Some(report)),
            Err(_) => Err(Later),
        }
    }

    /// Asks a finished grading thread, once, to hand its report in again
    /// (`follow::ask_again`): held to the grading schema, with the fixed
    /// text [`brief::HAND_IN_AGAIN`], and noted in the state file before
    /// the request is made.
    async fn ask_for_the_report_again(
        self: &Arc<Self>,
        hub: &Hub,
        mut run: GradingRun,
        now: DateTime<Utc>,
    ) -> Next {
        let schema = match brief::schema_file(&self.cache_dir) {
            Ok(schema) => schema,
            Err(why) => {
                return self.fail_grading(hub, run, could_not_ask(NOUN, &why)).await;
            }
        };
        let job = run.job.clone();
        let asked = self.ask_again(&watch_of(&run), schema, brief::HAND_IN_AGAIN, |state| {
            if let Some(held) = state.gradings.iter_mut().find(|held| held.job == job) {
                held.resubmission_asked_at = Some(now);
            }
        });
        // The switch was turned off during this pass: nothing was asked
        // and nothing was noted.
        if asked {
            run.resubmission_asked_at = Some(now);
        }
        Next::Keep(run)
    }

    /// Renews this computer's hold on the job while its thread runs, when
    /// the hold is about to run out.
    async fn renew(&self, hub: &Hub, mut run: GradingRun, now: DateTime<Utc>) -> Next {
        if run.lease_until - now > RENEW_WHEN_LEFT {
            return Next::Keep(run);
        }
        match hub.claim_job(&run.job, ClaimRequest::default()).await {
            Ok(renewed) => {
                run.lease_until = lease_end(&renewed.job, run.lease_until);
                log::info!(
                    "decisions runner: renewed the hold on grading job {} of {}",
                    run.job,
                    run.decision
                );
                Next::Keep(run)
            }
            // The register gave no answer, or could not answer right now:
            // try again on the next pass.
            Err(error) if can_wait(&error) => Next::Keep(run),
            Err(HubError::Api(refused)) => {
                log::info!(
                    "decisions runner: grading job {} of {} is no longer this computer's ({}); thread {} is left as it is",
                    run.job,
                    run.decision,
                    refused.code,
                    run.thread
                );
                Next::Forget
            }
            Err(_) => Next::Keep(run),
        }
    }

    async fn hand_in(&self, hub: &Hub, run: GradingRun, report: GradingReport) -> Next {
        let request = CompleteJobRequest {
            report,
            model: run.model.clone(),
            read_at: run.read_at.clone(),
            thread: run.thread.clone(),
        };
        match hub.complete_job(&run.job, request).await {
            Ok(_) => {
                log::info!(
                    "decisions runner: handed in the grading of {} from thread {}",
                    run.decision,
                    run.thread
                );
                Next::Forget
            }
            // The register gave no answer, or could not answer right now,
            // which says nothing about the job. The report is still there
            // for a later pass: in the thread's last message, or, when it
            // was handed in again, in what the runner keeps of that answer.
            Err(error) if can_wait(&error) => {
                log::debug!(
                    "decisions runner: the grading of {} could not be handed in yet: {error}",
                    run.decision
                );
                Next::Keep(run)
            }
            Err(HubError::Api(refused)) if refused.code == ErrorCode::InvalidInput => {
                let why = format!(
                    "The register did not accept the grading report: {}",
                    refused.message
                );
                self.fail_grading(hub, run, why).await
            }
            Err(HubError::Api(refused)) => {
                log::info!(
                    "decisions runner: the grading of {} was not taken ({}); job {} is no longer this computer's",
                    run.decision,
                    refused.code,
                    run.job
                );
                Next::Forget
            }
            Err(_) => Next::Keep(run),
        }
    }

    /// Notes that a grading job failed on this computer just now.
    fn note_job_failure(&self, job: &str) {
        let now = self.clock.now();
        self.change(|state| {
            state.failed_jobs.insert(job.to_owned(), now);
        });
    }

    async fn fail_grading(&self, hub: &Hub, run: GradingRun, why: String) -> Next {
        let request = FailRequest { error: why };
        match hub.fail_job(&run.job, request).await {
            Ok(_) => {
                self.note_job_failure(run.job.as_str());
                log::info!(
                    "decisions runner: reported grading job {} of {} as failed (thread {})",
                    run.job,
                    run.decision,
                    run.thread
                );
                Next::Forget
            }
            // The register gave no answer, or could not answer right now:
            // it still holds the job for this computer, so the next pass
            // looks at the thread again and reports then.
            Err(error) if can_wait(&error) => Next::Keep(run),
            Err(HubError::Api(_)) => Next::Forget,
            Err(_) => Next::Keep(run),
        }
    }

    /// Takes new grading jobs while there is room: at most
    /// [`MAX_GRADINGS_AT_ONCE`] threads grade at a time on this computer,
    /// counting both registers.
    pub(super) async fn start_gradings(&self, hub: &Hub) {
        let in_flight = self.state().gradings.len();
        if in_flight >= MAX_GRADINGS_AT_ONCE {
            return;
        }
        let jobs = match hub.list_jobs(true).await {
            Ok(listed) => self.area.part(listed).jobs,
            Err(error) => {
                log::debug!("decisions runner: grading jobs were not listed: {error}");
                return;
            }
        };
        let mut room = MAX_GRADINGS_AT_ONCE - in_flight;
        for job in jobs {
            if room == 0 {
                break;
            }
            let now = self.clock.now();
            let skip = {
                let state = self.state();
                // It failed here a moment ago: not started again yet.
                let failed_just_now = state
                    .failed_jobs
                    .get(job.id.as_str())
                    .is_some_and(|at| now - *at < GRADING_RETRY_AFTER);
                &job.run_by != hub.login()
                    || job.attempts >= MAX_ATTEMPTS
                    || failed_just_now
                    || state.gradings.iter().any(|run| run.job == job.id)
                    || state.stopped_jobs.iter().any(|id| id == job.id.as_str())
            };
            if skip {
                continue;
            }
            if self.start_grading(hub, &job).await {
                room -= 1;
            }
        }
    }

    /// Takes one job and starts its thread. True when a thread now runs
    /// for it.
    async fn start_grading(&self, hub: &Hub, job: &GradingJob) -> bool {
        let claimed = match hub.claim_job(&job.id, ClaimRequest::default()).await {
            Ok(claimed) => claimed,
            Err(error) => {
                log::debug!(
                    "decisions runner: grading job {} of {} was not taken: {error}",
                    job.id,
                    job.decision
                );
                return false;
            }
        };
        let report_failure = |why: String| async move {
            log::info!(
                "decisions runner: grading job {} of {} failed before its thread started",
                job.id,
                job.decision
            );
            self.note_job_failure(job.id.as_str());
            if let Err(error) = hub.fail_job(&job.id, FailRequest { error: why }).await {
                log::warn!(
                    "decisions runner: the failure of grading job {} was not reported: {error}",
                    job.id
                );
            }
            false
        };
        let (request, model) = match self.grading_start(&claimed).await {
            Ok(prepared) => prepared,
            Err(why) => return report_failure(why).await,
        };
        let Some(permit) = self.permit() else {
            return report_failure(
                "\"This computer carries out decisions\" was turned off before the grading started."
                    .to_owned(),
            )
            .await;
        };
        match self.t3.start_thread(&permit, request).await {
            Ok(thread) => match ThreadId::parse(&thread) {
                Ok(thread) => {
                    let now = self.clock.now();
                    log::info!(
                        "decisions runner: started grading thread {thread} for {} (job {}, {} grader, effort {})",
                        job.decision,
                        job.id,
                        claimed.job.grader.as_str(),
                        claimed.job.effort.as_str()
                    );
                    self.change(|state| {
                        state.gradings.push(GradingRun {
                            job: job.id.clone(),
                            decision: job.decision.clone(),
                            thread,
                            model,
                            read_at: claimed.input.read_at.clone(),
                            started_at: now,
                            lease_until: lease_end(&claimed.job, now),
                            resubmission_asked_at: None,
                        });
                    });
                    true
                }
                Err(_) => {
                    self.change(|state| state.stopped_jobs.push(job.id.as_str().to_owned()));
                    report_failure(
                        "T3 Code started a thread for the grading but gave it an id the register cannot keep. Look in T3 Code before asking for a regrade.".to_owned(),
                    )
                    .await
                }
            },
            Err(failure) => {
                if failure.may_have_happened {
                    // A thread may be grading already: never start a second
                    // one for this job by itself.
                    self.change(|state| state.stopped_jobs.push(job.id.as_str().to_owned()));
                }
                report_failure(failure.message).await
            }
        }
    }

    /// What the thread of a claimed job is started with, and the model it
    /// runs. `Err` is one plain sentence saying what is missing.
    async fn grading_start(
        &self,
        claimed: &ClaimJobResponse,
    ) -> Result<(StartRequest, String), String> {
        let input = &claimed.input;
        let repo = input.project.as_ref().ok_or_else(|| {
            "The decision names no repository, so there is no T3 Code project to grade it in. Set the decision's project, then ask for a regrade.".to_owned()
        })?;
        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => {
                return Err(
                    "T3 Code is not installed on this computer, so nothing can be graded here."
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(format!("T3 Code's projects could not be read: {error}"));
            }
        };
        let project = for_repo(&projects, repo.as_str()).ok_or_else(|| {
            format!(
                "No T3 Code project on this computer is a clone of {repo}. Add that repository as a project in T3 Code, then ask for a regrade."
            )
        })?;
        let base = match brief::first_read_at(&input.read_at, repo) {
            Some(commit) => commit,
            None => self.projects.default_ref(&project.root).await.ok_or_else(|| {
                format!(
                    "The default branch of {repo} could not be read from its clone at {}. Run `git remote set-head origin --auto` there, then ask for a regrade.",
                    project.root.display()
                )
            })?,
        };
        // Core said which of the two graders this decision needs, and how
        // hard it works; which model each one is, is this computer's.
        let (provider, model) = config::grader(&self.settings(), claimed.job.grader);
        let request = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: brief::title(&input.id, &input.question),
            provider,
            model: model.clone(),
            // Medium, high or xhigh, as core's type allows and nothing else.
            effort: claimed.job.effort.as_str().to_owned(),
            worktree: base.clone(),
            output_schema: Some(brief::schema_file(&self.cache_dir)?),
            message: brief::render(input, repo, &base)?,
        };
        Ok((request, model))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::runner::follow::no_usable_report;

    #[test]
    fn should_word_a_grading_without_a_report_as_it_always_was() {
        assert_eq!(no_usable_report(NOUN), NO_USABLE_REPORT);
    }
}
