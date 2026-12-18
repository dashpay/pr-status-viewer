//! Pins the JSON of a meeting: a full one, written exactly as the fixture
//! file shows it. A change to a field's name, order or form fails here
//! first. The fixture is also the example to write a store or a screen
//! against.
//!
//! The example is made through the rules, change by change, so the
//! fixture is always a state the rules can produce.

use pretty_assertions::assert_eq;

use super::testing::{date, morning, new_meeting};
use super::{Meeting, RecordRef};
use crate::ids::{ExpectationId, MeetingDraftId, MeetingId};
use crate::testing::login;

const MEETING_JSON: &str = include_str!("../../tests/fixtures/meeting.json");

fn pretty(meeting: &Meeting) -> String {
    let mut text = serde_json::to_string_pretty(meeting).unwrap();
    text.push('\n');
    text
}

/// Sam pastes the notes of the platform standup and a thread drafts an
/// expectation, a question and a decision. Sam moves the expectation's
/// date by a day and confirms it as E-7, and throws the question away.
/// The decision still waits.
fn example() -> Meeting {
    let mut meeting = Meeting::from_filing(
        new_meeting(),
        MeetingId::numbered(4),
        login("sam"),
        morning(2026, 12, 18),
    )
    .unwrap();
    let first = MeetingDraftId::numbered(1);
    let mut proposal = meeting.drafts[0].content.clone().unwrap().proposal;
    proposal.due = Some(date(2026, 12, 23));
    meeting
        .edit(&first, 1, proposal, morning(2026, 12, 18))
        .unwrap();
    meeting
        .confirm(
            &first,
            2,
            RecordRef::Expectation {
                id: ExpectationId::numbered(7),
            },
            morning(2026, 12, 19),
        )
        .unwrap();
    meeting
        .discard(&MeetingDraftId::numbered(2), 3, morning(2026, 12, 19))
        .unwrap();
    meeting
}

#[test]
fn should_write_a_meeting_exactly_as_the_fixture() {
    assert_eq!(pretty(&example()), MEETING_JSON);
}

#[test]
fn should_read_the_fixture_back_unchanged() {
    let read: Meeting = serde_json::from_str(MEETING_JSON).unwrap();
    assert_eq!(read, example());
}
