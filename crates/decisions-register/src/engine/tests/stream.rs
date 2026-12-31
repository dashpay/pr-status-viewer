//! The change stream, and a register kept in a file across reopens.

use decisions_core::StoreKind;
use decisions_core::api::{
    AddCommentRequest, ChangeEvent, ChangeKind, DeviceKind, ErrorCode, FileDecisionRequest,
    FileDraftRequest, UpdateDecisionRequest,
};
use decisions_core::edit::FieldChange;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Change, Register, SqliteStore, StoreError};

fn drain(receiver: &std::sync::mpsc::Receiver<Change>) -> Vec<Change> {
    receiver.try_iter().collect()
}

fn kinds(changes: &[Change]) -> Vec<Option<ChangeKind>> {
    changes
        .iter()
        .map(|change| match &change.event {
            ChangeEvent::Decision { change, .. } => Some(*change),
            ChangeEvent::Inbox { .. }
            | ChangeEvent::Expectation { .. }
            | ChangeEvent::Question { .. }
            | ChangeEvent::Roadmap { .. }
            | ChangeEvent::RoadmapRun { .. }
            | ChangeEvent::Meeting { .. } => None,
        })
        .collect()
}

#[test]
fn should_send_every_change_in_order_and_replay_the_same_from_the_file() {
    let register = team();
    assert_eq!(register.latest_seq().unwrap(), 0);
    let receiver = register.subscribe();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let live = drain(&receiver);
    // Filed, and with its decider at once: nothing is queued.
    assert_eq!(kinds(&live), vec![Some(ChangeKind::Filed)]);
    assert_eq!(
        live[0].event,
        ChangeEvent::Decision {
            seq: 1,
            at: at(0),
            decision: id.clone(),
            version: 1,
            change: ChangeKind::Filed,
        }
    );
    register
        .update_decision(
            &mac("ana"),
            &id,
            UpdateDecisionRequest {
                expected_version: 1,
                changes: vec![FieldChange::Area(Some("sdk".to_owned()))],
            },
            at(0),
        )
        .unwrap();
    let live = [live, drain(&receiver)].concat();
    let numbers: Vec<u64> = live.iter().map(Change::seq).collect();
    assert_eq!(numbers, vec![1, 2]);
    assert_eq!(
        kinds(&live),
        vec![Some(ChangeKind::Filed), Some(ChangeKind::Edited)]
    );
    // The same changes, read back from the file.
    assert_eq!(register.changes_after(0, 100).unwrap(), live);
    assert_eq!(register.changes_after(1, 100).unwrap(), live[1..]);
    assert_eq!(register.changes_after(0, 1).unwrap(), live[..1]);
    assert!(register.changes_after(2, 100).unwrap().is_empty());
    assert_eq!(register.latest_seq().unwrap(), 2);

    // A comment and a grading are announced as what they are.
    register
        .add_comment(
            &person("bob"),
            &id,
            AddCommentRequest {
                kind: Default::default(),
                text: "Looks right to me.".to_owned(),
            },
            at(1),
        )
        .unwrap();
    grade(&register, &mac("ana"), &id, 2);
    let more = drain(&receiver);
    assert_eq!(
        kinds(&more),
        vec![
            Some(ChangeKind::Commented),
            // Asked for: the history line, then the job queued.
            Some(ChangeKind::JobsChanged),
            Some(ChangeKind::JobsChanged),
            // Taken.
            Some(ChangeKind::JobsChanged),
            Some(ChangeKind::Graded),
            // Done.
            Some(ChangeKind::JobsChanged),
        ]
    );
    assert!(more.iter().all(|change| change.visible_to(&login("bob"))));
}

