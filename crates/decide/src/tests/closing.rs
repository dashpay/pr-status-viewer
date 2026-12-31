//! Closing a decision in its person's name: what is sent, what is printed
//! and shown afterwards, and everything that is refused.

use decisions_client::fixtures::{asking, filing_for};
use decisions_core::api::{DeviceKind, ErrorCode, UpdateDecisionRequest};
use decisions_core::edit::FieldChange;
use decisions_core::ids::DecisionId;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{THREAD, World, empty_world, team_filing, world};
use crate::app::{App, Env};
use crate::mcp;
use crate::output::Exit;
use crate::present;

const WHY: &str = "The release shipped without it.";

/// `D-1` and `D-2` in the team's register and `L-1` on this computer, all
/// for sam to answer.
async fn with_three() -> World {
    let world = world();
    for question in ["Which host?", "Which region?"] {
        world.file(&["--team"], &team_filing(question)).await;
    }
    world
        .file(&["--local"], &team_filing("Which finding?"))
        .await;
    world.service.forget_seen();
    world
}

fn withdraw<'a>(id: &'a str, version: &'a str) -> Vec<&'a str> {
    vec!["withdraw", id, "--version", version, "--reason", WHY]
}

#[tokio::test]
async fn should_close_a_decision_in_either_register_and_say_what_to_report() {
    let world = with_three().await;
    let closed = world.ok(&withdraw("D-1", "1")).await;
    let link = "Decision D-1, withdrawn: Which host? (why: The release shipped without it.)";
    assert_eq!(
        closed.text,
        format!(
            "Closed D-1 in sam's name. Status: Withdrawn. It is marked as closed by an agent. It cannot be opened again, and nobody who waits on it is told.\nPut this line in your last message, so sam knows what was closed in their name:\n{link}"
        )
    );
    // Who the token belongs to is asked first, and the close is sent once.
    assert_eq!(world.service.calls(), ["whoAmI", "withdraw"]);
    let read = world.ok(&["read", "D-1"]).await;
    assert_eq!(
        closed.json,
        json!({
            "closed": true,
            "id": "D-1",
            "status": "withdrawn",
            "version": 2,
            "markedAsAgent": true,
            "link": link,
            "decision": read.json["decision"],
        })
    );
    assert_eq!(
        closed.json["decision"]["decision"]["closedByAgent"],
        json!({"computer": "decide on Sam's Mac", "thread": THREAD, "reason": WHY})
    );
    let line =
        format!("Closed by an agent for sam on decide on Sam's Mac (thread {THREAD}). Why: {WHY}");
    assert!(read.text.lines().any(|held| held == line), "{}", read.text);
    let listed = world.ok(&["list", "--status", "withdrawn"]).await;
    assert_eq!(
        listed.text,
        "D-1  Withdrawn  Low  Which host?  (decider sam)  [closed by an agent]"
    );

    // The one on this computer, with nothing sent to the service.
    world.service.forget_seen();
    let kept = world
        .ok(&["not-a-decision", "L-1", "--version", "1", "--reason", WHY])
        .await;
    assert_eq!(kept.json["status"], "notADecision");
    assert_eq!(
        kept.json["link"],
        "Decision L-1, not a decision: Which finding? (why: The release shipped without it.)"
    );
    assert!(
        world.service.seen().is_empty(),
        "{:?}",
        world.service.seen()
    );
    let read = world.ok(&["read", "L-1"]).await;
    assert!(
        read.text
            .contains("Closed by an agent for sam on This computer"),
        "{}",
        read.text
    );

    let replaced = world
        .ok(&[
            "replace",
            "D-2",
            "--by",
            "D-1",
            "--version",
            "1",
            "--reason",
            " Same\n question. ",
        ])
        .await;
    assert_eq!(replaced.json["status"], "replaced");
    assert_eq!(
        replaced.json["link"],
        "Decision D-2, replaced by D-1: Which region? (why: Same question.)"
    );
    // Not one of them was answered.
    for decision in world.service.decisions() {
        assert_eq!(decision.outcome, None);
        assert!(decision.closed_by_agent.is_some());
    }
}

