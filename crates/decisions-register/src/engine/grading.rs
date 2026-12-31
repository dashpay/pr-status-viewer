//! Calls about grading: handing a grading in, asking for another, and
//! cancelling one that waits.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, CancelGradingRequest, ChangeKind, DecisionResponse, ErrorCode, RegradeRequest,
    RegradeResponse, SubmitGradingRequest,
};
use decisions_core::event::Event;
use decisions_core::grading::Grading;
use decisions_core::ids::DecisionId;
use decisions_core::job::GradingJob;
use decisions_core::limits::{MAX_BRIEF_FIELD_CHARS, MAX_READ_AT, MAX_SHORT_REASON_CHARS, chars};
use decisions_core::port::{self, Endpoint};
use decisions_core::validate::Problem;

use super::{Caller, Register};
use crate::fail::{Fail, Run};
use crate::rows;

/// Checks what comes with a report and is not part of it: the model's
/// name and the "read at" list.
pub(crate) fn check_grading_envelope(model: &str, read_at_len: usize) -> Run<()> {
    let mut problems = Vec::new();
    if model.trim().is_empty() {
        problems.push(Problem::new("model", "The model's name is empty."));
    } else if chars(model) > MAX_BRIEF_FIELD_CHARS {
        problems.push(Problem::new(
            "model",
            format!(
                "The model's name is {} characters long; the most is {MAX_BRIEF_FIELD_CHARS}.",
                chars(model)
            ),
        ));
    }
    if read_at_len > MAX_READ_AT {
        problems.push(Problem::new(
            "readAt",
            format!("There are {read_at_len} \"read at\" references; the most is {MAX_READ_AT}."),
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(problems).into())
    }
}

impl Register {
    /// Hands in a grading that did not come from a job. Anyone signed in
    /// may, as anyone may ask for one; the grading says who handed it in
    /// and from which computer. Core checks the report; a decision not
    /// with its decider yet goes on to it.
    pub fn submit_grading(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: SubmitGradingRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::SubmitGrading::NAME)?;
        self.write(caller, now, |ctx| {
            ctx.find(decision)?;
            check_grading_envelope(&request.model, request.read_at.len())?;
            let grading = Grading {
                report: request.report,
                model: request.model.trim().to_owned(),
                effort: request.effort,
                read_at: request.read_at,
                thread: request.thread,
                graded_at: now,
                graded_by: Some(caller.graded_by()),
                asked_at: None,
            };
            ctx.accept_grading(decision, grading, &caller.actor())?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Asks for a decision to be graded: the first time, or again. Nothing
    /// else ever asks, so this is the only way a grading job is queued.
    /// Anyone signed in may ask while the decision waits for its answer and
    /// is not put aside, and the job is for the asker's own computers. A
    /// grading being made now, or a job that already waits for the asker,
    /// is the answer; a job that waits for someone else, or that failed,
    /// is replaced (see `Ctx::ask_for_grading`). The decision stays with
    /// its decider meanwhile.
    pub fn request_regrade(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: RegradeRequest,
        now: DateTime<Utc>,
    ) -> Result<RegradeResponse, ApiError> {
        caller.gate(port::RequestRegrade::NAME)?;
        self.write(caller, now, |ctx| {
            ctx.find(decision)?;
            let reason = short_reason(request.reason.as_deref())?;
            let job = ctx.ask_for_grading(decision, &caller.actor(), reason)?;
            Ok(RegradeResponse {
                decision: ctx.fresh_view(decision)?,
                job,
            })
        })
    }

    /// Cancels the grading of a decision that waits for a computer, so
    /// that no computer takes it: a job that is queued, one that failed,
    /// and one whose computer let its hold run out. The person whose
    /// computers would grade it may, and so may the decision's decider.
    /// A grading that a computer is making now is left to arrive, and a
    /// decision with no grading waiting is refused. The history says who
    /// cancelled it, and why when given. Asking again queues a new one.
    pub fn cancel_grading(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: CancelGradingRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::CancelGrading::NAME)?;
        self.write(caller, now, |ctx| {
            let decider = ctx.find(decision)?.decider.clone();
            let reason = short_reason(request.reason.as_deref())?;
            let jobs: Vec<GradingJob> = rows::work_of(ctx.conn, decision)?;
            let Some(mut job) = jobs.into_iter().find(|job| !job.is_finished()) else {
                return Err(Fail::refused(
                    ErrorCode::InvalidTransition,
                    format!("No grading of {decision} is waiting, so there is none to cancel."),
                ));
            };
            if caller.login != job.run_by && caller.login != decider {
                return Err(Fail::refused(
                    ErrorCode::NotAllowed,
                    format!(
                        "The grading of {decision} waits for a computer of {}. Only {} or the decider, {decider}, can cancel it.",
                        job.run_by, job.run_by
                    ),
                ));
            }
            if !job.is_waiting(now) {
                return Err(Fail::refused(
                    ErrorCode::InvalidTransition,
                    format!(
                        "A computer of {} is grading {decision} now, so it is not cancelled. Its grading arrives when it is done.",
                        job.run_by
                    ),
                ));
            }
            job.cancel(
                &format!("{} cancelled the grading.", caller.login),
                now,
            )?;
            rows::update_work(ctx.conn, &job)?;
            let actor = caller.actor();
            ctx.history(decision, ChangeKind::JobsChanged, |event| {
                Event::grading_cancelled(event, decision.clone(), actor.clone(), now, reason)
            })?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }
}

/// The reason that came with a call, trimmed. One that is too long for a
/// history line is refused.
fn short_reason(reason: Option<&str>) -> Run<Option<&str>> {
    let reason = reason.map(str::trim);
    if let Some(reason) = reason
        && chars(reason) > MAX_SHORT_REASON_CHARS
    {
        return Err(ApiError::invalid(vec![Problem::new(
            "reason",
            format!(
                "The reason is {} characters long; the most is {MAX_SHORT_REASON_CHARS}.",
                chars(reason)
            ),
        )])
        .into());
    }
    Ok(reason)
}
