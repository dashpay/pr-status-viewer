//! Meetings: handed in by the owner's own computer with the drafts a
//! thread made, seen only by that owner, and settled draft by draft.

use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc};
use decisions_core::api::{
    ChangeEvent, ConfirmMeetingDraftRequest, DiscardMeetingDraftRequest, EditMeetingDraftRequest,
    ErrorCode, FileMeetingRequest, ListMeetingsQuery, MeetingFilter, MeetingView,
};
use decisions_core::expectation::NewParty;
use decisions_core::ids::{MeetingDraftId, MeetingId};
use decisions_core::meeting::{
    DraftFiling, DraftKind, DraftProposal, MeetingDraftState, MeetingSource, NewMeeting,
    NewMeetingDraft, RecordRef,
};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

/// Ten in the morning UTC on that day of December 2026.
fn december(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 10, 0, 0).unwrap()
}

fn d(number: u64) -> MeetingDraftId {
    MeetingDraftId::numbered(number)
}

fn proposal(kind: DraftKind, text: &str, who: Option<&str>) -> DraftProposal {
    DraftProposal {
        kind,
        text: text.to_owned(),
        detail: String::new(),
        who: who.map(|who| NewParty::Person { login: login(who) }),
        who_named: who.unwrap_or_default().to_owned(),
        due: None,
        options: Vec::new(),
        project: None,
    }
}

/// The standup: an expectation of ana with a date, a question for bob,
/// and a decision for sam.
fn standup() -> NewMeeting {
    let mut expectation = proposal(
        DraftKind::Expectation,
        "The wallet sync fix is merged",
        Some("ana"),
    );
    expectation.due = Some(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
    let mut question = proposal(
        DraftKind::Question,
        "Do we ship the light client in 5.2?",
        Some("bob"),
    );
    question.options = vec!["Yes".to_owned(), "No".to_owned()];
    let mut decision = proposal(
        DraftKind::Decision,
        "Which host should the service run on?",
        Some("sam"),
    );
    decision.options = vec!["A small server".to_owned(), "The build Mac".to_owned()];
    NewMeeting {
        title: "Platform standup".to_owned(),
        held_at: december(18),
        source: MeetingSource::Pasted,
        notes: "Short meeting.".to_owned(),
        skipped: 0,
        drafts: vec![
            NewMeetingDraft {
                proposal: expectation,
                quote: "Ana: I can have the sync fix merged by Tuesday.".to_owned(),
                said_by: "Ana".to_owned(),
            },
            NewMeetingDraft {
                proposal: question,
                quote: "We should ask Bob whether the light client ships.".to_owned(),
                said_by: "Sam".to_owned(),
            },
            NewMeetingDraft {
                proposal: decision,
                quote: "Sam will decide where the service runs.".to_owned(),
                said_by: "Ana".to_owned(),
            },
        ],
    }
}

fn hand_in(register: &Register, owner: &Caller, name: &str) -> MeetingView {
    register
        .file_meeting(
            owner,
            FileMeetingRequest {
                key: key(&format!("meeting-{name}-00")),
                meeting: standup(),
            },
            december(18),
        )
        .unwrap()
        .meeting
}

#[test]
fn should_keep_a_meeting_for_its_owner_and_answer_a_retry_with_it() {
    let register = team();
    let first = hand_in(&register, &mac("sam"), "standup");
    assert_eq!(first.meeting.id, MeetingId::numbered(1));
    assert_eq!(first.new_drafts, 3);
    assert_eq!(first.meeting.owner, login("sam"));
    let again = register
        .file_meeting(
            &mac("sam"),
            FileMeetingRequest {
                key: key("meeting-standup-00"),
                meeting: standup(),
            },
            december(18),
        )
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.meeting, first);
}

#[test]
fn should_hide_a_meeting_from_everyone_but_its_owner() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    refused(
        register.read_meeting(&mac("ana"), &meeting.id, december(18)),
        ErrorCode::NotFound,
    );
    refused(
        register.discard_meeting_draft(
            &person("ana"),
            &meeting.id,
            &d(1),
            DiscardMeetingDraftRequest {
                expected_version: 1,
            },
            december(18),
        ),
        ErrorCode::NotFound,
    );
    let theirs = register
        .list_meetings(&mac("ana"), ListMeetingsQuery::default(), december(18))
        .unwrap();
    assert!(theirs.items.is_empty());
    let mine = register
        .list_meetings(&person("sam"), ListMeetingsQuery::default(), december(18))
        .unwrap();
    assert_eq!(mine.items.len(), 1);
}

