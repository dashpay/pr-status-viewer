//! Recording the answer a person gave, on a decision kept on this computer
//! only: what is sent, what is printed and shown afterwards, and everything
//! that is refused.

use decisions_core::api::ErrorCode;
use decisions_core::ids::DecisionId;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{THREAD, World, team_filing, world};
use crate::output::Exit;

const SAID: &str = "L-1 B, start small";

/// `D-1` in the team's register, `S-2` restricted there, and `L-1` on this
/// computer, all for sam to answer.
async fn with_three() -> World {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--restricted"], &team_filing("Which finding?"))
        .await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    world.service.forget_seen();
    world
}

fn answer<'a>(id: &'a str, version: &'a str) -> Vec<&'a str> {
    vec![
        "answer",
        id,
        "--version",
        version,
        "--option",
        "B",
        "--person-said",
        SAID,
    ]
}

#[tokio::test]
async fn should_record_its_persons_answer_on_a_local_decision_and_say_what_to_report() {
    let world = with_three().await;
    let recorded = world.ok(&answer("L-1", "1")).await;
    let link = recorded.json["link"].as_str().unwrap().to_owned();
    assert!(
        link.starts_with("Decision L-1, answered for sam: option B, "),
        "{link}"
    );
    assert!(link.ends_with(&format!(" (they wrote: {SAID})")), "{link}");
    assert!(
        recorded.text.starts_with(
            "Recorded sam's answer to L-1. Status: Decided. It is marked as recorded by an agent, with what they wrote. "
        ),
        "{}",
        recorded.text
    );
    assert!(recorded.text.ends_with(&link), "{}", recorded.text);
    assert_eq!(recorded.json["recorded"], true);
    assert_eq!(recorded.json["status"], "decided");
    assert_eq!(recorded.json["version"], 2);
    assert_eq!(recorded.json["markedAsAgent"], true);
    let outcome = &recorded.json["decision"]["decision"]["outcome"];
    assert_eq!(outcome["answer"], json!({"kind": "option", "option": "B"}));
    assert_eq!(outcome["decidedBy"], "sam");
    assert_eq!(
        outcome["recordedByAgent"],
        json!({"computer": "This computer", "thread": THREAD, "personSaid": SAID})
    );
    // Nothing about it went to the service.
    assert!(
        world.service.seen().is_empty(),
        "{:?}",
        world.service.seen()
    );
    let read = world.ok(&["read", "L-1"]).await;
    let line = format!(
        "Recorded by an agent for sam on This computer (thread {THREAD}). They wrote: {SAID}"
    );
    assert!(read.text.lines().any(|held| held == line), "{}", read.text);

    // An answer that is none of the options, with a note.
    world.file(&["--local"], &team_filing("Which cache?")).await;
    let other = world
        .ok(&[
            "answer",
            "L-2",
            "--version",
            "1",
            "--other",
            "Neither: keep it in memory.",
            "--note",
            "Until the release.",
            "--person-said",
            "neither, keep it in memory until the release",
        ])
        .await;
    let outcome = &other.json["decision"]["decision"]["outcome"];
    assert_eq!(
        outcome["answer"],
        json!({"kind": "other", "text": "Neither: keep it in memory."})
    );
    assert_eq!(outcome["note"], "Until the release.");
}

#[tokio::test]
async fn should_refuse_a_decision_the_team_keeps_before_anything_is_sent() {
    let world = with_three().await;
    for id in ["D-1", "S-2"] {
        let failure = world.run(&answer(id, "1")).await.unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{id}");
        assert_eq!(
            failure.message,
            format!(
                "`decide answer` records an answer only on a decision kept on this computer only, such as L-3. {id} is kept in the team's register, where other people read it and wait on it: only its decider can answer it, in PR Status. Nothing was sent."
            )
        );
    }
    assert!(
        world.service.seen().is_empty(),
        "{:?}",
        world.service.seen()
    );
    for decision in world.service.decisions() {
        assert_eq!(decision.outcome, None);
        assert_eq!(decision.status, Status::NeedsYou);
    }
}

#[tokio::test]
async fn should_refuse_an_answer_without_the_persons_words_or_at_an_old_version() {
    let world = with_three().await;
    // Words with nothing in them are the register's to refuse.
    let failure = world
        .run(&[
            "answer",
            "L-1",
            "--version",
            "1",
            "--option",
            "B",
            "--person-said",
            "  ",
        ])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    let api = failure.api.unwrap();
    assert_eq!(api.code, ErrorCode::InvalidInput);
    assert_eq!(api.problems[0].field, "personSaid");
    // An option it does not have, and a version it is not at.
    let mut unknown = answer("L-1", "1");
    unknown[5] = "Z";
    let failure = world.run(&unknown).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    let failure = world.run(&answer("L-1", "7")).await.unwrap_err();
    assert_eq!(failure.api.unwrap().code, ErrorCode::VersionConflict);

    let hub = world.app.hub().await.unwrap();
    let held = hub
        .read(&DecisionId::local(1))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(held.outcome, None);
    assert_eq!(held.version, 1);

    // Once it is answered it is not answered again.
    world.ok(&answer("L-1", "1")).await;
    let failure = world.run(&answer("L-1", "2")).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    assert_eq!(failure.api.unwrap().code, ErrorCode::InvalidTransition);
}
