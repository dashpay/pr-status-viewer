//! An agent closes a decision in its person's name: which ones it may
//! close, what the record and the history say, and what closing sets off.

use decisions_core::api::{
    ApiError, ChangeEvent, ChangeKind, ClaimRequest, DecisionResponse, DecisionView, DeferRequest,
    DeviceKind, ErrorCode, ListActionsQuery, ListEventsQuery, ListJobsQuery, NotADecisionRequest,
    RegradeRequest, ReplaceRequest, ResumeRequest, WithdrawRequest,
};
use decisions_core::decision::{Actor, ClosedByAgent};
use decisions_core::event::{Event, EventKind};
use decisions_core::ids::DecisionId;
use decisions_core::job::JobState;
use decisions_core::link::{LinkTarget, NewLink, ThreadEffort, WorkBrief};
use decisions_core::status::{DeferUntil, Status};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

const WHY: &str = "The release shipped without it.";

/// `name`'s tool for agents: a token of theirs, of the agent kind.
fn tool(name: &str) -> Caller {
    on(name, &format!("tool-{name}")).with_kind(DeviceKind::Agent)
}

/// The three ways to close a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Withdraw,
    NotADecision,
    /// Replaced by the decision with this id.
    Replace(&'static str),
}

const WAYS: [Way; 3] = [Way::Withdraw, Way::NotADecision, Way::Replace("D-1")];

impl Way {
    fn status(self) -> Status {
        match self {
            Way::Withdraw => Status::Withdrawn,
            Way::NotADecision => Status::NotADecision,
            Way::Replace(by) => Status::Replaced { by: did(by) },
        }
    }

    fn kind(self) -> EventKind {
        match self {
            Way::Withdraw => EventKind::Withdrawn,
            Way::NotADecision => EventKind::NotADecision,
            Way::Replace(_) => EventKind::Replaced,
        }
    }
}

/// Closes a decision this way, from the thread `thr_1`.
fn close(
    register: &Register,
    caller: &Caller,
    id: &DecisionId,
    way: Way,
    expected_version: u64,
    reason: Option<&str>,
    minute: i64,
) -> Result<DecisionResponse, ApiError> {
    let reason = reason.map(str::to_owned);
    let thread = Some(thread("thr_1"));
    let now = at(minute);
    match way {
        Way::Withdraw => register.withdraw(
            caller,
            id,
            WithdrawRequest {
                expected_version,
                reason,
                thread,
            },
            now,
        ),
        Way::NotADecision => register.mark_not_a_decision(
            caller,
            id,
            NotADecisionRequest {
                expected_version,
                reason,
                thread,
            },
            now,
        ),
        Way::Replace(by) => register.replace(
            caller,
            id,
            ReplaceRequest {
                expected_version,
                by: did(by),
                reason,
                thread,
            },
            now,
        ),
    }
}

fn read(register: &Register, id: &DecisionId) -> DecisionView {
    register
        .read_decision(&person("bob"), id, at(50))
        .unwrap()
        .decision
}

