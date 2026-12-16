//! Grading: a grading job is taken, a thread is started for it in the T3
//! project of the decision's repository, and what the thread returns is
//! handed in as the decision's grading.
//!
//! A job is never left hanging: once taken it ends as a grading handed in,
//! as a failure reported with one plain sentence, or as "no longer ours"
//! when the register says so. The thread of a job is remembered in the
//! state file, so a restart of the app does not lose a running grading.
//!
//! How the report is got. The thread is started without waiting for it (a
//! grading takes far longer than a command may hang), and is followed with
//! `t3 thread show`, which never prints the data a thread handed in. So,
//! once the thread has finished:
//!
//! 1. Its last message is read, which costs nothing. A JSON object in it
//!    that reads as core's `GradingReport` and passes core's own check of
//!    a report against the decision is the report.
//! 2. Otherwise the thread is asked ONCE to hand its report in again,
//!    unchanged, with `t3 thread send --output-schema --wait`, which
//!    prints what the thread hands in. That it was asked is written to the
//!    state file before the request is made, so neither a restart nor a
//!    later pass asks a thread twice. When this gives no report either,
//!    the job fails, saying so.

use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use decisions_client::{Hub, HubError};
use decisions_core::api::{
    ClaimJobResponse, ClaimRequest, CompleteJobRequest, ErrorCode, FailRequest,
};
use decisions_core::grading::GradingReport;
use decisions_core::ids::{JobId, ThreadId};
use decisions_core::job::{GradingJob, JobState};
use decisions_core::limits::MAX_GRADINGS_AT_ONCE;
use serde_json::Value;

use super::projects::{ProjectSource, for_repo};
use super::state::GradingRun;
use super::{
    GRADING_GIVE_UP, GRADING_RETRY_AFTER, MAX_ATTEMPTS, RENEW_WHEN_LEFT, Resubmission, Runner,
    brief,
};
use crate::config;
use crate::decisions::source::{AppSide, HubBuilder};
use crate::t3::actions::{
    ActFailure, REQUEST_OUTPUT_TIMEOUT, StartRequest, T3Actions, ThreadState,
};

/// How the failure of a job begins when its thread finished and no report
/// could be got from it. What was tried follows it.
pub(super) const NO_USABLE_REPORT: &str = "The grading thread finished without a usable report.";

/// What becomes of a grading in flight after one look at it.
enum Next {
    /// It goes on. The run as it is now.
    Keep(GradingRun),
    /// It ended, or is no longer this computer's.
    Forget,
}

/// Whether a thread was asked, in this run of the app, to hand its report
/// in again, and what came of it.
enum Asked {
    No,
    /// The request still waits for the thread.
    Waiting,
    /// What the thread handed in, or why there is nothing.
    Answered(Result<Value, ActFailure>),
}

/// The register could not be asked just now: the next pass looks again.
struct Later;

