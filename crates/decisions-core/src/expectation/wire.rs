//! Pins the JSON of an expectation: a full one, written exactly as the
//! fixture file shows it. A change to a field's name, order or form fails
//! here first. The fixture is also the example to write a store or a
//! screen against.
//!
//! The example is made through the rules, move by move, so the fixture is
//! always a state the rules can produce.

use pretty_assertions::assert_eq;

use super::moves::{Move, MoveContext};
use super::testing::{day, id, noon};
use super::{About, Cause, Expectation, FilingContext, NewExpectation, NewParty, State, Team};
use crate::ids::{DecisionId, TeamName};
use crate::testing::{login, repo};

const EXPECTATION_JSON: &str = include_str!("../../tests/fixtures/expectation.json");

fn pretty(expectation: &Expectation) -> String {
    let mut text = serde_json::to_string_pretty(expectation).unwrap();
    text.push('\n');
    text
}

/// Sam expects a feature of the mobile team by 15 January. Its lead asks
/// a follow-up, offers the 20th, and Sam accepts. The lead then asks to
/// move the date, says why, and names a decision as the cause.
fn example() -> Expectation {
    let mobile = Team {
        name: TeamName::parse("mobile").unwrap(),
        title: "Mobile".to_owned(),
        lead: login("bruno"),
        members: vec![login("berenice")],
    };
    let filing = NewExpectation {
        what: "Post-quantum identity registration is complete on iOS.".to_owned(),
        why: "The 5.2 wallets cannot ship without it.".to_owned(),
        expected_of: NewParty::Team {
            team: mobile.name.clone(),
        },
        due: day(2027, 1, 15),
        parent: None,
        project: Some(repo("dashpay/platform")),
        about: vec![
            About::Epic {
                repo: repo("dashpay/platform"),
                number: 7012,
            },
            About::Decision {
                decision: DecisionId::service(5),
            },
        ],
    };
    let context = FilingContext {
        parent: None,
        team: Some(&mobile),
    };
    let mut e = Expectation::from_filing(filing, id(7), login("sam"), &context, noon(2026, 12, 17))
        .unwrap();
    let none = MoveContext::default();
    let known = MoveContext {
        cause: None,
        decision_exists: true,
    };
    let moves = [
        (
            "bruno",
            18,
            Move::Ask {
                question: "Does that include the iPad layout?".to_owned(),
            },
            none,
        ),
        (
            "sam",
            18,
            Move::Answer {
                text: "No, phones only.".to_owned(),
            },
            none,
        ),
        (
            "bruno",
            19,
            Move::Counter {
                due: day(2027, 1, 20),
                reason: Some("The signer lands on the 16th.".to_owned()),
            },
            none,
        ),
        ("sam", 19, Move::Accept, none),
        (
            "bruno",
            28,
            Move::Explain {
                note: "The key type for voting is still open.".to_owned(),
                because: Some(Cause::Decision {
                    decision: DecisionId::service(15),
                }),
            },
            known,
        ),
        (
            "bruno",
            28,
            Move::Counter {
                due: day(2027, 1, 27),
                reason: None,
            },
            none,
        ),
    ];
    for (who, december, movement, context) in moves {
        let version = e.version;
        e.apply(
            movement,
            &login(who),
            version,
            &context,
            noon(2026, 12, december),
        )
        .unwrap();
    }
    e
}

#[test]
fn should_write_an_expectation_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), EXPECTATION_JSON);
}

#[test]
fn should_read_the_expectation_fixture_back_unchanged() {
    let read: Expectation = serde_json::from_str(EXPECTATION_JSON).unwrap();
    assert_eq!(read, example());
}

#[test]
fn should_write_a_date_as_a_day_and_a_time_as_rfc_3339_in_utc() {
    let json: serde_json::Value = serde_json::from_str(EXPECTATION_JSON).unwrap();
    assert_eq!(json["id"], "E-7");
    assert_eq!(json["due"], "2027-01-20");
    assert_eq!(json["firstDue"], "2027-01-15");
    assert_eq!(json["createdAt"], "2026-12-17T12:00:00Z");
    assert_eq!(json["expectedOf"]["kind"], "team");
    assert_eq!(json["expectedOf"]["answers"], "bruno");
    assert_eq!(json["state"]["state"], "countered");
    assert_eq!(json["state"]["due"], "2027-01-27");
    assert_eq!(json["state"]["agreed"], true);
    assert_eq!(json["exchange"][5]["because"]["kind"], "decision");
    assert_eq!(json["version"], 7);
    assert_eq!(
        example().state,
        State::Countered {
            due: day(2027, 1, 27),
            agreed: true
        }
    );
}