#[test]
fn should_announce_nothing_for_a_call_that_was_refused() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let receiver = register.subscribe();
    let before = register.latest_seq().unwrap();
    refused(
        register.update_decision(
            &mac("ana"),
            &filed.decision.id,
            UpdateDecisionRequest {
                expected_version: 2,
                changes: vec![FieldChange::Area(Some("sdk".to_owned()))],
            },
            at(1),
        ),
        ErrorCode::VersionConflict,
    );
    let mut bad = filing();
    bad.options.clear();
    refused(
        register.file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("refused-0001"),
                filing: bad,
                thread: None,
                moved: None,
            },
            at(1),
        ),
        ErrorCode::InvalidInput,
    );
    assert!(drain(&receiver).is_empty());
    assert_eq!(register.latest_seq().unwrap(), before);
}

#[test]
fn should_tell_only_its_owner_about_an_inbox() {
    let register = team();
    let receiver = register.subscribe();
    let dropped = register.subscribe();
    drop(dropped);
    let filed = register
        .file_draft(
            &mac("ana"),
            FileDraftRequest {
                key: key("sweep-0000-1"),
                filing: filing(),
                source_thread: thread("t-swept"),
                quote: "Either way works for me.".to_owned(),
            },
            at(0),
        )
        .unwrap();
    let changes = drain(&receiver);
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].event,
        ChangeEvent::Inbox {
            seq: 1,
            at: at(0),
            draft: filed.draft.id.clone(),
        }
    );
    assert!(changes[0].visible_to(&login("Ana")));
    assert!(!changes[0].visible_to(&login("bob")));
    assert_eq!(register.changes_after(0, 10).unwrap(), changes);
}

#[test]
fn should_keep_everything_across_a_reopen_of_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("register.sqlite3");
    let token = {
        let register =
            Register::new(SqliteStore::open(&path).unwrap(), StoreKind::Service).unwrap();
        for name in ["sam", "ana"] {
            register
                .operator_add_person(&login(name), false, crate::Marks::default(), at(-60))
                .unwrap();
        }
        let graded = filed_and_graded(&register, "host", filing());
        assert_eq!(graded.decision.status, Status::NeedsYou);
        register
            .operator_create_device(&login("ana"), "Mac", DeviceKind::Person, at(0))
            .unwrap()
            .token
    };

    let register = Register::new(SqliteStore::open(&path).unwrap(), StoreKind::Service).unwrap();
    // The decision, its grading, the history and the search are all there.
    let read = register
        .read_decision(&person("sam"), &did("D-1"), at(20))
        .unwrap();
    assert_eq!(read.decision.decision.status, Status::NeedsYou);
    assert!(read.decision.decision.grading.is_some());
    let found = register
        .find_decisions(
            &person("sam"),
            decisions_core::api::FindDecisionsQuery {
                text: "host".to_owned(),
                ..Default::default()
            },
            at(20),
        )
        .unwrap();
    assert_eq!(found.decisions.len(), 1);
    assert_eq!(register.latest_seq().unwrap(), 6);
    assert!(
        register
            .authenticate_token(token.expose(), at(20))
            .is_some()
    );
    // Numbering carries on where it stopped.
    let next = file(&register, &mac("ana"), "next", filing(), 21);
    assert_eq!(next.decision.id.as_str(), "D-2");
    assert_eq!(register.changes_after(6, 1).unwrap()[0].seq(), 7);
    // A retry of the first filing, after the restart, is still a retry.
    let again = register
        .file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("key-host-0000"),
                filing: filing(),
                thread: None,
                moved: None,
            },
            at(22),
        )
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.decision.decision.id.as_str(), "D-1");

    // A copy made while it is open holds the same register.
    let copy = folder.path().join("copy.sqlite3");
    register.backup_to(&copy).unwrap();
    assert!(matches!(
        register.backup_to(&copy),
        Err(StoreError::BackupExists { .. })
    ));
    let from_copy = Register::new(SqliteStore::open(&copy).unwrap(), StoreKind::Service).unwrap();
    assert_eq!(
        from_copy.operator_export(at(30)).unwrap(),
        register.operator_export(at(30)).unwrap()
    );
    // And the file never opens as the other kind of register.
    drop(from_copy);
    assert!(matches!(
        Register::new(SqliteStore::open(&copy).unwrap(), StoreKind::Local),
        Err(StoreError::WrongKind { .. })
    ));
}
