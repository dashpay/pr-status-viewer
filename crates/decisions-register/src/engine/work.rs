//! Calls for the computers that carry work out: actions and grading jobs.
//! Core's claim rules decide who may take what and when; the engine adds
//! only that a piece of work is for the computers of one person.

use chrono::{DateTime, Utc};
use decisions_core::action::{Action, ActionKind, ActionResult};
use decisions_core::api::{
    ActionResponse, ActionsResponse, ApiError, ChangeKind, ClaimJobResponse, ClaimRequest,
    CompleteActionRequest, CompleteJobRequest, CompleteJobResponse, ErrorCode, FailRequest,
    JobResponse, JobsResponse, ListActionsQuery, ListJobsQuery,
};
use decisions_core::claim::{Claimant, lease};
use decisions_core::decision::Actor;
use decisions_core::edit::RuleError;
use decisions_core::event::{Event, EventKind};
use decisions_core::grading::{Grading, grader_input};
use decisions_core::ids::{ActionId, JobId, Login};
use decisions_core::job::{GradingJob, JobState, next_jobs};
use decisions_core::limits::{
    DEFAULT_ACTION_LEASE_SECONDS, DEFAULT_JOB_LEASE_SECONDS, MAX_GRADINGS_AT_ONCE,
};
use decisions_core::port::{self, Endpoint};

use super::grading::check_grading_envelope;
use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows;

/// Refuses work that is for another person's computers.
fn check_runner(run_by: &Login, caller: &Caller) -> Run<()> {
    if run_by == &caller.login {
        Ok(())
    } else {
        Err(Fail::refused(
            ErrorCode::NotAllowed,
            format!("This is for the computers of {run_by}."),
        ))
    }
}

impl Register {
    /// Lists the actions that are for the caller's computers: the ones the
    /// calling device could take right now (the default), or all of them.
    pub fn list_actions(
        &self,
        caller: &Caller,
        query: ListActionsQuery,
        now: DateTime<Utc>,
    ) -> Result<ActionsResponse, ApiError> {
        caller.gate(port::ListActions::NAME)?;
        self.read(caller, now, |ctx| {
            let mut actions: Vec<Action> = rows::work_for(ctx.conn, &caller.login)?;
            actions.retain(|action| ctx.find(&action.decision).is_ok());
            if query.claimable.unwrap_or(true) {
                actions.retain(|action| {
                    caller.device.as_ref().is_some_and(|device| {
                        action.can_claim(device, now)
                            && ctx
                                .find(&action.decision)
                                .is_ok_and(|decision| !decision.status.is_final())
                    })
                });
            }
            Ok(ActionsResponse { actions })
        })
    }