/// How long a thread that was asked to hand its report in again is given,
/// as the runner's clock counts.
fn resubmission_wait() -> TimeDelta {
    TimeDelta::from_std(REQUEST_OUTPUT_TIMEOUT).unwrap_or(GRADING_GIVE_UP)
}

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
                    // A request that is still out ends by itself, and its
                    // answer is then no longer wanted.
                    self.resubmissions().remove(job.as_str());
                    self.change(|state| state.gradings.retain(|held| held.job != job));
                }
            }
        }
    }

    async fn follow_grading(self: &Arc<Self>, hub: &Hub, run: GradingRun) -> Next {
        let now = self.clock.now();
        match self.resubmission(&run.job).await {
            Asked::No => {}
            // The request ends by itself, at its own time limit. Until
            // then the thread is not read: the hold on the job is kept.
            Asked::Waiting => return self.renew(hub, run, now).await,
            Asked::Answered(Ok(output)) => {
                return match serde_json::from_value::<GradingReport>(output) {
                    Ok(report) => self.hand_in(hub, run, report).await,
                    Err(error) => {
                        log::info!(
                            "decisions runner: thread {} of {} was asked to hand its report in again and handed in something else",
                            run.thread,
                            run.decision
                        );
                        self.fail_grading(
                            hub,
                            run,
                            format!(
                                "{NO_USABLE_REPORT} What it handed in when asked again is not a grading report: {error}."
                            ),
                        )
                        .await
                    }
                };
            }
            Asked::Answered(Err(failure)) => {
                log::info!(
                    "decisions runner: thread {} of {} was asked to hand its report in again and gave none",
                    run.thread,
                    run.decision
                );
                return self
                    .fail_grading(
                        hub,
                        run,
                        format!(
                            "{NO_USABLE_REPORT} It was asked once to hand the report in again: {}",
                            failure.message
                        ),
                    )
                    .await;
            }
        }
        match self.t3.thread_state(run.thread.as_str()).await {
            Ok(ThreadState::Finished { output }) => self.finished(hub, run, output, now).await,
            Ok(ThreadState::Failed { reason }) => {
                let why = match reason {
                    Some(reason) => format!("The grading thread failed: {reason}"),
                    None => "The grading thread failed or was stopped.".to_owned(),
                };
                self.fail_grading(hub, run, why).await
            }
            Ok(ThreadState::WaitingForUser) => {
                self.fail_grading(
                    hub,
                    run,
                    "The grading thread stopped to ask a question, and a grading has to run without one. Its thread is left as it is in T3 Code.".to_owned(),
                )
                .await
            }
            running_or_unknown => {
                if let Err(why) = running_or_unknown {
                    log::debug!(
                        "decisions runner: thread {} of {} could not be read: {why}",
                        run.thread,
                        run.decision
                    );
                }
                // Asked in an earlier run of the app, which did not live to
                // hear the answer: the thread is followed for as long as
                // the request would have waited, and not asked again.
                if run
                    .resubmission_asked_at
                    .is_some_and(|asked| now - asked >= resubmission_wait())
                {
                    return self
                        .fail_grading(
                            hub,
                            run,
                            format!(
                                "{NO_USABLE_REPORT} It was asked once to hand the report in again, and gave none in time."
                            ),
                        )
                        .await;
                }
                if now - run.started_at >= GRADING_GIVE_UP {
                    return self
                        .fail_grading(
                            hub,
                            run,
                            "The grading did not finish within two hours. Its thread is left as it is in T3 Code.".to_owned(),
                        )
                        .await;
                }
                self.renew(hub, run, now).await
            }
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
                .fail_grading(
                    hub,
                    run,
                    format!(
                        "{NO_USABLE_REPORT} It was asked once to hand the report in again, and PR Status was restarted before the answer came."
                    ),
                )
                .await;
        }
        self.ask_again(hub, run, now).await
    }

    /// The report in a finished thread's last message, when what was found
    /// there reads as a grading report AND passes core's own check of a
    /// report against the decision. `None` when it does not: nothing was
    /// found, it is not a report, or it does not fit the decision (it
    /// grades an option the decision does not have, say).
    async fn report_in_reply(
        &self,
        hub: &Hub,
        run: &GradingRun,
        reply: Option<Value>,
    ) -> Result<Option<GradingReport>, Later> {
        let Some(report) =
            reply.and_then(|found| serde_json::from_value::<GradingReport>(found).ok())
        else {
            return Ok(None);
        };
        match hub.read(&run.decision).await {
            Ok(read) => Ok(report
                .problems(&read.decision.decision)
                .is_empty()
                .then_some(report)),
            // The register will not show the decision, so there is nothing
            // to check the report against here. Handing it in gets the
            // register's own word on the report and on the job.
            Err(HubError::Api(_)) => Ok(Some(report)),
            Err(_) => Err(Later),
        }
    }

    /// Asks a finished thread, once, to hand its report in again.
    ///
    /// The request waits for the run it starts, for up to
    /// [`REQUEST_OUTPUT_TIMEOUT`]. Every other T3 Code call of a pass is
    /// made in line, one after the other, and nothing else of the runner
    /// moves while one is out: fine for a read (20 s at most) or a start
    /// (three minutes), but a quarter of an hour in line would hold up
    /// every action and every other grading. So this one call runs as a
    /// task of its own. The task holds no lock, the pass goes on at once,
    /// and a later pass picks the answer up ([`Self::resubmission`]); the
    /// task wakes the runner when the answer is there.
    ///
    /// That the thread was asked is written to the state file BEFORE the
    /// request is made. Should the app stop in between, the thread was
    /// never asked and its job fails; it is not asked twice.
    async fn ask_again(
        self: &Arc<Self>,
        hub: &Hub,
        mut run: GradingRun,
        now: DateTime<Utc>,
    ) -> Next {
        let schema = match brief::schema_file(&self.cache_dir) {
            Ok(schema) => schema,
            Err(why) => {
                let why = format!(
                    "{NO_USABLE_REPORT} It could not be asked to hand the report in again. {why}"
                );
                return self.fail_grading(hub, run, why).await;
            }
        };
        // Made here from the settings as they are now, and used by the
        // task at once. The switch was turned off during this pass: nothing
        // is asked and nothing is noted.
        let Some(permit) = self.permit() else {
            return Next::Keep(run);
        };
        run.resubmission_asked_at = Some(now);
        self.change(|state| {
            if let Some(held) = state.gradings.iter_mut().find(|held| held.job == run.job) {
                held.resubmission_asked_at = Some(now);
            }
        });
        log::info!(
            "decisions runner: thread {} of {} finished without a usable report in its last message; asked it once to hand the report in again (job {})",
            run.thread,
            run.decision,
            run.job
        );
        let runner = Arc::clone(self);
        let thread = run.thread.clone();
        let task = tokio::spawn(async move {
            let answer = runner
                .t3
                .request_output(
                    &permit,
                    thread.as_str(),
                    &schema,
                    brief::HAND_IN_AGAIN,
                    REQUEST_OUTPUT_TIMEOUT,
                )
                .await;
            runner.wake.notify_one();
            answer
        });
        self.resubmissions()
            .insert(run.job.as_str().to_owned(), Resubmission::Waiting(task));
        Next::Keep(run)
    }

    /// What came of asking the thread of `job` to hand its report in
    /// again, when it was asked in this run of the app. An answer is kept
    /// until the job has ended ([`Self::follow_gradings`] drops it then),
    /// so that a report the register could not take just now is handed in
    /// on a later pass.
    async fn resubmission(&self, job: &JobId) -> Asked {
        let held = self.resubmissions().remove(job.as_str());
        let answer = match held {
            None => return Asked::No,
            Some(Resubmission::Waiting(task)) if !task.is_finished() => {
                self.resubmissions()
                    .insert(job.as_str().to_owned(), Resubmission::Waiting(task));
                return Asked::Waiting;
            }
            Some(Resubmission::Waiting(task)) => task.await.unwrap_or_else(|_| {
                Err(ActFailure::unclear(
                    "The request stopped before T3 Code answered.",
                ))
            }),
            Some(Resubmission::Answered(answer)) => answer,
        };
        self.resubmissions().insert(
            job.as_str().to_owned(),
            Resubmission::Answered(answer.clone()),
        );
        Asked::Answered(answer)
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
            // The register could not be reached: try again on the next pass.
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
            // The register could not be reached. The report is still there
            // for a later pass: in the thread's last message, or, when it
            // was handed in again, in what the runner keeps of that answer.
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
                        "decisions runner: started grading thread {thread} for {} (job {}, effort {})",
                        job.decision,
                        job.id,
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
        let (provider, model) = config::grader(&self.settings());
        let request = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: brief::title(&input.id, &input.question),
            provider,
            model: model.clone(),
            // High or xhigh, as core's type allows and nothing else.
            effort: claimed.job.effort.as_str().to_owned(),
            worktree: base.clone(),
            output_schema: Some(brief::schema_file(&self.cache_dir)?),
            message: brief::render(input, repo, &base)?,
        };
        Ok((request, model))
    }
}
