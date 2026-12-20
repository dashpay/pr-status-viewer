//! Calls about grading: handing a grading in, and asking for another.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, DecisionResponse, RegradeRequest, RegradeResponse, SubmitGradingRequest,
};
use decisions_core::edit::RuleError;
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
    /// Hands in a grading that did not come from a job. The decider and
    /// whoever filed the decision may: the same people whose computers
    /// would run its grading job. Core checks the report; the decision
    /// goes to its decider when core says it is ready.
    pub fn submit_grading(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: SubmitGradingRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::SubmitGrading::NAME)?;
        self.write(now, |ctx| {
            let held = ctx.find(decision)?;
            if !held.is_owner(&caller.login) {
                return Err(RuleError::NotAnOwner {
                    decider: held.decider.clone(),
                }
                .into());
            }
            check_grading_envelope(&request.model, request.read_at.len())?;
            let grading = Grading {
                report: request.report,
                model: request.model.trim().to_owned(),
                effort: request.effort,
                read_at: request.read_at,
                thread: request.thread,
                graded_at: now,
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
    /// is not put aside. A job is queued unless one is already waiting or
    /// running, in which case that job is the answer. The decision stays
    /// with its decider meanwhile.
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
