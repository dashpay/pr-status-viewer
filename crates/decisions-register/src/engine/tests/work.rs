//! Actions: who may take one, leases, retries, and what the register
//! carries out itself.

use chrono::TimeDelta;
use decisions_core::action::{Action, ActionKind, ActionResult, ActionState};
use decisions_core::api::{
    ClaimRequest, CompleteActionRequest, ConfirmPlanRequest, Empty, ErrorCode, FailRequest,
    ListActionsQuery, ListEventsQuery, ListJobsQuery, ReplaceRequest,
};
use decisions_core::event::EventKind;
use decisions_core::ids::DecisionId;
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::status::Status;
use pretty_assertions::assert_eq;

use super::refused;
use crate::Register;
use crate::testing::*;

fn sent() -> CompleteActionRequest {
    CompleteActionRequest {
        result: ActionResult::Sent,
    }
}

/// A register with one decision, answered and confirmed, whose answer
/// messages a thread of ana's. Returns the action and the decision's id.
fn confirmed() -> (Register, Action, DecisionId) {
    let register = team();
    let mut filing = filing();
    filing.links = vec![NewLink::blocks(LinkTarget::Thread {
        thread: thread("t-waiting"),
    })];
    let graded = filed_and_graded(&register, "host", filing);
    let id = graded.decision.id.clone();
    decide(&register, &graded, "A", 20);
    let version = register
        .read_decision(&person("sam"), &id, at(20))
        .unwrap()
        .decision
        .decision
        .version;
    let mut actions = register
        .confirm_plan(
            &person("sam"),
            &id,
            ConfirmPlanRequest {
                expected_version: version,
            },
            at(21),
        )
        .unwrap()
        .actions;
    assert_eq!(actions.len(), 1);
    (register, actions.remove(0), id)
}

