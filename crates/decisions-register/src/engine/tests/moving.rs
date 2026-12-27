//! A copy of a restricted decision that is moved to the team's register:
//! what the record and the history say of who moved it, and what filing one
//! does not set off.

use decisions_core::api::{
    ApiError, ErrorCode, FileDecisionRequest, FileDecisionResponse, ListEventsQuery, ListJobsQuery,
};
use decisions_core::decision::{Actor, MovedByAgent};
use decisions_core::event::{Event, EventKind};
use decisions_core::ids::DecisionId;
use decisions_core::moving::MovedFrom;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

fn tool(name: &str) -> Caller {
    on(name, &format!("tool-{name}")).with_kind(decisions_core::api::DeviceKind::Agent)
}

/// Files a copy of `from`, as `caller` moving it from the thread `thr_1`.
fn moved(
    register: &Register,
    caller: &Caller,
    name: &str,
    from: DecisionId,
    minute: i64,
) -> Result<FileDecisionResponse, ApiError> {
    register.file_decision(
        caller,
        FileDecisionRequest {
            key: key(&format!("key-{name}-0000")),
            filing: filing(),
            thread: Some(thread("t-filer")),
            moved: Some(MovedFrom {
                from,
                thread: Some(thread("thr_1")),
            }),
        },
        at(minute),
    )
}

fn filed_line(register: &Register, id: &DecisionId) -> Event {
    register
        .list_events(
            &person("bob"),
            ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::Filed),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items
        .remove(0)
        .event
}

#[test]
fn should_mark_a_copy_an_agent_moves_with_its_device_and_thread() {
    let register = team();
    let filed = moved(&register, &tool("sam"), "host", DecisionId::local(3), 0).unwrap();
    assert!(!filed.already_existed);
    let held = filed.decision.decision;
    // The device is the one whose token made the call.
    let mark = MovedByAgent {
        from: DecisionId::local(3),
        computer: Some("sam's tool-sam".to_owned()),
        thread: Some(thread("thr_1")),
    };
    assert_eq!(held.moved_by_agent, Some(mark.clone()));
    // Who filed it is still the thread that filed it.
    assert_eq!(
        held.filed_by,
        Actor::thread(login("sam"), thread("t-filer"))
    );
    assert_eq!(held.status, Status::NeedsYou);
    // Everybody reads it, and an edit keeps it.
    let read = register
        .read_decision(&person("bob"), &held.id, at(1))
        .unwrap();
    assert_eq!(read.decision.decision.moved_by_agent, Some(mark.clone()));
    let line = filed_line(&register, &held.id);
    assert_eq!(
        line.summary,
        "Moved the decision here from L-3, through an agent on sam's tool-sam, for sam to answer."
    );
    assert_eq!(
        line.detail,
        Some(json!({"movedByAgent": {
            "from": "L-3", "computer": "sam's tool-sam", "thread": "thr_1",
        }}))
    );

    // No grading was asked for, for anybody's computer.
    for who in ["sam", "ana", "bob"] {
        let jobs = register
            .list_jobs(
                &mac(who),
                ListJobsQuery {
                    claimable: Some(false),
                },
                at(2),
            )
            .unwrap()
            .jobs;
        assert!(jobs.is_empty(), "{who}: {jobs:?}");
    }

    // Moved again with the same key: the same one, with its mark.
    let again = moved(&register, &tool("sam"), "host", DecisionId::local(3), 3).unwrap();
    assert!(again.already_existed);
    assert_eq!(again.decision.decision.id, held.id);
    assert_eq!(again.decision.decision.moved_by_agent, Some(mark));
}

#[test]
fn should_never_mark_what_a_person_moves_whatever_the_request_says() {
    let register = team();
    for (name, who) in [("mac", mac("sam")), ("browser", person("sam"))] {
        let held = moved(&register, &who, name, DecisionId::local(3), 0)
            .unwrap()
            .decision
            .decision;
        assert_eq!(held.moved_by_agent, None, "{name}");
        assert_eq!(
            filed_line(&register, &held.id).summary,
            "Filed the decision for sam to answer."
        );
    }
    // Nor what an agent files without moving it.
    let plain = file(&register, &tool("sam"), "plain", filing(), 1);
    assert_eq!(plain.decision.moved_by_agent, None);
    let json = serde_json::to_value(&plain.decision).unwrap();
    assert!(json.get("movedByAgent").is_none());
}

#[test]
fn should_refuse_a_move_that_is_not_from_a_computer_to_the_team() {
    let register = team();
    let error = refused(
        moved(&register, &tool("sam"), "team", DecisionId::service(1), 0),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "moved.from");
    // Nothing is moved to a computer.
    let register = local();
    let error = refused(
        moved(&register, &tool("sam"), "local", DecisionId::local(1), 0),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "moved.from");
    assert_eq!(register.latest_seq().unwrap(), 0);
}
