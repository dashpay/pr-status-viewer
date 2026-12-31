//! Calls about the answer: what it would run, recording it, and the
//! decider's "confirm once".

use chrono::{DateTime, Utc};
use decisions_core::action::{
    Action, ActionKind, ActionPlan, ActionResult, ActionState, PlannedAction, plan_actions,
};
use decisions_core::api::{
    ActionsResponse, ApiError, ChangeKind, ConfirmPlanRequest, Empty, ErrorCode, PlanResponse,
    PreviewPlanRequest, RecordOutcomeRequest, RecordOutcomeResponse,
};
use decisions_core::claim::{ClaimError, Claimant, lease};
use decisions_core::decision::Actor;
#[cfg(doc)]
use decisions_core::decision::Decision;
use decisions_core::edit::RuleError;
use decisions_core::event::{Event, EventKind};
use decisions_core::ids::{ActionId, DecisionId};
use decisions_core::limits::DEFAULT_ACTION_LEASE_SECONDS;
use decisions_core::outcome::RecordedByAgent;
use decisions_core::port::{self, Endpoint};
use decisions_core::status::Status;
use decisions_core::validate::answer_problems;

use super::{Caller, Ctx, Register, register_device};
use crate::fail::{Fail, Run};
use crate::rows::{self, Numbered};

impl Register {
    /// Says what an answer would run, and changes nothing.
    pub fn preview_plan(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: PreviewPlanRequest,
        now: DateTime<Utc>,
    ) -> Result<PlanResponse, ApiError> {
        caller.gate(port::PreviewPlan::NAME)?;
        self.read(caller, now, |ctx| {
            let held = ctx.find(decision)?;
            let problems = answer_problems(held, &request.answer, request.note.as_deref());
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            let plan = plan_actions(
                held,
                &request.answer,
                request.note.as_deref(),
                &ctx.index_around(held),
            );
            Ok(PlanResponse {
                summary: plan.summary(&request.answer),
                plan,
            })
        })
    }