#[tokio::test]
async fn should_do_the_same_through_mcp() {
    let world = with_three().await;
    for (tool, mut arguments, status) in [
        ("decisions_withdraw", json!({"id": "D-1"}), "withdrawn"),
        (
            "decisions_replace",
            json!({"id": "D-2", "by": "D-1"}),
            "replaced",
        ),
        (
            "decisions_not_a_decision",
            json!({"id": "L-1"}),
            "notADecision",
        ),
    ] {
        // Without the version or the reason nothing is asked.
        for (key, value) in [("version", json!(1)), ("reason", json!(WHY))] {
            let failure = mcp::call_tool(&world.app, tool, arguments.clone())
                .await
                .unwrap()
                .unwrap_err();
            assert_eq!(failure.exit, Exit::BadInput, "{tool}: {failure:?}");
            arguments[key] = value;
        }
        for (key, value) in [
            ("thread", json!("thr_other")),
            ("closedByAgent", Value::Null),
        ] {
            let mut more = arguments.clone();
            more[key] = value;
            let failure = mcp::call_tool(&world.app, tool, more)
                .await
                .unwrap()
                .unwrap_err();
            assert_eq!(failure.exit, Exit::BadInput, "{tool}: {failure:?}");
        }
        let closed = mcp::call_tool(&world.app, tool, arguments)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(closed.json["status"], status);
        assert_eq!(closed.json["markedAsAgent"], true);
    }
    // Values in a row name no argument.
    let failure = mcp::call_tool(
        &world.app,
        "decisions_withdraw",
        json!(["D-1", 1, "The release shipped."]),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
}

#[tokio::test]
async fn should_be_refused_what_an_agent_may_not_close() {
    let world = with_three().await;
    // One ana decides, which sam's agent filed.
    world
        .file(&["--team"], &asking(filing_for("ana"), "Which runner?"))
        .await;
    let failure = world.run(&withdraw("D-3", "1")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    assert_eq!(failure.api.unwrap().code, ErrorCode::NotTheDecider);
    assert_eq!(
        failure.message,
        "An agent can close only a decision that is its own person's to answer, and this one is ana's."
    );

    // One sam answered, in the app.
    let sam = super::records::person(&world, "sam");
    let outcome = decisions_core::api::RecordOutcomeRequest {
        expected_version: 1,
        answer: decisions_core::outcome::Answer::option("A".parse().unwrap()),
        note: None,
        person_said: None,
        thread: None,
        trusted_grading: false,
    };
    sam.call::<decisions_core::port::RecordOutcome>(&DecisionId::service(1), &outcome)
        .await
        .unwrap();
    for args in [
        withdraw("D-1", "2"),
        vec![
            "replace",
            "D-1",
            "--by",
            "D-2",
            "--version",
            "2",
            "--reason",
            WHY,
        ],
    ] {
        let failure = world.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::Refused);
        assert!(
            failure.message.contains("that has been answered"),
            "{}",
            failure.message
        );
    }

    // No reason to speak of, in either register.
    for id in ["D-2", "L-1"] {
        let failure = world
            .run(&["withdraw", id, "--version", "1", "--reason", "  "])
            .await
            .unwrap_err();
        assert_eq!(failure.exit, Exit::Refused);
        assert_eq!(failure.api.unwrap().problems[0].field, "reason");
    }

    // One that is not there, and one that is there no longer.
    let failure = world.run(&withdraw("D-99", "1")).await.unwrap_err();
    assert_eq!(failure.api.unwrap().code, ErrorCode::NotFound);
    world.ok(&withdraw("L-1", "1")).await;
    let failure = world.run(&withdraw("L-1", "2")).await.unwrap_err();
    assert_eq!(failure.api.unwrap().code, ErrorCode::InvalidTransition);

    let held = world.service.decisions();
    assert_eq!(held[0].status, Status::Decided);
    assert!(held[1].is_open() && held[2].is_open());
}

#[tokio::test]
async fn should_never_close_at_a_newer_version_than_the_one_it_read() {
    let world = with_three().await;
    // Sam changes it in the app after the agent looked.
    super::records::person(&world, "sam")
        .call::<decisions_core::port::UpdateDecision>(
            &DecisionId::service(1),
            &UpdateDecisionRequest {
                expected_version: 1,
                changes: vec![FieldChange::CannotBeUndone(true)],
            },
        )
        .await
        .unwrap();
    world.service.forget_seen();
    let failure = world.run(&withdraw("D-1", "1")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    let api = failure.api.unwrap();
    assert_eq!(api.code, ErrorCode::VersionConflict);
    assert_eq!(api.current_version, Some(2));
    // Asked once, unlike an edit.
    assert_eq!(world.service.calls(), ["whoAmI", "withdraw"]);
    assert!(world.service.decisions()[0].is_open());
}

#[tokio::test]
async fn should_replace_across_the_registers_only_by_a_decision_that_is_there() {
    let world = with_three().await;
    let replace = |id: &'static str, by: &'static str| {
        ["replace", id, "--by", by, "--version", "1", "--reason", WHY]
    };
    // A team decision never names a local one, and the reason does
    // not leave this computer on the way to being refused.
    let failure = world.run(&replace("D-1", "L-1")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert!(
        failure
            .message
            .contains("L-1 is kept only on this computer"),
        "{}",
        failure.message
    );
    assert!(world.service.seen().is_empty());

    // This computer's register cannot see whether D-99 is there. The tool
    // looks, because a wrong one could not be put right.
    let failure = world.run(&replace("L-1", "D-99")).await.unwrap_err();
    assert_eq!(failure.api.unwrap().code, ErrorCode::NotFound);
    world.service.set_reachable(false);
    let failure = world.run(&replace("L-1", "D-1")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Unreachable);
    world.service.set_reachable(true);
    let read = world.ok(&["read", "L-1"]).await;
    assert!(read.text.contains("Status: Needs you."), "{}", read.text);

    let replaced = world.ok(&replace("L-1", "D-1")).await;
    assert_eq!(
        replaced.json["link"],
        "Decision L-1, replaced by D-1: Which finding? (why: The release shipped without it.)"
    );
}

#[tokio::test]
async fn should_check_whose_token_it_is_before_closing_in_the_team_register() {
    for (owner, kind, expected, phrase) in [
        (
            "sam",
            DeviceKind::Person,
            4,
            "closing it would not be marked as an agent's",
        ),
        (
            "ana",
            DeviceKind::Agent,
            4,
            "belongs to ana, and this tool is set up for sam",
        ),
        ("sam", DeviceKind::Agent, 0, "marked as closed by an agent"),
        ("away", DeviceKind::Agent, 2, "could not be reached"),
    ] {
        let mut world = with_three().await;
        let token = if owner == "away" {
            world.service.set_reachable(false);
            world.token.clone()
        } else {
            world
                .service
                .token(owner, "other", kind)
                .expose()
                .to_owned()
        };
        world.app = App::new(
            world.dir.clone(),
            Env {
                token: Some(token),
                ..Env::default()
            },
            super::connector(&world.service),
            super::stdin_of(&world.stdin),
        );
        let result = world.run(&withdraw("D-1", "1")).await;
        assert_eq!(present(&result, false).exit.code(), expected, "{result:?}");
        let words = match result {
            Ok(output) => output.text,
            Err(failure) => failure.message,
        };
        assert!(words.contains(phrase), "{words}");
        let sent = world.service.calls().contains(&"withdraw");
        assert_eq!(sent, expected == 0, "{owner}");
        // Whatever the token, this computer's own register still answers.
        world.ok(&withdraw("L-1", "1")).await;
    }
}

#[tokio::test]
async fn should_warn_when_the_register_left_no_mark() {
    let world = with_three().await;
    world.ok(&withdraw("D-1", "1")).await;
    let hub = world.app.hub().await.unwrap();
    let mut view = hub.read(&DecisionId::service(1)).await.unwrap().decision;
    view.decision.closed_by_agent = None;
    let output = crate::app::close_receipt(&view);
    assert_eq!(output.json["markedAsAgent"], false);
    assert!(
        output
            .text
            .contains("Warning: the register did not mark it as closed by an agent."),
        "{}",
        output.text
    );
    assert_eq!(output.json["link"], "Decision D-1, withdrawn: Which host?");
}

#[tokio::test]
async fn should_say_so_and_close_nothing_when_the_tool_is_not_set_up() {
    let world = empty_world(Env::default());
    let failure = world.run(&withdraw("L-1", "1")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
}