    /// Takes an action for the calling computer, or renews its hold.
    pub fn claim_action(
        &self,
        caller: &Caller,
        action: &ActionId,
        request: ClaimRequest,
        now: DateTime<Utc>,
    ) -> Result<ActionResponse, ApiError> {
        caller.gate(port::ClaimAction::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, computer) = caller.computer()?;
            let mut action = rows::action(ctx.conn, action)?;
            check_runner(&action.run_by, caller)?;
            ctx.find(&action.decision)?;
            let status = &ctx.find(&action.decision)?.status;
            if status.is_final() {
                // A closed decision runs nothing more.
                return Err(RuleError::Closed {
                    status: status.kind(),
                }
                .into());
            }
            action.claim(
                &Claimant {
                    device,
                    computer,
                    lease: lease(request.lease_seconds, DEFAULT_ACTION_LEASE_SECONDS),
                },
                now,
            )?;
            rows::update_work(ctx.conn, &action)?;
            ctx.notify(&action.decision, ChangeKind::ActionsChanged)?;
            Ok(ActionResponse { action })
        })
    }

    /// Records that an action ran. A started thread is noted on the link
    /// that held its brief. When every action of the decision has run, the
    /// decision is carried out, and done when nothing it blocks is left.
    pub fn complete_action(
        &self,
        caller: &Caller,
        action: &ActionId,
        request: CompleteActionRequest,
        now: DateTime<Utc>,
    ) -> Result<ActionResponse, ApiError> {
        caller.gate(port::CompleteAction::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut action = rows::action(ctx.conn, action)?;
            check_runner(&action.run_by, caller)?;
            ctx.find(&action.decision)?;
            action.complete(device, request.result.clone(), now)?;
            rows::update_work(ctx.conn, &action)?;
            let actor = caller.actor();
            if let (ActionKind::StartThread { link, .. }, ActionResult::ThreadStarted { thread }) =
                (&action.kind, request.result)
            {
                let mut decision = ctx.find(&action.decision)?.clone();
                // A link removed since the plan was made has nothing to
                // note the thread on; the work was started all the same.
                if decision.mark_work_started(link, thread, now).is_ok() {
                    ctx.put(decision)?;
                }
            }
            ctx.action_history(&action, &actor)?;
            ctx.carry_out_if_finished(&action.decision, &actor)?;
            Ok(ActionResponse { action })
        })
    }

    /// Records that an action was tried and did not work. It can be taken
    /// again.
    pub fn fail_action(
        &self,
        caller: &Caller,
        action: &ActionId,
        request: FailRequest,
        now: DateTime<Utc>,
    ) -> Result<ActionResponse, ApiError> {
        caller.gate(port::FailAction::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut action = rows::action(ctx.conn, action)?;
            check_runner(&action.run_by, caller)?;
            ctx.find(&action.decision)?;
            action.fail(device, &request.error, now)?;
            rows::update_work(ctx.conn, &action)?;
            ctx.action_history(&action, &caller.actor())?;
            Ok(ActionResponse { action })
        })
    }

    /// Lists the grading jobs that are for the caller's computers: the
    /// ones the calling device should take now, most important first and
    /// no more than it has room for (the default), or all of them.
    pub fn list_jobs(
        &self,
        caller: &Caller,
        query: ListJobsQuery,
        now: DateTime<Utc>,
    ) -> Result<JobsResponse, ApiError> {
        caller.gate(port::ListJobs::NAME)?;
        self.read(caller, now, |ctx| {
            let mut jobs: Vec<GradingJob> = rows::work_for(ctx.conn, &caller.login)?;
            jobs.retain(|job| ctx.find(&job.decision).is_ok());
            if !query.claimable.unwrap_or(true) {
                return Ok(JobsResponse { jobs });
            }
            let Some(device) = &caller.device else {
                return Ok(JobsResponse { jobs: Vec::new() });
            };
            let take = next_jobs(&jobs, &caller.login, device, &ctx.index(), now)
                .into_iter()
                .cloned()
                .collect();
            Ok(JobsResponse { jobs: take })
        })
    }

    /// Takes a grading job for the calling computer, or renews its hold.
    /// Answers with what the grader may see of the decision, which leaves
    /// out the author's pick. A computer holds at most two gradings at a
    /// time.
    pub fn claim_job(
        &self,
        caller: &Caller,
        job: &JobId,
        request: ClaimRequest,
        now: DateTime<Utc>,
    ) -> Result<ClaimJobResponse, ApiError> {
        caller.gate(port::ClaimJob::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, computer) = caller.computer()?;
            let mut job = rows::job(ctx.conn, job)?;
            check_runner(&job.run_by, caller)?;
            ctx.find(&job.decision)?;
            let renewal = matches!(&job.state, JobState::Claimed { claim } if &claim.device == device);
            if !renewal {
                let held = rows::work_for::<GradingJob>(ctx.conn, &caller.login)?
                    .iter()
                    .filter(|other| {
                        matches!(&other.state, JobState::Claimed { claim }
                            if &claim.device == device && !claim.is_expired(now))
                    })
                    .count();
                if held >= MAX_GRADINGS_AT_ONCE {
                    return Err(Fail::refused(
                        ErrorCode::InvalidTransition,
                        format!(
                            "This computer is already grading {held} decisions; the most at a time is {MAX_GRADINGS_AT_ONCE}."
                        ),
                    ));
                }
            }
            job.claim(
                &Claimant {
                    device,
                    computer,
                    lease: lease(request.lease_seconds, DEFAULT_JOB_LEASE_SECONDS),
                },
                now,
            )?;
            // The grader reads the code as it is now, and is the grader the
            // decision calls for now, at the effort it calls for now.
            ctx.sync_read_at(&job.decision, &caller.actor())?;
            if !renewal {
                let plan = ctx.find(&job.decision)?.grading_plan();
                job.grader = plan.grader;
                job.effort = plan.effort;
            }
            rows::update_work(ctx.conn, &job)?;
            ctx.notify(&job.decision, ChangeKind::JobsChanged)?;
            let graded = ctx.find(&job.decision)?;
            let input = grader_input(graded, &ctx.index_around(graded));
            Ok(ClaimJobResponse { job, input })
        })
    }

    /// Hands in the grading a job produced. Core checks the report first:
    /// one it refuses leaves the job held, for its computer to fail or to
    /// try again.
    pub fn complete_job(
        &self,
        caller: &Caller,
        job: &JobId,
        request: CompleteJobRequest,
        now: DateTime<Utc>,
    ) -> Result<CompleteJobResponse, ApiError> {
        caller.gate(port::CompleteJob::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut job = rows::job(ctx.conn, job)?;
            check_runner(&job.run_by, caller)?;
            ctx.find(&job.decision)?;
            check_grading_envelope(&request.model, request.read_at.len())?;
            let asked_at = job.created_at;
            job.complete(device, now)?;
            rows::update_work(ctx.conn, &job)?;
            let grading = Grading {
                report: request.report,
                model: request.model.trim().to_owned(),
                effort: job.effort,
                read_at: request.read_at,
                thread: request.thread,
                graded_at: now,
                graded_by: Some(caller.graded_by()),
                asked_at: Some(asked_at),
            };
            ctx.accept_grading(&job.decision, grading, &caller.actor())?;
            ctx.notify(&job.decision, ChangeKind::JobsChanged)?;
            Ok(CompleteJobResponse {
                decision: ctx.fresh_view(&job.decision)?,
                job,
            })
        })
    }

    /// Records that a grading job was tried and did not work. It can be
    /// taken again.
    pub fn fail_job(
        &self,
        caller: &Caller,
        job: &JobId,
        request: FailRequest,
        now: DateTime<Utc>,
    ) -> Result<JobResponse, ApiError> {
        caller.gate(port::FailJob::NAME)?;
        self.write(caller, now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut job = rows::job(ctx.conn, job)?;
            check_runner(&job.run_by, caller)?;
            ctx.find(&job.decision)?;
            job.fail(device, &request.error, now)?;
            rows::update_work(ctx.conn, &job)?;
            ctx.notify(&job.decision, ChangeKind::JobsChanged)?;
            Ok(JobResponse { job })
        })
    }
}

impl Ctx<'_> {
    /// Adds the line of history for an action that ran or failed.
    pub(crate) fn action_history(&mut self, action: &Action, actor: &Actor) -> Run<()> {
        let now = self.now;
        self.history(&action.decision, ChangeKind::ActionsChanged, |event| {
            Event::action_finished(event.clone(), action, actor.clone()).unwrap_or_else(|| {
                Event::new(
                    event,
                    action.decision.clone(),
                    actor.clone(),
                    now,
                    EventKind::StatusChanged,
                    format!("Changed: {}.", action.kind.label()),
                )
            })
        })?;
        Ok(())
    }
}
