//! Pins the JSON of a question: a full one, written exactly as the
//! fixture file shows it. A change to a field's name, order or form fails
//! here first. The fixture is also the example to write a store or a
//! screen against.
//!
//! The example is made through the rules, move by move, so the fixture is
//! always a state the rules can produce.

use pretty_assertions::assert_eq;

use super::testing::{id, noon};
use super::{FilingContext, Move, NewQuestion, Question, State};
use crate::expectation::{About, NewParty, Team};
use crate::ids::{DecisionId, TeamName};
use crate::testing::{device, login, repo, thread};

const QUESTION_JSON: &str = include_str!("../../tests/fixtures/question.json");

fn pretty(question: &Question) -> String {
    let mut text = serde_json::to_string_pretty(question).unwrap();
    text.push('\n');
    text
}

/// Sam asks the crypto team about the voting keys and names a thread to
/// tell. Its lead asks something back, Sam replies and adds a note, and
/// the lead answers yes. Sam's computer tells the thread. The lead then
/// changes the answer to no, with a note, and Sam's computer takes that
/// answer too.
fn example() -> Question {
    let crypto = Team {
        name: TeamName::parse("crypto").unwrap(),
        title: "Cryptography".to_owned(),
        lead: login("petra"),
        members: vec![login("bruno")],
    };
    let new = NewQuestion {
        question: "Are we using ML-DSA-44 for voting keys?".to_owned(),
        context: "The wallet has to know the key size before the 5.2 freeze.".to_owned(),
        asked_of: NewParty::Team {
            team: crypto.name.clone(),
        },
        choices: vec!["Yes".to_owned(), "No".to_owned()],
        project: Some(repo("dashpay/platform")),
        blocks: vec![
            About::PullRequest {
                repo: repo("dashpay/platform"),
                number: 6101,
            },
            About::Decision {
                decision: DecisionId::service(15),
            },
        ],
        threads: vec![thread("thr_wallet")],
    };
    let context = FilingContext {
        team: Some(&crypto),
    };
    let mut q =
        Question::from_filing(new, id(3), login("sam"), &context, noon(2026, 12, 17)).unwrap();
    let moves = [
        (
            "petra",
            17,
            Move::AskBack {
                question: "For identity keys too, or only voting?".to_owned(),
            },
        ),
        (
            "sam",
            18,
            Move::Clarify {
                text: "Only voting.".to_owned(),
            },
        ),
        (
            "sam",
            18,
            Move::AddContext {
                text: "The audit starts on Monday.".to_owned(),
            },
        ),
        (
            "petra",
            18,
            Move::Answer {
                choice: Some(0),
                text: None,
            },
        ),
    ];
    for (who, december, movement) in moves {
        let version = q.version;
        q.apply(movement, &login(who), version, noon(2026, 12, december))
            .unwrap();
    }
    q.claim_notice(&login("sam"), &device("mac-sam"), noon(2026, 12, 18))
        .unwrap();
    let version = q.version;
    q.apply(
        Move::Answer {
            choice: Some(1),
            text: Some("We settled on Falcon-512 for its smaller signatures.".to_owned()),
        },
        &login("petra"),
        version,
        noon(2026, 12, 19),
    )
    .unwrap();
    q.claim_notice(&login("sam"), &device("laptop-sam"), noon(2026, 12, 19))
        .unwrap();
    q
}

#[test]
fn should_write_a_question_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), QUESTION_JSON);
}

#[test]
fn should_read_the_question_fixture_back_unchanged() {
    let read: Question = serde_json::from_str(QUESTION_JSON).unwrap();
    assert_eq!(read, example());
}

#[test]
fn should_write_the_state_tagged_and_times_as_rfc_3339_in_utc() {
    let json: serde_json::Value = serde_json::from_str(QUESTION_JSON).unwrap();
    assert_eq!(json["id"], "Q-3");
    assert_eq!(json["createdAt"], "2026-12-17T12:00:00Z");
    assert_eq!(json["updatedAt"], "2026-12-19T12:00:00Z");
    assert_eq!(json["askedBy"], "sam");
    assert_eq!(json["askedOf"]["kind"], "team");
    assert_eq!(json["askedOf"]["answers"], "petra");
    assert_eq!(json["choices"], serde_json::json!(["Yes", "No"]));
    assert_eq!(json["blocks"][0]["kind"], "pullRequest");
    assert_eq!(json["threads"], serde_json::json!(["thr_wallet"]));
    assert_eq!(json["state"]["state"], "answered");
    assert_eq!(json["state"]["answer"]["choice"], 1);
    assert_eq!(json["state"]["answer"]["by"], "petra");
    assert_eq!(json["answers"], 2);
    assert_eq!(json["told"]["answer"], 2);
    assert_eq!(json["told"]["by"], "laptop-sam");
    assert_eq!(json["told"]["before"]["answer"], 1);
    assert_eq!(json["told"]["before"]["by"], "mac-sam");
    assert_eq!(json["exchange"][0]["kind"], "asked");
    assert_eq!(json["exchange"][1]["kind"], "askedBack");
    assert_eq!(json["exchange"][3]["kind"], "context");
    assert_eq!(json["exchange"][4]["choice"], 0);
    assert_eq!(json["exchange"].as_array().unwrap().len(), 6);
    // Two answers and four other steps: six moves after the asking.
    assert_eq!(json["version"], 6);
    assert!(matches!(example().state, State::Answered { .. }));
}