#[test]
fn should_refuse_a_claim_by_anyone_but_the_person_the_action_is_for() {
    let (register, action, _) = confirmed();
    assert_eq!(action.run_by, login("ana"));
    let error = refused(
        register.claim_action(&mac("bob"), &action.id, ClaimRequest::default(), at(22)),
        ErrorCode::NotAllowed,
    );
    assert_eq!(error.message, "This is for the computers of ana.");
    // Not even the decider's computer, and not a browser.
    refused(
        register.claim_action(&mac("sam"), &action.id, ClaimRequest::default(), at(22)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.claim_action(&person("ana"), &action.id, ClaimRequest::default(), at(22)),
        ErrorCode::NotAllowed,
    );
    assert!(
        register
            .list_actions(&mac("bob"), ListActionsQuery::default(), at(22))
            .unwrap()
            .actions
            .is_empty()
    );
    refused(
        register.claim_action(
            &mac("ana"),
            &"a_99".parse().unwrap(),
            ClaimRequest::default(),
            at(22),
        ),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_refuse_a_claim_while_another_computer_holds_the_action() {
    let (register, action, _) = confirmed();
    let held = register
        .claim_action(&mac("ana"), &action.id, ClaimRequest::default(), at(22))
        .unwrap();
    assert_eq!(held.action.attempts, 1);
    let laptop = on("ana", "laptop");
    let error = refused(
        register.claim_action(&laptop, &action.id, ClaimRequest::default(), at(23)),
        ErrorCode::InvalidTransition,
    );
    assert!(
        error.message.starts_with("Ana's mac-ana holds this until"),
        "{}",
        error.message
    );
    // It is not offered to the other computer either, and that computer
    // cannot report on it.
    assert!(
        register
            .list_actions(&laptop, ListActionsQuery::default(), at(23))
            .unwrap()
            .actions
            .is_empty()
    );
    refused(
        register.complete_action(&laptop, &action.id, sent(), at(23)),
        ErrorCode::NotAllowed,
    );
    // The holder renews: the same attempt, a later end.
    let renewed = register
        .claim_action(&mac("ana"), &action.id, ClaimRequest::default(), at(25))
        .unwrap();
    assert_eq!(renewed.action.attempts, 1);
    let ActionState::Claimed { claim } = &renewed.action.state else {
        panic!("claimed");
    };
    assert_eq!(claim.claimed_at, at(25));
    assert_eq!(claim.expires_at, at(35));
}

#[test]
fn should_let_another_computer_take_an_action_whose_lease_ran_out() {
    let (register, action, id) = confirmed();
    register
        .claim_action(
            &mac("ana"),
            &action.id,
            ClaimRequest {
                lease_seconds: Some(60),
            },
            at(22),
        )
        .unwrap();
    let laptop = on("ana", "laptop");
    // One second before the lease ends it is still held.
    refused(
        register.claim_action(
            &laptop,
            &action.id,
            ClaimRequest::default(),
            at(23) - TimeDelta::seconds(1),
        ),
        ErrorCode::InvalidTransition,
    );
    let taken = register
        .claim_action(&laptop, &action.id, ClaimRequest::default(), at(23))
        .unwrap();
    assert_eq!(taken.action.attempts, 2);
    // The computer that went away no longer holds it.
    refused(
        register.complete_action(&mac("ana"), &action.id, sent(), at(24)),
        ErrorCode::NotAllowed,
    );
    let done = register
        .complete_action(&laptop, &action.id, sent(), at(24))
        .unwrap();
    assert!(done.action.is_done());
    // A done action never runs again.
    refused(
        register.claim_action(&laptop, &action.id, ClaimRequest::default(), at(25)),
        ErrorCode::InvalidTransition,
    );
    let decision = register.read_decision(&person("sam"), &id, at(25)).unwrap();
    assert_eq!(decision.decision.decision.status, Status::Done);
}

#[test]
fn should_offer_a_failed_action_again() {
    let (register, action, id) = confirmed();
    refused(
        register.fail_action(
            &mac("ana"),
            &action.id,
            FailRequest {
                error: "Not claimed yet.".to_owned(),
            },
            at(22),
        ),
        ErrorCode::InvalidTransition,
    );
    register
        .claim_action(&mac("ana"), &action.id, ClaimRequest::default(), at(22))
        .unwrap();
    let failed = register
        .fail_action(
            &mac("ana"),
            &action.id,
            FailRequest {
                error: "T3 Code did not answer.".to_owned(),
            },
            at(23),
        )
        .unwrap();
    assert!(matches!(failed.action.state, ActionState::Failed { .. }));
    let history = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::ActionFailed),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(
        history.items[0].event.summary,
        "Could not message a thread: T3 Code did not answer."
    );
    // The decision is not carried out while an action has not run.
    let decision = register.read_decision(&person("sam"), &id, at(23)).unwrap();
    assert_eq!(decision.decision.decision.status, Status::Decided);
    let offered = register
        .list_actions(&mac("ana"), ListActionsQuery::default(), at(24))
        .unwrap()
        .actions;
    assert_eq!(offered.len(), 1);
    let retried = register
        .claim_action(&mac("ana"), &action.id, ClaimRequest::default(), at(24))
        .unwrap();
    assert_eq!(retried.action.attempts, 2);
    register
        .complete_action(&mac("ana"), &action.id, sent(), at(25))
        .unwrap();
    // Everything in any state, on request.
    let all = register
        .list_actions(
            &person("ana"),
            ListActionsQuery {
                claimable: Some(false),
            },
            at(26),
        )
        .unwrap()
        .actions;
    assert_eq!(all.len(), 1);
    assert!(all[0].is_done());
}

#[test]
fn should_release_a_waiting_decision_when_the_plan_is_confirmed() {
    let register = team();
    let first = filed_and_graded(&register, "one", filing());
    let mut second = filing();
    second.links = vec![NewLink::blocked_by(LinkTarget::Decision {
        decision: first.decision.id.clone(),
    })];
    let second = filed_and_graded(&register, "two", second);
    assert_eq!(second.decision.status, Status::NeedsYou);
    let first_now = register
        .read_decision(&person("sam"), &first.decision.id, at(11))
        .unwrap()
        .decision;
    assert_eq!(first_now.frees.decisions, 1);

    let actions = decide(&register, &first_now, "A", 20);
    assert_eq!(actions.len(), 1);
    assert_eq!(
        actions[0].kind,
        ActionKind::ReleaseDecision {
            target: second.decision.id.clone()
        }
    );
    // Not released before the decider confirms.
    let waiting = register
        .read_decision(&person("sam"), &second.decision.id, at(20))
        .unwrap();
    assert_eq!(waiting.decision.decision.status, Status::NeedsYou);

    let version = register
        .read_decision(&person("sam"), &first.decision.id, at(20))
        .unwrap()
        .decision
        .decision
        .version;
    let confirmed = register
        .confirm_plan(
            &person("sam"),
            &first.decision.id,
            ConfirmPlanRequest {
                expected_version: version,
            },
            at(21),
        )
        .unwrap();
    // The register ran the release itself: no computer is needed.
    assert_eq!(
        confirmed.actions[0].state,
        ActionState::Done {
            result: ActionResult::Released,
            at: at(21),
        }
    );
    let first_done = register
        .read_decision(&person("sam"), &first.decision.id, at(22))
        .unwrap();
    assert_eq!(first_done.decision.decision.status, Status::Done);
    // The decision that waited has a line of history and stays with its
    // decider; nothing is queued to grade it again.
    let released = register
        .read_decision(&person("sam"), &second.decision.id, at(22))
        .unwrap();
    assert_eq!(released.decision.decision.status, Status::NeedsYou);
    let history = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                decision: Some(second.decision.id.clone()),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    let summaries: Vec<&str> = history
        .items
        .iter()
        .map(|entry| entry.event.summary.as_str())
        .collect();
    assert_eq!(summaries[0], "No longer waits on D-1, which was answered.");
    let unfinished = register
        .list_jobs(
            &mac("ana"),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(22),
        )
        .unwrap()
        .jobs
        .into_iter()
        .filter(|job| !job.is_finished())
        .count();
    assert_eq!(unfinished, 0);
}

#[test]
fn should_carry_out_an_answer_that_runs_nothing_as_soon_as_it_is_confirmed() {
    let register = team();
    let graded = filed_and_graded(&register, "host", filing());
    let id = graded.decision.id.clone();
    assert!(decide(&register, &graded, "A", 20).is_empty());
    let decided = register.read_decision(&person("sam"), &id, at(20)).unwrap();
    assert_eq!(decided.decision.decision.status, Status::Decided);
    let confirm = ConfirmPlanRequest {
        expected_version: decided.decision.decision.version,
    };
    // An old version is refused here too.
    refused(
        register.confirm_plan(
            &person("sam"),
            &id,
            ConfirmPlanRequest {
                expected_version: 1,
            },
            at(21),
        ),
        ErrorCode::VersionConflict,
    );
    let confirmed = register
        .confirm_plan(&person("sam"), &id, confirm, at(21))
        .unwrap();
    assert!(confirmed.actions.is_empty());
    let done = register.read_decision(&person("sam"), &id, at(22)).unwrap();
    assert_eq!(done.decision.decision.status, Status::Done);
    refused(
        register.confirm_plan(
            &person("sam"),
            &id,
            ConfirmPlanRequest {
                expected_version: done.decision.decision.version,
            },
            at(23),
        ),
        ErrorCode::InvalidTransition,
    );
    // A decision that has no answer has nothing to confirm.
    let open = file(&register, &mac("ana"), "other", filing(), 30);
    refused(
        register.confirm_plan(
            &person("sam"),
            &open.decision.id,
            ConfirmPlanRequest {
                expected_version: open.decision.version,
            },
            at(31),
        ),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_run_nothing_more_for_a_decision_that_was_replaced() {
    let (register, action, id) = confirmed();
    let other = file(&register, &mac("ana"), "other", filing(), 22);
    let version = register
        .read_decision(&person("sam"), &id, at(22))
        .unwrap()
        .decision
        .decision
        .version;
    register
        .replace(
            &person("sam"),
            &id,
            ReplaceRequest {
                expected_version: version,
                by: other.decision.id.clone(),
                reason: None,
                thread: None,
            },
            at(23),
        )
        .unwrap();
    assert!(
        register
            .list_actions(&mac("ana"), ListActionsQuery::default(), at(24))
            .unwrap()
            .actions
            .is_empty()
    );
    refused(
        register.claim_action(&mac("ana"), &action.id, ClaimRequest::default(), at(24)),
        ErrorCode::InvalidTransition,
    );
    // The action is still listed with its decision.
    let listed = register
        .list_decision_actions(&person("sam"), &id, Empty {}, at(25))
        .unwrap();
    assert_eq!(listed.actions.len(), 1);
}