#[test]
fn should_tell_only_the_owner_of_a_change_to_a_meeting() {
    let register = team();
    let receiver = register.subscribe();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    let changes: Vec<_> = receiver.try_iter().collect();
    assert_eq!(changes.len(), 1);
    assert!(matches!(
        &changes[0].event,
        ChangeEvent::Meeting { meeting: id, .. } if id == &meeting.id
    ));
    assert!(changes[0].visible_to(&login("sam")));
    assert!(!changes[0].visible_to(&login("ana")));
    // Not even the owner's own agent device is told: an agent's device can
    // do nothing with a meeting, not even learn that it changed.
    assert!(changes[0].visible_to_caller(&mac("sam")));
    let tool = mac("sam").with_kind(decisions_core::api::DeviceKind::Agent);
    assert!(!changes[0].visible_to_caller(&tool));
    assert!(!changes[0].visible_to_caller(&mac("ana")));
    let replayed = register.changes_after(0, 10).unwrap();
    assert_eq!(replayed, changes, "the file replays the same change");
}

#[test]
fn should_confirm_an_expectation_as_the_owner_and_erase_the_draft() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    let confirmed = register
        .confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(1),
            ConfirmMeetingDraftRequest {
                expected_version: 1,
                filing: None,
            },
            december(19),
        )
        .unwrap();
    let RecordRef::Expectation { id } = &confirmed.record else {
        panic!("{:?}", confirmed.record);
    };
    let expectation = register
        .read_expectation(&mac("ana"), id, december(19))
        .unwrap()
        .expectation
        .expectation;
    assert_eq!(expectation.expected_by, login("sam"));
    assert_eq!(expectation.what, "The wallet sync fix is merged");
    let draft = &confirmed.meeting.meeting.drafts[0];
    assert_eq!(draft.content, None);
    assert_eq!(
        draft.state,
        MeetingDraftState::Confirmed {
            record: confirmed.record.clone(),
            at: december(19)
        }
    );
    assert_eq!(confirmed.meeting.new_drafts, 2);
    assert_eq!(confirmed.meeting.meeting.version, 2);
}

#[test]
fn should_confirm_a_question_and_a_completed_decision() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    let question = register
        .confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(2),
            ConfirmMeetingDraftRequest {
                expected_version: 1,
                filing: None,
            },
            december(19),
        )
        .unwrap();
    assert!(matches!(question.record, RecordRef::Question { .. }));
    // A decision is never filed from the proposal alone.
    let error = refused(
        register.confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(3),
            ConfirmMeetingDraftRequest {
                expected_version: 2,
                filing: None,
            },
            december(19),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "filing");
    let decided = register
        .confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(3),
            ConfirmMeetingDraftRequest {
                expected_version: 2,
                filing: Some(DraftFiling::Decision { filing: filing() }),
            },
            december(19),
        )
        .unwrap();
    let view = decided.decision.expect("the decision's view");
    assert_eq!(view.decision.filed_by.login, login("sam"));
    assert!(matches!(decided.record, RecordRef::Decision { .. }));
    assert_eq!(decided.meeting.new_drafts, 1, "the expectation still waits");
    assert_eq!(decided.meeting.meeting.notes, "Short meeting.");
}

#[test]
fn should_keep_the_draft_when_its_record_is_refused() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    let mut restricted = filing();
    restricted.visibility = decisions_core::Visibility::Restricted;
    refused(
        register.confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(3),
            ConfirmMeetingDraftRequest {
                expected_version: 1,
                filing: Some(DraftFiling::Decision { filing: restricted }),
            },
            december(19),
        ),
        ErrorCode::InvalidInput,
    );
    // An expectation of sam by sam is refused by the expectation's own
    // rules, and nothing is kept of the attempt.
    let mut own = standup().drafts[0].proposal.clone();
    own.who = Some(NewParty::Person {
        login: login("sam"),
    });
    let edited = register
        .edit_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(1),
            EditMeetingDraftRequest {
                expected_version: 1,
                proposal: own,
            },
            december(19),
        )
        .unwrap();
    assert!(edited.meeting.meeting.drafts[0].edited);
    refused(
        register.confirm_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(1),
            ConfirmMeetingDraftRequest {
                expected_version: 2,
                filing: None,
            },
            december(19),
        ),
        ErrorCode::InvalidInput,
    );
    let read = register
        .read_meeting(&mac("sam"), &meeting.id, december(19))
        .unwrap()
        .meeting;
    assert_eq!(read.new_drafts, 3);
    assert_eq!(read.meeting.version, 2);
    let none = register
        .list_expectations(&mac("sam"), Default::default(), december(19))
        .unwrap();
    assert!(none.items.is_empty());
}

