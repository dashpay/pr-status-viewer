//! Calls about grading: handing a grading in, and asking for another.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, DecisionResponse, RegradeRequest, RegradeResponse, SubmitGradingRequest,
};
use decisions_core::grading::Grading;
use decisions_core::ids::DecisionId;
use decisions_core::limits::{MAX_BRIEF_FIELD_CHARS, MAX_READ_AT, MAX_SHORT_REASON_CHARS, chars};
use decisions_core::port::{self, Endpoint};
use decisions_core::validate::Problem;

use super::{Caller, Register};
use crate::fail::Run;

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
        self.write(now, |ctx| {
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
        self.write(now, |ctx| {
            ctx.find(decision)?;
            let reason = request.reason.as_deref().map(str::trim);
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
            let job = ctx.ask_for_grading(decision, &caller.actor(), reason)?;
            Ok(RegradeResponse {
                decision: ctx.fresh_view(decision)?,
                job,
            })
        })
    }
}