fn last_event(register: &Register, id: &DecisionId, kind: EventKind) -> Event {
    register
        .list_events(
            &person("bob"),
            ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(kind),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items
        .remove(0)
        .event
}

#[test]
fn should_let_an_agent_close_its_persons_open_decision_and_say_so() {
    for way in WAYS {
        let register = team();
        file(&register, &mac("ana"), "other", filing(), 0);
        let open = file(&register, &mac("ana"), "host", filing(), 0);
        let id = open.decision.id.clone();
        let closed = close(
            &register,
            &tool("sam"),
            &id,
            way,
            open.decision.version,
            Some("  The release shipped without it. "),
            5,
        )
        .unwrap()
        .decision
        .decision;
        assert_eq!(closed.status, way.status());
        assert_eq!(closed.version, open.decision.version + 1);
        assert_eq!(closed.outcome, None);
        // The device is the one whose token made the call.
        let mark = ClosedByAgent {
            computer: Some("sam's tool-sam".to_owned()),
            thread: Some(thread("thr_1")),
            reason: WHY.to_owned(),
        };
        assert_eq!(closed.closed_by_agent, Some(mark.clone()));
        // It is kept, and everybody reads it.
        assert_eq!(
            read(&register, &id).decision.closed_by_agent,
            Some(mark),
            "{way:?}"
        );
        let event = last_event(&register, &id, way.kind());
        assert_eq!(event.who, Actor::thread(login("sam"), thread("thr_1")));
        assert!(
            event
                .summary
                .ends_with(", through an agent on sam's tool-sam. The release shipped without it."),
            "{}",
            event.summary
        );
        assert_eq!(event.detail.unwrap()["reason"], WHY);
    }
}

#[test]
fn should_refuse_an_agent_a_decision_that_waits_on_somebody_else() {
    let register = team();
    file(&register, &mac("ana"), "other", filing(), 0);
    // Ana's tool filed it, and sam decides it.
    let open = file(&register, &tool("ana"), "host", filing(), 0);
    let id = open.decision.id.clone();
    let version = open.decision.version;
    for way in WAYS {
        for who in ["ana", "bob"] {
            // An admin's token is refused as well.
            for caller in [tool(who), tool(who).with_admin()] {
                let error = refused(
                    close(&register, &caller, &id, way, version, Some(WHY), 5),
                    ErrorCode::NotTheDecider,
                );
                assert_eq!(
                    error.message,
                    "An agent can close only a decision that is its own person's to answer, and this one is sam's."
                );
            }
        }
    }
    assert_eq!(read(&register, &id).decision, open.decision);
    // Ana herself may take back what she filed.
    let own = close(&register, &mac("ana"), &id, Way::Withdraw, version, None, 6).unwrap();
    assert_eq!(own.decision.decision.status, Status::Withdrawn);
}

#[test]
fn should_refuse_an_agent_an_answered_decision() {
    let register = team();
    file(&register, &mac("ana"), "other", filing(), 0);
    let mut asked = filing();
    asked.links = vec![NewLink::blocks(LinkTarget::Thread {
        thread: thread("t-waiting"),
    })];
    let open = file(&register, &mac("ana"), "host", asked, 0);
    let id = open.decision.id.clone();
    decide(&register, &open, "A", 5);
    let answered = read(&register, &id);
    assert_eq!(answered.decision.status, Status::Decided);
    let version = answered.decision.version;
    for way in WAYS {
        let error = refused(
            close(&register, &tool("sam"), &id, way, version, Some(WHY), 6),
            ErrorCode::NotAllowed,
        );
        assert_eq!(
            error.message,
            "An agent cannot close a decision that has been answered: this one is \"Decided\"."
        );
    }
    assert_eq!(read(&register, &id).decision, answered.decision);
    // Sam may still say that another one took its place.
    close(
        &register,
        &mac("sam"),
        &id,
        Way::Replace("D-1"),
        version,
        None,
        7,
    )
    .unwrap();
}

#[test]
fn should_refuse_an_agent_a_stale_version_and_a_close_without_a_reason() {
    let register = team();
    file(&register, &mac("ana"), "other", filing(), 0);
    let open = file(&register, &mac("ana"), "host", filing(), 0);
    let id = open.decision.id.clone();
    let read_at = open.decision.version;
    // Ana adds an option after the agent looked.
    register
        .add_option(
            &mac("ana"),
            &id,
            decisions_core::api::AddOptionRequest {
                expected_version: read_at,
                option: option("C"),
            },
            at(2),
        )
        .unwrap();
    let now = read(&register, &id);
    for way in WAYS {
        let error = refused(
            close(&register, &tool("sam"), &id, way, read_at, Some(WHY), 5),
            ErrorCode::VersionConflict,
        );
        assert_eq!(error.current_version, Some(now.decision.version));
        for reason in [None, Some(""), Some("  \n ")] {
            let error = refused(
                close(
                    &register,
                    &tool("sam"),
                    &id,
                    way,
                    now.decision.version,
                    reason,
                    5,
                ),
                ErrorCode::InvalidInput,
            );
            assert_eq!(error.problems.len(), 1);
            assert_eq!(error.problems[0].field, "reason");
        }
        let long = "x".repeat(501);
        refused(
            close(
                &register,
                &tool("sam"),
                &id,
                way,
                now.decision.version,
                Some(&long),
                5,
            ),
            ErrorCode::InvalidInput,
        );
    }
    // A replacement has to be there.
    refused(
        close(
            &register,
            &tool("sam"),
            &id,
            Way::Replace("D-99"),
            now.decision.version,
            Some(WHY),
            5,
        ),
        ErrorCode::NotFound,
    );
    assert_eq!(read(&register, &id).decision, now.decision);
}

#[test]
fn should_never_mark_what_a_person_closes_whatever_the_request_says() {
    for way in WAYS {
        let register = team();
        file(&register, &mac("ana"), "other", filing(), 0);
        let open = file(&register, &mac("ana"), "host", filing(), 0);
        let id = open.decision.id.clone();
        // The request names a thread. The device is sam's own, or a
        // browser: no mark, no thread, and no reason needed.
        let who = if way == Way::Withdraw {
            person("sam")
        } else {
            mac("sam")
        };
        let closed = close(&register, &who, &id, way, open.decision.version, None, 5)
            .unwrap()
            .decision
            .decision;
        assert_eq!(closed.status, way.status());
        assert_eq!(closed.closed_by_agent, None);
        let event = last_event(&register, &id, way.kind());
        assert_eq!(event.who, Actor::person(login("sam")));
        assert!(!event.summary.contains("agent"), "{}", event.summary);
        assert_eq!(event.detail, None);
    }
    // A person may give a reason for a replacement too.
    let register = team();
    file(&register, &mac("ana"), "other", filing(), 0);
    let open = file(&register, &mac("ana"), "host", filing(), 0);
    let id = open.decision.id.clone();
    let way = Way::Replace("D-1");
    let version = open.decision.version;
    close(&register, &mac("sam"), &id, way, version, Some(WHY), 5).unwrap();
    assert_eq!(
        last_event(&register, &id, EventKind::Replaced).summary,
        "Replaced by D-1. The release shipped without it."
    );
}

#[test]
fn should_set_off_nothing_but_the_end_of_a_grading_when_an_agent_closes_one() {
    // It holds up a thread, a pull request, an issue and work to start:
    // everything an answer would message, comment on or start.
    let register = team();
    let mut asked = filing();
    asked.links = vec![
        NewLink::blocks(LinkTarget::Thread {
            thread: thread("t-waiting"),
        }),
        NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7)),
        NewLink::blocks(LinkTarget::Issue {
            repo: repo("dashpay/platform"),
            number: 8,
        }),
        NewLink::blocks(LinkTarget::Work {
            brief: WorkBrief {
                title: "Set the host up".to_owned(),
                t3_project: "/Users/sam/src/platform".to_owned(),
                base_branch: "master".to_owned(),
                provider: "claudeAgent".to_owned(),
                model: "claude-opus-5-6".to_owned(),
                effort: ThreadEffort::High,
                prompt: "Set the host up, then open a pull request.".to_owned(),
            },
            started: None,
        }),
    ];
    let open = file(&register, &mac("ana"), "host", asked, 0);
    let id = open.decision.id.clone();
    register
        .request_regrade(&mac("sam"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    let before = register.latest_seq().unwrap();
    let version = read(&register, &id).decision.version;
    close(
        &register,
        &tool("sam"),
        &id,
        Way::Withdraw,
        version,
        Some(WHY),
        5,
    )
    .unwrap();

    // No action was planned for anybody's computer.
    for who in ["sam", "ana"] {
        let actions = register
            .list_actions(
                &mac(who),
                ListActionsQuery {
                    claimable: Some(false),
                },
                at(6),
            )
            .unwrap()
            .actions;
        assert_eq!(actions, Vec::new(), "{who}");
    }
    // The grading that waited is cancelled, and nobody can take it.
    let jobs = register
        .list_jobs(
            &mac("sam"),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(6),
        )
        .unwrap()
        .jobs;
    assert_eq!(jobs.len(), 1);
    assert!(matches!(jobs[0].state, JobState::Cancelled { .. }));
    refused(
        register.claim_job(&mac("sam"), &jobs[0].id, ClaimRequest::default(), at(6)),
        ErrorCode::InvalidTransition,
    );
    // What is announced is about this decision alone.
    let changes: Vec<ChangeKind> = register
        .changes_after(before, 100)
        .unwrap()
        .into_iter()
        .map(|change| match change.event {
            ChangeEvent::Decision {
                decision, change, ..
            } => {
                assert_eq!(decision, id);
                change
            }
            other => panic!("closing announced {other:?}"),
        })
        .collect();
    assert!(changes.contains(&ChangeKind::StatusChanged), "{changes:?}");
    assert!(changes.contains(&ChangeKind::JobsChanged), "{changes:?}");
}

#[test]
fn should_let_an_agent_close_a_whole_backlog_in_one_sitting() {
    // There is no daily limit: what a person asks to have cleaned up is
    // often dozens of decisions.
    let register = team();
    for number in 0..60 {
        let name = format!("backlog-{number}");
        let open = file(&register, &mac("ana"), &name, filing(), 0);
        close(
            &register,
            &tool("sam"),
            &open.decision.id,
            Way::Withdraw,
            open.decision.version,
            Some(WHY),
            5,
        )
        .unwrap();
    }
}

#[test]
fn should_hold_an_agent_to_the_same_limits_on_a_local_register() {
    let register = local();
    let agent = tool("sam");
    let filed = |name: &str, filing| file(&register, &agent, name, filing, 0).decision;
    let first = filed("one", restricted_filing());
    let id = first.id.clone();
    assert_eq!(id, did("L-1"));
    refused(
        close(
            &register,
            &agent,
            &id,
            Way::Withdraw,
            first.version,
            None,
            5,
        ),
        ErrorCode::InvalidInput,
    );
    let closed = close(
        &register,
        &agent,
        &id,
        Way::Withdraw,
        first.version,
        Some(WHY),
        5,
    )
    .unwrap()
    .decision
    .decision;
    assert_eq!(closed.status, Status::Withdrawn);
    assert_eq!(
        closed.closed_by_agent.unwrap().thread,
        Some(thread("thr_1"))
    );

    // One for ana is not sam's agent's to close, here either.
    let mut anas = restricted_filing();
    anas.decider = Some(login("ana"));
    let anas = filed("two", anas);
    refused(
        close(
            &register,
            &agent,
            &anas.id,
            Way::NotADecision,
            anas.version,
            Some(WHY),
            5,
        ),
        ErrorCode::NotTheDecider,
    );

    // A decision of the team's may take the place of a restricted one.
    let third = filed("three", restricted_filing());
    let way = Way::Replace("D-12");
    let replaced = close(
        &register,
        &agent,
        &third.id,
        way,
        third.version,
        Some(WHY),
        5,
    )
    .unwrap();
    assert_eq!(replaced.decision.decision.status, way.status());

    // One the person put aside is open: closing it is allowed, bringing it
    // back is not.
    let fourth = filed("four", restricted_filing());
    let aside = register
        .defer(
            &mac("sam"),
            &fourth.id,
            DeferRequest {
                expected_version: fourth.version,
                until: DeferUntil::Event {
                    name: "the release".to_owned(),
                },
            },
            at(5),
        )
        .unwrap()
        .decision
        .decision;
    refused(
        register.resume(
            &agent,
            &fourth.id,
            ResumeRequest {
                expected_version: aside.version,
            },
            at(6),
        ),
        ErrorCode::NotAllowed,
    );
    close(
        &register,
        &agent,
        &fourth.id,
        Way::NotADecision,
        aside.version,
        Some(WHY),
        6,
    )
    .unwrap();
}