#[test]
fn should_refuse_a_stale_version_and_a_settled_draft() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    register
        .discard_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(2),
            DiscardMeetingDraftRequest {
                expected_version: 1,
            },
            december(19),
        )
        .unwrap();
    let stale = refused(
        register.discard_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(1),
            DiscardMeetingDraftRequest {
                expected_version: 1,
            },
            december(19),
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(stale.current_version, Some(2));
    refused(
        register.discard_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(2),
            DiscardMeetingDraftRequest {
                expected_version: 2,
            },
            december(19),
        ),
        ErrorCode::InvalidTransition,
    );
    refused(
        register.discard_meeting_draft(
            &mac("sam"),
            &meeting.id,
            &d(9),
            DiscardMeetingDraftRequest {
                expected_version: 2,
            },
            december(19),
        ),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_expire_drafts_left_too_long_on_the_tick_and_erase_them() {
    let register = team();
    let meeting = hand_in(&register, &mac("sam"), "standup").meeting;
    let late = december(18) + TimeDelta::days(14);
    // Read before the tick: shown expired already.
    let shown = register
        .read_meeting(&mac("sam"), &meeting.id, late)
        .unwrap()
        .meeting;
    assert_eq!(shown.new_drafts, 0);
    assert!(shown.meeting.drafts.iter().all(|d| d.content.is_none()));
    let open = register
        .list_meetings(&mac("sam"), ListMeetingsQuery::default(), late)
        .unwrap();
    assert!(open.items.is_empty());
    let all = register
        .list_meetings(
            &mac("sam"),
            ListMeetingsQuery {
                show: Some(MeetingFilter::All),
                ..ListMeetingsQuery::default()
            },
            late,
        )
        .unwrap();
    assert_eq!(all.items.len(), 1);

    let report = register.tick(late).unwrap();
    assert_eq!(report.meetings_expired, vec![meeting.id.clone()]);
    assert!(register.tick(late).unwrap().meetings_expired.is_empty());
    // What the file holds is erased too, not only what is shown.
    let stored = register
        .read_meeting(&mac("sam"), &meeting.id, december(18))
        .unwrap()
        .meeting;
    assert!(
        stored
            .meeting
            .drafts
            .iter()
            .all(|d| d.content.is_none() && matches!(d.state, MeetingDraftState::Expired { .. }))
    );
}

#[test]
fn should_erase_the_notes_of_a_meeting_with_no_drafts_when_its_time_is_up() {
    let register = team();
    let mut empty = standup();
    empty.drafts.clear();
    empty.notes = "Nothing in this meeting was a decision.".to_owned();
    let meeting = register
        .file_meeting(
            &mac("sam"),
            FileMeetingRequest {
                key: key("meeting-empty-00"),
                meeting: empty,
            },
            december(18),
        )
        .unwrap()
        .meeting
        .meeting;
    assert_eq!(meeting.notes, "Nothing in this meeting was a decision.");
    let late = december(18) + TimeDelta::days(14);
    let report = register.tick(late).unwrap();
    assert_eq!(report.meetings_expired, vec![meeting.id.clone()]);
    let stored = register
        .read_meeting(&mac("sam"), &meeting.id, december(18))
        .unwrap()
        .meeting
        .meeting;
    assert!(stored.notes.is_empty());
    assert!(register.tick(late).unwrap().meetings_expired.is_empty());
}

#[test]
fn should_refuse_meetings_on_a_local_register() {
    let register = local();
    let error = refused(
        register.file_meeting(
            &mac("sam"),
            FileMeetingRequest {
                key: key("meeting-local-00"),
                meeting: standup(),
            },
            december(18),
        ),
        ErrorCode::NotAllowed,
    );
    assert!(error.message.contains("team's register"));
}

#[test]
fn should_refuse_a_meeting_whose_drafts_are_not_well_formed() {
    let register = team();
    let mut bad = standup();
    bad.drafts[0].quote = String::new();
    let error = refused(
        register.file_meeting(
            &mac("sam"),
            FileMeetingRequest {
                key: key("meeting-bad-0000"),
                meeting: bad,
            },
            december(18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "drafts[0].quote");
}