    /// Records the decider's answer. Core checks that the caller is the
    /// decider and plans what the answer runs; those actions are stored
    /// awaiting confirmation, and nothing runs until the decider confirms.
    ///
    /// Whether an agent records it is read from the caller's device alone,
    /// whatever the request names: core then holds it to an agent's limits
    /// ([`Decision::record_outcome_by_agent`]: only a decision that its own
    /// person decides and nobody else reads, with the person's own words)
    /// and marks the answer. What it plans waits for the person all the
    /// same: `confirmPlan` is closed to an agent's device.
    pub fn record_outcome(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: RecordOutcomeRequest,
        now: DateTime<Utc>,
    ) -> Result<RecordOutcomeResponse, ApiError> {
        caller.gate(port::RecordOutcome::NAME)?;
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(request.expected_version)?;
            let note = request.note.as_deref();
            if caller.is_agent() {
                let agent = RecordedByAgent {
                    computer: caller.computer.clone(),
                    thread: request.thread,
                    person_said: request.person_said.unwrap_or_default(),
                };
                changed.record_outcome_by_agent(request.answer, note, &caller.login, agent, now)?;
            } else if request.trusted_grading {
                // A person's own answer carries no agent mark, whatever was sent.
                changed.record_trusted_outcome(request.answer, note, &caller.login, now)?;
            } else {
                // A person's own answer carries no agent mark, whatever was sent.
                changed.record_outcome(request.answer, note, &caller.login, now)?;
            }
            let Some(outcome) = changed.outcome.clone() else {
                return Err(Fail::Corrupt("an answer that was not kept".to_owned()));
            };
            ctx.put(changed)?;

            let decided = ctx.find(decision)?.clone();
            let plan = plan_actions(
                &decided,
                &outcome.answer,
                outcome.note.as_deref(),
                &ctx.index_around(&decided),
            );
            let summary = plan.summary(&outcome.answer);
            let mut actions = Vec::with_capacity(plan.actions.len());
            for planned in plan.actions {
                let number = rows::next_number(ctx.conn, Numbered::Actions)?;
                let action = planned.into_action(
                    ctx.new_id("a", number, ActionId::parse)?,
                    decided.id.clone(),
                    now,
                );
                rows::insert_work(ctx.conn, number, &action)?;
                actions.push(action);
            }
            ctx.history(decision, ChangeKind::Decided, |event| {
                Event::decided(event, &decided, &outcome)
            })?;
            ctx.cancel_jobs(decision, "The decision was answered.")?;
            // A decision that must agree with this one keeps its grading,
            // which now shows as out of date; it is graded again only when
            // someone asks.
            Ok(RecordOutcomeResponse {
                decision: ctx.fresh_view(decision)?,
                actions,
                summary,
            })
        })
    }

    /// Lists the actions a decision's answer planned, oldest first.
    pub fn list_decision_actions(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        _request: Empty,
        now: DateTime<Utc>,
    ) -> Result<ActionsResponse, ApiError> {
        caller.gate(port::ListDecisionActions::NAME)?;
        self.read(caller, now, |ctx| {
            ctx.find(decision)?;
            Ok(ActionsResponse {
                actions: rows::work_of(ctx.conn, decision)?,
            })
        })
    }

    /// The decider's "confirm once": the planned actions may now be taken
    /// by the computers they are for. Releasing another decision needs no
    /// computer, so the register does that itself, here. A plan with
    /// nothing in it is carried out at once.
    pub fn confirm_plan(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: ConfirmPlanRequest,
        now: DateTime<Utc>,
    ) -> Result<ActionsResponse, ApiError> {
        caller.gate(port::ConfirmPlan::NAME)?;
        self.write(caller, now, |ctx| {
            let held = ctx.find(decision)?;
            if !held.is_decider(&caller.login) {
                return Err(RuleError::NotTheDecider {
                    decider: held.decider.clone(),
                }
                .into());
            }
            held.check_version(request.expected_version)?;
            match held.status {
                Status::Decided => {}
                Status::CarriedOut | Status::Done => {
                    return Err(ClaimError::AlreadyConfirmed.into());
                }
                _ => {
                    return Err(Fail::refused(
                        ErrorCode::InvalidTransition,
                        "The decision has no answer to confirm yet.",
                    ));
                }
            }
            let mut actions: Vec<Action> = rows::work_of(ctx.conn, decision)?;
            if !actions.is_empty()
                && actions
                    .iter()
                    .all(|action| action.state != ActionState::AwaitingConfirmation)
            {
                return Err(ClaimError::AlreadyConfirmed.into());
            }
            for action in &mut actions {
                if action.state == ActionState::AwaitingConfirmation {
                    action.confirm(now)?;
                    rows::update_work(ctx.conn, action)?;
                }
            }
            let actor = caller.actor();
            let plan = ActionPlan {
                actions: actions
                    .iter()
                    .map(|action| PlannedAction {
                        kind: action.kind.clone(),
                        run_by: action.run_by.clone(),
                    })
                    .collect(),
            };
            ctx.history(decision, ChangeKind::ActionsChanged, |event| {
                Event::plan_confirmed(event, decision, actor.clone(), now, &plan)
            })?;
            for action in &mut actions {
                if let ActionKind::ReleaseDecision { target } = &action.kind {
                    let target = target.clone();
                    ctx.release(decision, action, &target, &actor)?;
                }
            }
            ctx.carry_out_if_finished(decision, &actor)?;
            Ok(ActionsResponse { actions })
        })
    }
}

impl Ctx<'_> {
    /// Carries out a "release a decision" action: the action is taken and
    /// completed by the register itself, and the decision that waited, if
    /// this store holds it and it is still open, gets a line of history.
    /// It is not graded again unless someone asks.
    fn release(
        &mut self,
        source: &DecisionId,
        action: &mut Action,
        target: &DecisionId,
        actor: &Actor,
    ) -> Run<()> {
        let now = self.now;
        let device = register_device()?;
        action.claim(
            &Claimant {
                device: &device,
                computer: "the register",
                lease: lease(None, DEFAULT_ACTION_LEASE_SECONDS),
            },
            now,
        )?;
        action.complete(&device, ActionResult::Released, now)?;
        rows::update_work(self.conn, action)?;
        self.action_history(action, actor)?;

        let private = !self.held(source)?.is_the_teams();
        // The team is not told that a decision it may not read was answered.
        let waiting = self
            .find(target)
            .is_ok_and(|held| held.is_open() && !(private && held.is_the_teams()));
        if !waiting {
            // Not in this store, or answered or closed meanwhile: there is
            // nothing left to release, or nothing to say about it.
            return Ok(());
        }
        self.history(target, ChangeKind::Edited, |event| {
            Event::new(
                event,
                target.clone(),
                actor.clone(),
                now,
                EventKind::Updated,
                format!("No longer waits on {source}, which was answered."),
            )
        })?;
        Ok(())
    }
}
