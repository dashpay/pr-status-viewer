//! Tests of the Decisions area: every command's routing and error shape
//! through a hub over the service run in process, the keychain rules on the
//! keychain in memory, the change feed, and the reports of pull request
//! states. Nothing here reaches a real service, GitHub or T3 Code.

use chrono::{Days, Utc};
use decisions_client::Hub;
use decisions_client::fixtures::{asking, filing_for, kept_local, key, login};
use decisions_core::Action;
use decisions_core::action::{ActionKind, ActionState};
use decisions_core::api::ChangeTypeRequest;
use decisions_core::api::{
    AddCommentRequest, ApiError, ClaimRequest, ConfirmPlanRequest, CreateDeviceRequest,
    DecisionView, DeviceKind, ErrorCode, FailRequest, FileDecisionRequest, FileExpectationRequest,
    ListDecisionsQuery, ListDevicesQuery, ListExpectationsQuery, MoveExpectationRequest,
    PutTeamRequest, RecordOutcomeRequest, UpdateDecisionRequest,
};
use decisions_core::decision::Visibility;
use decisions_core::expectation::{Move, MoveKind, NewExpectation, NewParty, Standing};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{ActionId, DecisionId, ExpectationId, Repo, TeamName, ThreadId};
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::outcome::Answer;
use pretty_assertions::assert_eq;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::commands::COMMANDS;
use super::service::MSG_NO_LOGIN;
use super::source::{Boxed, RunnerSide};
use super::testing::{ADDRESS, Start, VIEWER, World, pr, settle, snapshot};
use super::types::{
    BringInMeetingRequest, EVENT_DECISIONS_CHANGED, EventsQuery, ExpectationTaskingResponse,
    FollowUpRequest, GoogleMeetState, GoogleMeetStatus, GoogleReadingSettings, MeetingQueue,
    MeetingQueueEntry, MeetingQueueState, PrepareQuestionRequest, RunnerSettingsInput,
    T3ProjectChoice, TaskExpectationRequest, TaskTarget, TaskedThread,
};
use crate::github::decisions::GhPrLife;

const PLATFORM: &str = "dashpay/platform";

fn repo() -> Repo {
    Repo::parse(PLATFORM).unwrap()
}

fn option(id: &str) -> Answer {
    Answer::option(id.parse().unwrap())
}

fn blocking(filing: NewDecision, targets: Vec<LinkTarget>) -> NewDecision {
    NewDecision {
        links: targets.into_iter().map(NewLink::blocks).collect(),
        ..filing
    }
}

fn pull_request(number: u64) -> LinkTarget {
    LinkTarget::pull_request(repo(), number)
}

fn epic(number: u64) -> LinkTarget {
    LinkTarget::Epic {
        repo: repo(),
        number,
        release: false,
        next_step: true,
    }
}

fn waiting_thread(thread: &str) -> LinkTarget {
    LinkTarget::Thread {
        thread: ThreadId::parse(thread).unwrap(),
    }
}

fn ids(views: &[DecisionView]) -> Vec<String> {
    views
        .iter()
        .map(|view| view.decision.id.as_str().to_owned())
        .collect()
}

fn code<T: std::fmt::Debug>(result: Result<T, ApiError>) -> ErrorCode {
    result
        .expect_err("the call was expected to be refused")
        .code
}

/// Records the answer `option` and answers with the decision's actions.
async fn answer(world: &World, view: &DecisionView, choice: &str) -> Vec<Action> {
    world
        .area
        .record_outcome(
            view.decision.id.clone(),
            RecordOutcomeRequest {
                expected_version: view.decision.version,
                answer: option(choice),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
        )
        .await
        .unwrap()
        .actions
}

async fn version(world: &World, id: &DecisionId) -> u64 {
    world
        .area
        .read(id.clone())
        .await
        .unwrap()
        .decision
        .decision
        .version
}

// ----------------------------------------------------------------------
// The contract with the UI.

#[test]
fn should_implement_exactly_the_commands_of_the_ui_contract() {
    let api = include_str!("../../../src/decisions/api.ts");
    let (_, after) = api
        .split_once("export interface TauriContract {")
        .expect("the contract interface");
    let (interface, _) = after.split_once("\n}\n").expect("the end of the interface");
    let mut wanted: Vec<&str> = interface
        .lines()
        .filter_map(|line| line.trim().split_once(':').map(|(name, _)| name.trim()))
        .filter(|name| name.starts_with("decisions_"))
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    assert!(wanted.len() > 30, "{wanted:?}");
    let mut have: Vec<&str> = COMMANDS.to_vec();
    have.sort_unstable();
    assert_eq!(have, wanted);

    // Each is registered with Tauri, for a desktop and a phone alike.
    let lib = include_str!("../lib.rs");
    for command in COMMANDS {
        let registered = format!("            decisions::commands::{command},");
        assert!(lib.contains(&registered), "{command} is not registered");
        let before = lib.split(&registered).next().unwrap();
        assert!(
            !before.trim_end().ends_with("#[cfg(not(mobile))]"),
            "{command} is left out of the phone build"
        );
    }
    assert!(api.contains(&format!(
        "export const TAURI_EVENT = \"{EVENT_DECISIONS_CHANGED}\";"
    )));
}

#[test]
fn should_reject_with_cores_error_body() {
    let refused = super::service::invalid("address", "Use an https:// address.");
    assert_eq!(
        serde_json::to_value(&refused).unwrap(),
        json!({
            "code": "invalid_input",
            "message": "address: Use an https:// address.",
            "problems": [{"field": "address", "message": "Use an https:// address."}],
            "currentVersion": null,
            "retryAfterSeconds": null
        })
    );
}

// ----------------------------------------------------------------------
// The hub, and what it is built from.

#[tokio::test]
async fn should_answer_unavailable_until_github_has_said_who_the_viewer_is() {
    let world = World::start(Start {
        viewer: false,
        ..Start::default()
    });
    let refused = world.area.needs_me().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(refused.message, MSG_NO_LOGIN);
    assert_eq!(code(world.area.who_am_i().await), ErrorCode::Unavailable);
    assert_eq!(
        code(world.area.read(DecisionId::service(1)).await),
        ErrorCode::Unavailable
    );
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 0);

    // The connection can still be told: the service is asked directly.
    let connection = world.area.connection().await;
    assert_eq!(
        serde_json::to_value(&connection).unwrap(),
        json!({"address": ADDRESS, "state": "connected", "login": VIEWER, "message": null})
    );

    // Once the viewer is known the hub is built, once.
    world.app.set_snapshot(snapshot(Some(VIEWER), Vec::new()));
    assert!(world.area.needs_me().await.unwrap().is_empty());
    assert!(world.area.needs_me().await.unwrap().is_empty());
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn should_rebuild_the_hub_when_the_viewer_changes_and_only_then() {
    let world = World::signed_in();
    world.area.hub().await.unwrap();
    world.area.hub().await.unwrap();
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 1);
    // The same login in other letters is the same person.
    world.app.set_snapshot(snapshot(Some("SAM"), Vec::new()));
    world.area.hub().await.unwrap();
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 1);
    world.app.set_snapshot(snapshot(Some("ana"), Vec::new()));
    let hub = world.area.hub().await.unwrap();
    assert_eq!(hub.login().as_str(), "ana");
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn should_say_who_the_viewer_is_with_and_without_a_service() {
    let world = World::signed_in();
    let me = world.area.who_am_i().await.unwrap();
    assert_eq!(me.login.as_str(), VIEWER);
    assert_eq!(me.device.map(|d| d.kind), Some(DeviceKind::Person));

    let alone = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(
        serde_json::to_value(alone.area.who_am_i().await.unwrap()).unwrap(),
        json!({"login": VIEWER, "admin": false, "dcg": false, "device": null})
    );
    // Nothing was asked of any service.
    assert!(alone.service.seen().is_empty());
}

// ----------------------------------------------------------------------
// Routing.

#[tokio::test]
async fn should_keep_a_local_decision_on_this_computer_and_route_by_id() {
    let world = World::signed_in();
    let secret = asking(
        kept_local(World::filing()),
        "Should the unannounced finding be fixed before the release?",
    );
    let local = world.file("local", secret).await;
    assert_eq!(local.decision.id, DecisionId::local(1));
    // Nothing of it reached the service: no call at all was made.
    assert!(
        world
            .service
            .calls()
            .iter()
            .all(|call| *call == "changeStream")
    );

    let team = world.file("team", World::filing()).await;
    assert_eq!(team.decision.id, DecisionId::service(1));

    for id in [&local.decision.id, &team.decision.id] {
        let read = world.area.read(id.clone()).await.unwrap().decision;
        assert_eq!(&read.decision.id, id);
        let commented = world
            .area
            .comment(
                id.clone(),
                AddCommentRequest {
                    kind: Default::default(),
                    text: "Measured: 40 ms.".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(&commented.event.decision, id);
    }
    // The local one's text never reached the service.
    let calls = world.service.calls();
    assert!(calls.contains(&"readDecision") && calls.contains(&"addComment"));
    assert_eq!(world.service.decisions().len(), 1);
    assert!(
        !serde_json::to_string(&world.service.decisions())
            .unwrap()
            .contains("unannounced")
    );

    assert_eq!(
        code(world.area.read(DecisionId::service(99)).await),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(world.area.read(DecisionId::local(99)).await),
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn should_answer_this_computers_part_when_the_service_is_away_and_say_why() {
    let world = World::signed_in();
    let local = world.waiting("local", kept_local(World::filing())).await;
    let team = world.waiting("team", World::filing()).await;
    let both = world.area.needs_me().await.unwrap();
    assert_eq!(both.len(), 2);
    assert!(world.events.connection_states().is_empty());

    world.service.set_reachable(false);
    let mine = world.area.needs_me().await.unwrap();
    assert_eq!(ids(&mine), vec![local.decision.id.as_str().to_owned()]);
    let listed = world
        .area
        .list(ListDecisionsQuery::default())
        .await
        .unwrap();
    assert_eq!(ids(&listed.items), vec!["L-1".to_owned()]);
    assert_eq!(
        world
            .area
            .events(EventsQuery::default())
            .await
            .unwrap()
            .items
            .iter()
            .filter(|entry| entry.event.decision.as_str().starts_with("D-"))
            .count(),
        0
    );
    assert!(
        world
            .area
            .find(serde_json::from_value(json!({"text": "host"})).unwrap())
            .await
            .unwrap()
            .decisions
            .iter()
            .all(|view| view.decision.id.as_str() == "L-1")
    );
    assert!(
        world
            .area
            .inbox(Default::default())
            .await
            .unwrap()
            .items
            .is_empty()
    );
    settle().await;
    // Said once, however many reads found the service away.
    assert_eq!(world.events.connection_states(), vec!["unreachable"]);
    let said = world
        .events
        .all()
        .into_iter()
        .find(|event| event["subject"] == "connection")
        .unwrap();
    assert_eq!(said["connection"]["address"], ADDRESS);
    assert_eq!(said["connection"]["login"], json!(null));
    assert!(
        said["connection"]["message"]
            .as_str()
            .unwrap()
            .contains("could not be reached")
    );

    // A call that needs the service says so itself.
    assert_eq!(
        code(world.area.read(team.decision.id.clone()).await),
        ErrorCode::Unavailable
    );
    // A team filing is kept for later, and the caller is told.
    let queued = world
        .area
        .file(FileDecisionRequest {
            key: key("later"),
            filing: World::filing(),
            thread: None,
            moved: None,
        })
        .await
        .unwrap_err();
    assert_eq!(queued.code, ErrorCode::Unavailable);
    assert!(queued.message.contains("is kept on this computer"));

    world.service.set_reachable(true);
    assert_eq!(world.area.needs_me().await.unwrap().len(), 2);
    settle().await;
    assert_eq!(
        world.events.connection_states(),
        vec!["unreachable", "connected"]
    );
}

#[tokio::test]
async fn should_filter_the_log_by_area_after_the_registers_answered() {
    let world = World::signed_in();
    let in_area = |area: &str, question: &str| NewDecision {
        area: Some(area.to_owned()),
        ..asking(World::filing(), question)
    };
    world
        .file(
            "sdk",
            in_area("sdk", "Which fetch call should the SDK keep?"),
        )
        .await;
    world
        .file("drive", in_area("drive", "Which index should Drive keep?"))
        .await;
    world
        .file(
            "local",
            kept_local(in_area("SDK", "Is the SDK finding public yet?")),
        )
        .await;

    let all = world
        .area
        .events(serde_json::from_value(json!({"kind": "filed"})).unwrap())
        .await
        .unwrap();
    assert_eq!(all.items.len(), 3);
    let sdk = world
        .area
        .events(serde_json::from_value(json!({"kind": "filed", "area": "Sdk"})).unwrap())
        .await
        .unwrap();
    let mut found: Vec<&str> = sdk
        .items
        .iter()
        .map(|entry| entry.event.decision.as_str())
        .collect();
    found.sort_unstable();
    assert_eq!(found, vec!["D-1", "L-1"]);
    // One decision's history is its register's own.
    let history = world
        .area
        .events(serde_json::from_value(json!({"decision": "L-1"})).unwrap())
        .await
        .unwrap();
    assert!(
        history
            .items
            .iter()
            .all(|entry| entry.event.decision.as_str() == "L-1")
    );
    assert!(!history.items.is_empty());
}

#[tokio::test]
async fn should_pass_a_registers_refusal_on_as_it_was_said() {
    let world = World::signed_in();
    // A decision that is another person's to answer.
    let theirs = world.waiting("theirs", filing_for("ana")).await;
    let refused = world
        .area
        .record_outcome(
            theirs.decision.id.clone(),
            RecordOutcomeRequest {
                expected_version: theirs.decision.version,
                answer: option("A"),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotTheDecider);

    let mine = world.waiting("mine", World::filing()).await;
    let stale = world
        .area
        .record_outcome(
            mine.decision.id.clone(),
            RecordOutcomeRequest {
                expected_version: mine.decision.version + 7,
                answer: option("A"),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionConflict);
    assert_eq!(stale.current_version, Some(mine.decision.version));

    let invalid = world
        .area
        .update(
            mine.decision.id.clone(),
            UpdateDecisionRequest {
                expected_version: mine.decision.version,
                changes: vec![decisions_core::FieldChange::Question(String::new())],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidInput);
    assert!(!invalid.problems.is_empty());

    // The preview changes nothing, and the answer plans what it showed.
    let preview = world
        .area
        .preview_plan(
            mine.decision.id.clone(),
            serde_json::from_value(
                json!({"answer": {"kind": "option", "option": "B"}, "note": null}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    assert!(preview.plan.actions.is_empty());
    assert_eq!(
        version(&world, &mine.decision.id).await,
        mine.decision.version
    );
}

#[tokio::test]
async fn should_reach_people_and_devices_only_through_the_service() {
    let world = World::signed_in();
    let devices = world
        .area
        .devices(ListDevicesQuery::default())
        .await
        .unwrap();
    assert!(devices.devices.iter().any(|d| d.name == "this computer"));
    // A device's token cannot make another token: the service says so.
    assert_eq!(
        code(
            world
                .area
                .create_device(CreateDeviceRequest {
                    name: "another".into(),
                    kind: DeviceKind::Person,
                })
                .await
        ),
        ErrorCode::NotAllowed
    );

    let alone = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(code(alone.area.people().await), ErrorCode::Unavailable);
    let signed_out = World::start(Start {
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(signed_out.area.devices(ListDevicesQuery::default()).await),
        ErrorCode::Unauthorized
    );
}

/// What the UI sends for expectations, as `src/decisions/` writes it: a
/// move with its own fields beside `version` and `null` for what was left
/// out, a filing, and a list query. Core's types have to read each.
#[test]
fn should_read_expectation_requests_as_the_ui_sends_them() {
    let moves = [
        json!({"version": 1, "move": "agree"}),
        json!({"version": 1, "move": "decline", "reason": "Not mine."}),
        json!({"version": 1, "move": "ask", "question": "Which screens?"}),
        json!({"version": 1, "move": "counter", "due": "2027-01-20", "reason": null}),
        json!({"version": 2, "move": "answer", "text": "Phones only."}),
        json!({"version": 2, "move": "accept"}),
        json!({"version": 2, "move": "hold", "reason": null}),
        json!({"version": 2, "move": "propose", "due": "2027-02-01", "note": "Then later."}),
        json!({"version": 3, "move": "deliver", "note": null}),
        json!({"version": 4, "move": "notYet", "reason": "It fails on iOS 17."}),
        json!({"version": 4, "move": "confirm"}),
        json!({"version": 4, "move": "miss", "note": null}),
        json!({"version": 4, "move": "explain", "note": "We waited.", "because": null}),
        json!({"version": 4, "move": "explain", "note": "We waited.",
               "because": {"kind": "expectation", "expectation": "E-3"}}),
        json!({"version": 4, "move": "explain", "note": "We waited.",
               "because": {"kind": "decision", "decision": "D-15"}}),
        json!({"version": 5, "move": "withdraw", "reason": null}),
    ];
    let mut kinds = Vec::new();
    for sent in moves {
        let read: MoveExpectationRequest = serde_json::from_value(sent.clone())
            .unwrap_or_else(|error| panic!("{sent} was not read: {error}"));
        assert_eq!(json!(read.version), sent["version"]);
        kinds.push(read.movement.kind());
    }
    // Every kind of move is among them.
    for kind in MoveKind::ALL {
        assert!(kinds.contains(&kind), "{kind:?} is not covered");
    }
    assert_eq!(
        serde_json::from_value::<MoveExpectationRequest>(json!(
            {"version": 1, "move": "counter", "due": "2027-01-20", "reason": null}
        ))
        .unwrap()
        .movement,
        Move::Counter {
            due: chrono::NaiveDate::from_ymd_opt(2027, 1, 20).unwrap(),
            reason: None
        }
    );

    let filed: FileExpectationRequest = serde_json::from_value(json!({
        "key": "ui-3f0e7a52-8d1c-4b7e-9a51-0c2d4e6f8a10",
        "expectation": {
            "what": "The signer supports the new key type.",
            "why": "",
            "expectedOf": {"kind": "team", "team": "mobile"},
            "due": "2027-01-15",
            "parent": "E-1",
            "project": null,
            "about": [
                {"kind": "epic", "repo": "dashpay/platform", "number": 7005},
                {"kind": "pullRequest", "repo": "dashpay/platform", "number": 6101},
                {"kind": "decision", "decision": "D-15"}
            ]
        }
    }))
    .unwrap();
    assert_eq!(filed.expectation.about.len(), 3);
    assert_eq!(filed.expectation.parent.unwrap().as_str(), "E-1");
    assert!(filed.expectation.project.is_none());

    // The list query as the Tauri command receives it, nulls and all.
    let query: ListExpectationsQuery = serde_json::from_value(json!({
        "show": "closed", "involves": "sam", "parent": "E-1", "cursor": null, "limit": 200
    }))
    .unwrap();
    assert_eq!(
        query.show,
        Some(decisions_core::api::ExpectationFilter::Closed)
    );
    assert_eq!(query.limit, Some(200));
    assert!(query.cursor.is_none());
    let team: PutTeamRequest =
        serde_json::from_value(json!({"title": "Mobile", "lead": "bruno", "members": ["ana"]}))
            .unwrap();
    assert_eq!(team.members, vec![login("ana")]);
}

#[tokio::test]
async fn should_reach_expectations_and_teams_only_through_the_service() {
    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;

    // The viewer is the service's admin, so the team is theirs to make.
    let mobile = TeamName::parse("mobile").unwrap();
    let team = world
        .area
        .put_team(
            mobile.clone(),
            PutTeamRequest {
                title: "Mobile".into(),
                lead: login("ana"),
                members: Vec::new(),
            },
        )
        .await
        .unwrap()
        .team;
    assert_eq!(team.lead, login("ana"));
    assert_eq!(world.area.teams().await.unwrap().teams, vec![team]);

    // An expectation of the team goes to its lead.
    let due = Utc::now().date_naive() + Days::new(7);
    let filed = world
        .area
        .file_expectation(FileExpectationRequest {
            key: key("expectation"),
            expectation: NewExpectation {
                what: "Post-quantum identity registration is complete on iOS.".into(),
                why: String::new(),
                expected_of: NewParty::Team {
                    team: mobile.clone(),
                },
                due,
                parent: None,
                project: None,
                about: Vec::new(),
            },
            thread: None,
        })
        .await
        .unwrap();
    assert!(!filed.already_existed);
    let view = filed.expectation;
    let id = view.expectation.id.clone();
    assert_eq!(id.as_str(), "E-1");
    assert_eq!(view.waits_on, Some(login("ana")));
    assert_eq!(view.moves, [MoveKind::Propose, MoveKind::Withdraw]);
    let listed = world
        .area
        .expectations(ListExpectationsQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.items, vec![view.clone()]);
    assert_eq!(
        world
            .area
            .expectation(id.clone())
            .await
            .unwrap()
            .expectation,
        view
    );

    // The register's refusals arrive as it said them.
    let not_theirs = world
        .area
        .move_expectation(
            id.clone(),
            MoveExpectationRequest {
                thread: None,
                version: 1,
                movement: Move::Agree,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(not_theirs.code, ErrorCode::NotAllowed);
    assert_eq!(
        not_theirs.message,
        "Only ana, whom it is expected of, can do this."
    );
    let stale = world
        .area
        .move_expectation(
            id.clone(),
            MoveExpectationRequest {
                thread: None,
                version: 9,
                movement: Move::Withdraw { reason: None },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionConflict);
    assert_eq!(stale.current_version, Some(1));

    let moved = world
        .area
        .move_expectation(
            id.clone(),
            MoveExpectationRequest {
                thread: None,
                version: 1,
                movement: Move::Withdraw { reason: None },
            },
        )
        .await
        .unwrap()
        .expectation;
    assert_eq!(moved.standing, Standing::Withdrawn);
    assert_eq!(moved.expectation.version, 2);
    let trace = world.area.trace_expectation(id.clone()).await.unwrap();
    assert_eq!(trace.of, id);
    assert_eq!(trace.steps.len(), 1);

    world.area.remove_team(mobile).await.unwrap();
    assert!(world.area.teams().await.unwrap().teams.is_empty());

    // The filing and the move are announced, each naming the expectation.
    settle().await;
    let announced: Vec<(String, u64)> = world
        .events
        .all()
        .iter()
        .filter(|event| event["subject"] == "expectation")
        .filter_map(|event| {
            Some((
                event["expectation"].as_str()?.to_owned(),
                event["version"].as_u64()?,
            ))
        })
        .collect();
    assert_eq!(announced, [("E-1".to_owned(), 1), ("E-1".to_owned(), 2)]);

    // There is no expectation on one computer alone.
    let alone = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(
            alone
                .area
                .expectations(ListExpectationsQuery::default())
                .await
        ),
        ErrorCode::Unavailable
    );
    assert_eq!(code(alone.area.teams().await), ErrorCode::Unavailable);
    let signed_out = World::start(Start {
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(signed_out.area.expectation(id).await),
        ErrorCode::Unauthorized
    );
}

/// What the UI sends for questions, as `src/decisions/` writes it: a move
/// with its own fields beside `version` and `null` for what was left out, a
/// new question, and a list query. Core's types have to read each.
#[test]
fn should_read_question_requests_as_the_ui_sends_them() {
    use decisions_core::api::{
        FileQuestionRequest, ListQuestionsQuery, MoveQuestionRequest, QuestionFilter,
    };
    use decisions_core::question::{Move, MoveKind};

    let moves = [
        json!({"version": 1, "move": "answer", "choice": 0, "text": null}),
        json!({"version": 1, "move": "answer", "choice": null, "text": "Only for voting."}),
        json!({"version": 1, "move": "answer", "choice": 1, "text": "Falcon is smaller."}),
        json!({"version": 1, "move": "askBack", "question": "Which keys?"}),
        json!({"version": 2, "move": "clarify", "text": "Voting keys."}),
        json!({"version": 2, "move": "addContext", "text": "The audit starts on Monday."}),
        json!({"version": 3, "move": "withdraw", "reason": null}),
    ];
    let mut kinds = Vec::new();
    for sent in moves {
        let read: MoveQuestionRequest = serde_json::from_value(sent.clone())
            .unwrap_or_else(|error| panic!("{sent} was not read: {error}"));
        assert_eq!(json!(read.version), sent["version"]);
        kinds.push(read.movement.kind());
    }
    // Every kind of move is among them.
    for kind in MoveKind::ALL {
        assert!(kinds.contains(&kind), "{kind:?} is not covered");
    }
    assert_eq!(
        serde_json::from_value::<MoveQuestionRequest>(
            json!({"version": 4, "move": "answer", "choice": 1, "text": null})
        )
        .unwrap()
        .movement,
        Move::Answer {
            choice: Some(1),
            text: None
        }
    );

    let asked: FileQuestionRequest = serde_json::from_value(json!({
        "key": "ui-3f0e7a52-8d1c-4b7e-9a51-0c2d4e6f8a10",
        "question": {
            "question": "Are we using ML-DSA-44 for voting keys?",
            "context": "",
            "askedOf": {"kind": "team", "team": "mobile"},
            "choices": ["Yes", "No"],
            "project": null,
            "blocks": [
                {"kind": "pullRequest", "repo": "dashpay/platform", "number": 6101},
                {"kind": "decision", "decision": "D-15"}
            ],
            "threads": ["thr_wallet"]
        }
    }))
    .unwrap();
    assert_eq!(asked.question.choices, ["Yes", "No"]);
    assert_eq!(asked.question.blocks.len(), 2);
    assert_eq!(asked.question.threads[0].as_str(), "thr_wallet");
    assert!(asked.question.project.is_none());

    // The list query as the Tauri command receives it, nulls and all.
    let query: ListQuestionsQuery = serde_json::from_value(json!({
        "show": "closed", "involves": "sam", "waitsOn": null, "cursor": null, "limit": 200
    }))
    .unwrap();
    assert_eq!(query.show, Some(QuestionFilter::Closed));
    assert_eq!(query.involves, Some(login("sam")));
    assert_eq!(query.limit, Some(200));
    assert!(query.cursor.is_none() && query.waits_on.is_none());
}

#[tokio::test]
async fn should_reach_questions_only_through_the_service() {
    use decisions_core::api::{
        FileQuestionRequest, ListQuestionsQuery, MoveQuestionRequest, QuestionFilter,
    };
    use decisions_core::question::{Move, MoveKind, NewQuestion, State};

    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;

    let asked = world
        .area
        .file_question(FileQuestionRequest {
            key: key("question"),
            question: NewQuestion {
                question: "Are we using ML-DSA-44 for voting keys?".into(),
                context: String::new(),
                asked_of: NewParty::Person {
                    login: login("ana"),
                },
                choices: vec!["Yes".into(), "No".into()],
                project: Some(repo()),
                blocks: Vec::new(),
                threads: Vec::new(),
            },
        })
        .await
        .unwrap();
    assert!(!asked.already_existed);
    let view = asked.question;
    let id = view.question.id.clone();
    assert_eq!(id.as_str(), "Q-1");
    assert_eq!(view.waits_on, Some(login("ana")));
    assert!(!view.needs_me);
    assert_eq!(view.moves, [MoveKind::AddContext, MoveKind::Withdraw]);
    let listed = world
        .area
        .questions(ListQuestionsQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.items, vec![view.clone()]);
    assert_eq!(
        world.area.question(id.clone()).await.unwrap().question,
        view
    );

    // The register's refusals arrive as it said them.
    let not_theirs = world
        .area
        .move_question(
            id.clone(),
            MoveQuestionRequest {
                version: 1,
                movement: Move::Answer {
                    choice: Some(0),
                    text: None,
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(not_theirs.code, ErrorCode::NotAllowed);
    assert_eq!(not_theirs.message, "Only ana, who was asked, can do this.");
    let stale = world
        .area
        .move_question(
            id.clone(),
            MoveQuestionRequest {
                version: 9,
                movement: Move::Withdraw { reason: None },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionConflict);
    assert_eq!(stale.current_version, Some(1));
    let empty = world
        .area
        .move_question(
            id.clone(),
            MoveQuestionRequest {
                version: 1,
                movement: Move::AddContext { text: " ".into() },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(empty.code, ErrorCode::InvalidInput);
    assert_eq!(empty.problems[0].field, "text");

    // The viewer adds context; ana, on her own device, answers.
    let noted = world
        .area
        .move_question(
            id.clone(),
            MoveQuestionRequest {
                version: 1,
                movement: Move::AddContext {
                    text: "The audit starts on Monday.".into(),
                },
            },
        )
        .await
        .unwrap()
        .question;
    assert_eq!(noted.question.version, 2);
    assert_eq!(noted.question.state, State::Asked);
    let ana_token = world.service.token("ana", "ana's mac", DeviceKind::Person);
    let ana = Hub::new(
        decisions_client::Service::Ready(world.service.client(&ana_token)),
        None,
        decisions_client::Outbox::in_memory().unwrap(),
        "ana".parse().unwrap(),
    );
    ana.move_question(
        &id,
        MoveQuestionRequest {
            version: 2,
            movement: Move::Answer {
                choice: Some(0),
                text: None,
            },
        },
    )
    .await
    .unwrap();
    // The viewer finds the answer among the closed questions they asked.
    let closed = world
        .area
        .questions(ListQuestionsQuery {
            involves: Some(login(VIEWER)),
            show: Some(QuestionFilter::Closed),
            ..ListQuestionsQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(closed.items.len(), 1);
    let answer = closed.items[0].question.answer().unwrap();
    assert_eq!(answer.describe(&closed.items[0].question.choices), "Yes");
    assert!(closed.items[0].moves.is_empty());

    // The asking and both moves are announced, each naming the question.
    settle().await;
    let announced: Vec<(String, u64)> = world
        .events
        .all()
        .iter()
        .filter(|event| event["subject"] == "question")
        .filter_map(|event| {
            Some((
                event["question"].as_str()?.to_owned(),
                event["version"].as_u64()?,
            ))
        })
        .collect();
    assert_eq!(
        announced,
        [
            ("Q-1".to_owned(), 1),
            ("Q-1".to_owned(), 2),
            ("Q-1".to_owned(), 3)
        ]
    );

    // There is no question on one computer alone.
    let alone = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(alone.area.questions(ListQuestionsQuery::default()).await),
        ErrorCode::Unavailable
    );
    let signed_out = World::start(Start {
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(signed_out.area.question(id).await),
        ErrorCode::Unauthorized
    );
}

#[tokio::test]
async fn should_reach_the_roadmap_only_through_the_service() {
    use decisions_core::api::{
        CreateEpicRequest, EpicFilter, JoinEpicRequest, LeaveEpicRequest, PutCategoryRequest,
        ReadRoadmapQuery, UpdateEpicRequest,
    };
    use decisions_core::ids::CategoryName;
    use decisions_core::roadmap::{EpicChange, EpicState, IssueRef, Item, NewEpic, Source};

    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;
    let pqai = CategoryName::parse("pqai").unwrap();
    let new_epic = |title: &str, anchor: Option<u64>| NewEpic {
        title: title.into(),
        summary: None,
        category: Some(pqai.clone()),
        project: Some(repo()),
        anchor: anchor.map(|number| IssueRef {
            repo: repo(),
            number,
        }),
        areas: Vec::new(),
        release: None,
    };

    // A category has to exist before an epic names it.
    let early = world
        .area
        .create_epic(CreateEpicRequest {
            key: key("early"),
            epic: new_epic("Segwit", None),
        })
        .await
        .unwrap_err();
    assert_eq!(early.code, ErrorCode::InvalidInput);
    assert_eq!(early.problems[0].field, "category");
    let category = world
        .area
        .put_category(
            pqai.clone(),
            PutCategoryRequest {
                title: "PQAI".into(),
                summary: Some("Post-quantum and AI work.".into()),
            },
        )
        .await
        .unwrap()
        .category;
    assert_eq!(category.title, "PQAI");

    let made = world
        .area
        .create_epic(CreateEpicRequest {
            key: key("segwit"),
            epic: new_epic("Segwit", Some(7005)),
        })
        .await
        .unwrap();
    assert!(!made.already_existed);
    let id = made.epic.epic.id.clone();
    assert_eq!(id.as_str(), "R-1");
    assert_eq!(
        made.epic.epic.made_by,
        Source::Person {
            login: login(VIEWER)
        }
    );
    world
        .area
        .create_epic(CreateEpicRequest {
            key: key("voting"),
            epic: new_epic("Voting keys", None),
        })
        .await
        .unwrap();
    let other = "R-2".parse::<decisions_core::ids::EpicId>().unwrap();

    // A decision that blocks the epic's GitHub issue is in its way.
    let waiting = world
        .waiting("keys", blocking(World::filing(), vec![epic(7005)]))
        .await;
    let read = world.area.epic(id.clone()).await.unwrap().epic;
    assert_eq!(read.in_the_way.decisions, vec![waiting.decision.id.clone()]);

    // The register's refusals arrive as it said them.
    let stale = world
        .area
        .update_epic(
            id.clone(),
            UpdateEpicRequest {
                version: 9,
                changes: vec![EpicChange::Title("Later".into())],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionConflict);
    assert_eq!(stale.current_version, Some(1));
    let taken = world
        .area
        .update_epic(
            other.clone(),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Anchor(Some(IssueRef {
                    repo: repo(),
                    number: 7005,
                }))],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::InvalidInput);
    assert_eq!(taken.problems[0].field, "anchor");

    // An issue joins one epic, and moves to the other when asked.
    let issue = Item::Issue {
        repo: repo(),
        number: 7100,
    };
    let joined = world
        .area
        .join_epic(
            id.clone(),
            JoinEpicRequest {
                version: 1,
                item: issue.clone(),
                move_here: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(joined.epic.counts.issues, 1);
    let elsewhere = world
        .area
        .join_epic(
            other.clone(),
            JoinEpicRequest {
                version: 1,
                item: issue.clone(),
                move_here: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(elsewhere.code, ErrorCode::InvalidTransition);
    assert_eq!(elsewhere.problems[0].field, "move");
    let moved = world
        .area
        .join_epic(
            other.clone(),
            JoinEpicRequest {
                version: 1,
                item: issue.clone(),
                move_here: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(moved.moved_from, Some(id.clone()));
    let left = world
        .area
        .leave_epic(
            other.clone(),
            LeaveEpicRequest {
                version: 2,
                item: issue.clone(),
            },
        )
        .await
        .unwrap()
        .epic;
    assert!(left.epic.items.is_empty());
    assert_eq!(left.epic.left_out, vec![issue]);

    // Done epics leave the open roadmap for the closed one.
    let done = world
        .area
        .update_epic(
            other.clone(),
            UpdateEpicRequest {
                version: 3,
                changes: vec![EpicChange::State(decisions_core::roadmap::StateKind::Done)],
            },
        )
        .await
        .unwrap();
    assert!(done.skipped.is_empty());
    assert!(matches!(done.epic.epic.state, EpicState::Done { .. }));
    let open = world
        .area
        .roadmap(ReadRoadmapQuery::default())
        .await
        .unwrap();
    assert_eq!(open.categories.len(), 1);
    assert_eq!(open.categories[0].epics.len(), 1);
    assert_eq!(open.categories[0].epics[0].epic.id, id);
    let closed = world
        .area
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::Closed),
            area: None,
            detail: None,
            releases: None,
            category: None,
        })
        .await
        .unwrap();
    assert_eq!(closed.categories[0].epics[0].epic.id, other);
    // Goals reads every epic with each part's detail; the list does not.
    let goals = world
        .area
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            area: None,
            detail: Some(true),
            releases: None,
            category: None,
        })
        .await
        .unwrap();
    assert!(goals.categories[0].detail.is_some());
    assert!(open.categories[0].detail.is_none());

    // Removing the category frees its epics.
    world.area.remove_category(pqai.clone()).await.unwrap();
    let all = world
        .area
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            area: None,
            detail: None,
            releases: None,
            category: None,
        })
        .await
        .unwrap();
    assert!(all.categories.is_empty());
    assert_eq!(all.uncategorized.len(), 2);
    assert_eq!(
        code(world.area.remove_category(pqai).await),
        ErrorCode::NotFound
    );

    // Each change is announced as a change of the roadmap. It names the
    // epic when it was a change to one epic, and nothing else.
    settle().await;
    let roadmap_events: Vec<serde_json::Value> = world
        .events
        .all()
        .into_iter()
        .filter(|event| event["subject"] == "roadmap")
        .collect();
    for event in &roadmap_events {
        assert!(event["seq"].as_u64().is_some());
        let fields = event.as_object().map(|o| o.len());
        match event.get("epic") {
            Some(epic) => {
                assert!(epic.as_str().is_some_and(|id| id.starts_with("R-")));
                assert_eq!(fields, Some(4), "{event}");
            }
            None => assert_eq!(fields, Some(3), "{event}"),
        }
    }
    // The category, two epics, a join, the move, the leave, done, removed.
    assert_eq!(roadmap_events.len(), 8);
    // The category made and removed, and the move between two epics,
    // name none.
    assert_eq!(
        roadmap_events
            .iter()
            .filter(|event| event.get("epic").is_none())
            .count(),
        3
    );

    // There is no roadmap on one computer alone.
    let alone = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(alone.area.roadmap(ReadRoadmapQuery::default()).await),
        ErrorCode::Unavailable
    );
    let signed_out = World::start(Start {
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(signed_out.area.epic(id).await),
        ErrorCode::Unauthorized
    );
}

#[tokio::test]
async fn should_import_the_epic_issues_after_a_snapshot_at_most_every_thirty_minutes() {
    use decisions_core::api::{EpicFilter, ReadRoadmapQuery};
    use decisions_core::roadmap::{EpicState, Source, SubIssues};

    use super::roadmap::{EPIC_ISSUES_EVERY, EPIC_ISSUES_RETRY_AFTER, Imported};
    use crate::github::roadmap::GhEpicIssue;

    let issue = |number: u64, open: bool, done: u32| GhEpicIssue {
        number,
        title: format!("Epic {number}"),
        open,
        url: format!("https://github.com/{PLATFORM}/issues/{number}"),
        milestone: Some("v5.2".into()),
        sub_issues: Some((8, done)),
    };
    let roadmap = |world: &World| {
        let area = Arc::clone(&world.area);
        async move {
            area.roadmap(ReadRoadmapQuery {
                show: Some(EpicFilter::All),
                area: None,
                detail: None,
                releases: None,
                category: None,
            })
            .await
            .unwrap()
            .uncategorized
        }
    };

    let world = World::signed_in();
    world
        .app
        .set_epic_issues(PLATFORM, vec![issue(7005, true, 3), issue(7006, false, 8)]);

    // No tracked project: nothing to read.
    assert_eq!(
        world.area.import_epics_once().await.unwrap(),
        Imported::default()
    );
    // A sync that could not read GitHub says nothing about its issues.
    let mut bad = snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]);
    bad.github.ok = false;
    world.app.set_snapshot(bad);
    assert_eq!(
        world.area.import_epics_once().await.unwrap(),
        Imported::default()
    );
    assert!(world.app.epic_queries().is_empty());

    // After a good snapshot: ONE read of the project, and both issues are
    // imported, the closed one as done.
    world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]));
    let first = world.area.import_epics_once().await.unwrap();
    assert_eq!(
        first,
        Imported {
            read: 1,
            reported: 2,
            created: 2,
            left_out: 0
        }
    );
    assert_eq!(world.app.epic_queries(), vec![PLATFORM.to_owned()]);
    let epics = roadmap(&world).await;
    assert_eq!(epics.len(), 2);
    let imported = &epics[0].epic;
    assert_eq!(imported.title, "Epic 7005");
    assert_eq!(imported.made_by, Source::Import);
    assert_eq!(imported.project, Some(repo()));
    assert_eq!(imported.anchor.as_ref().unwrap().number, 7005);
    let observed = imported.observed.as_ref().unwrap();
    assert_eq!(observed.milestone.as_deref(), Some("v5.2"));
    assert_eq!(observed.sub_issues, Some(SubIssues { total: 8, done: 3 }));
    assert!(matches!(epics[1].epic.state, EpicState::Done { .. }));

    // The next snapshots within thirty minutes read nothing.
    for _ in 0..3 {
        assert_eq!(
            world.area.import_epics_once().await.unwrap(),
            Imported::default()
        );
    }
    assert_eq!(world.app.epic_queries().len(), 1);

    // The rule, for times a test makes up: not within thirty minutes,
    // again after, each project once and by itself.
    let importer = super::roadmap::EpicImporter::default();
    let start = tokio::time::Instant::now();
    let tracked = vec![
        PLATFORM.to_owned(),
        "dashpay/grovedb".to_owned(),
        "DashPay/Platform".to_owned(),
    ];
    assert_eq!(
        importer.due(&tracked, start),
        vec![PLATFORM.to_owned(), "dashpay/grovedb".to_owned()]
    );
    importer.note(PLATFORM, start, EPIC_ISSUES_EVERY);
    importer.note("dashpay/grovedb", start, EPIC_ISSUES_RETRY_AFTER);
    assert!(importer.due(&tracked, start).is_empty());
    let soon = start + EPIC_ISSUES_RETRY_AFTER;
    assert_eq!(
        importer.due(&tracked, soon),
        vec!["dashpay/grovedb".to_owned()]
    );
    let nearly = start + EPIC_ISSUES_EVERY - std::time::Duration::from_secs(1);
    assert_eq!(importer.due(&tracked[..1], nearly), Vec::<String>::new());
    assert_eq!(
        importer.due(&tracked[..1], start + EPIC_ISSUES_EVERY),
        vec![PLATFORM.to_owned()]
    );

    // Thirty minutes on, the project is read again: nothing is imported
    // twice, and what was seen is refreshed.
    world.area.importer.forget();
    world
        .app
        .set_epic_issues(PLATFORM, vec![issue(7005, true, 5), issue(7006, false, 8)]);
    let later = world.area.import_epics_once().await.unwrap();
    assert_eq!((later.read, later.reported, later.created), (1, 2, 0));
    let epics = roadmap(&world).await;
    assert_eq!(epics.len(), 2);
    assert_eq!(
        epics[0].epic.observed.as_ref().unwrap().sub_issues,
        Some(SubIssues { total: 8, done: 5 })
    );
}

#[tokio::test]
async fn should_report_where_the_items_of_open_epics_stand_cheaply() {
    use decisions_core::api::{CreateEpicRequest, JoinEpicRequest};
    use decisions_core::roadmap::{GithubState, Item, ItemState, NewEpic};

    use super::items::ItemsReported;
    use crate::github::roadmap::GhItemState;

    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;
    let made = world
        .area
        .create_epic(CreateEpicRequest {
            key: key("items"),
            epic: NewEpic {
                title: "Segwit".into(),
                summary: None,
                category: None,
                project: Some(repo()),
                anchor: None,
                areas: Vec::new(),
                release: None,
            },
        })
        .await
        .unwrap();
    let id = made.epic.epic.id.clone();
    let issue = |number| Item::Issue {
        repo: repo(),
        number,
    };
    let pull = |number| Item::PullRequest {
        repo: repo(),
        number,
    };
    // Pull request 7 is on the app's list; the rest are not.
    for (version, item) in [(1, issue(7100)), (2, pull(7)), (3, pull(6101))] {
        world
            .area
            .join_epic(
                id.clone(),
                JoinEpicRequest {
                    version,
                    item,
                    move_here: false,
                },
            )
            .await
            .unwrap();
    }
    {
        let mut states = world.app.item_states.lock().unwrap();
        states.insert(
            (PLATFORM.to_owned(), 7100),
            GhItemState {
                repo: PLATFORM.into(),
                number: 7100,
                pull_request: false,
                title: "Key rotation".into(),
                state: GithubState::Completed,
                closed_at: Some(Utc::now()),
            },
        );
        states.insert(
            (PLATFORM.to_owned(), 6101),
            GhItemState {
                repo: PLATFORM.into(),
                number: 6101,
                pull_request: true,
                title: "Hybrid signer".into(),
                state: GithubState::Merged,
                closed_at: Some(Utc::now()),
            },
        );
    }

    // A snapshot that could not read GitHub says nothing of its items.
    let mut bad = snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]);
    bad.github.ok = false;
    world.app.set_snapshot(bad);
    assert_eq!(
        world.area.report_epic_items_once().await.unwrap(),
        ItemsReported::default()
    );

    // A good snapshot: ONE query for the two not on the list, and three
    // sightings reported.
    world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]));
    let first = world.area.report_epic_items_once().await.unwrap();
    assert_eq!(
        first,
        ItemsReported {
            ran: true,
            queries: 1,
            asked: 2,
            reported: 3
        }
    );
    let queries = world.app.item_queries.lock().unwrap().clone();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].len(), 2);
    let view = world.area.epic(id.clone()).await.unwrap().epic;
    // Nothing of the epic changed but what was seen.
    assert_eq!(view.epic.version, 4);
    let states: Vec<ItemState> = view
        .item_states
        .unwrap()
        .iter()
        .map(|entry| entry.state)
        .collect();
    assert_eq!(states, [ItemState::Done, ItemState::Open, ItemState::Done]);
    assert_eq!(
        view.epic.items[1].seen.as_ref().unwrap().title,
        "fix: number 7"
    );

    // Within five minutes, nothing runs. After, the done ones are never
    // asked again, and the listed one, unchanged, is not reported again.
    assert!(!world.area.report_epic_items_once().await.unwrap().ran);
    world.area.items.forget();
    let again = world.area.report_epic_items_once().await.unwrap();
    assert_eq!(
        again,
        ItemsReported {
            ran: true,
            ..ItemsReported::default()
        }
    );
    assert_eq!(world.app.item_queries.lock().unwrap().len(), 1);

    // GitHub away: nothing is reported, and the pass does not fail.
    world
        .area
        .join_epic(
            id.clone(),
            JoinEpicRequest {
                version: 4,
                item: issue(7200),
                move_here: false,
            },
        )
        .await
        .unwrap();
    world.area.items.forget();
    world.app.github_fails.store(true, Ordering::SeqCst);
    let away = world.area.report_epic_items_once().await.unwrap();
    assert_eq!((away.queries, away.reported), (1, 0));
}

/// An epic made through the app's own service, with `items` joined in
/// that order: its id and version after.
async fn epic_with(
    world: &World,
    name: &str,
    items: Vec<decisions_core::roadmap::Item>,
) -> (decisions_core::ids::EpicId, u64) {
    use decisions_core::api::{CreateEpicRequest, JoinEpicRequest};
    use decisions_core::roadmap::NewEpic;

    let made = world
        .area
        .create_epic(CreateEpicRequest {
            key: key(name),
            epic: NewEpic {
                title: name.into(),
                summary: None,
                category: None,
                project: Some(repo()),
                anchor: None,
                areas: Vec::new(),
                release: None,
            },
        })
        .await
        .unwrap();
    let id = made.epic.epic.id.clone();
    let mut version = made.epic.epic.version;
    for item in items {
        version = world
            .area
            .join_epic(
                id.clone(),
                JoinEpicRequest {
                    version,
                    item,
                    move_here: false,
                },
            )
            .await
            .unwrap()
            .epic
            .epic
            .version;
    }
    (id, version)
}

#[tokio::test]
async fn should_read_the_items_of_closed_epics_and_see_a_reopened_pull_request() {
    use chrono::Duration as Span;
    use decisions_core::api::{EpicItemReport, ReportEpicItemsRequest, UpdateEpicRequest};
    use decisions_core::roadmap::{EpicChange, GithubState, Item, ItemState, StateKind};

    use crate::github::roadmap::GhItemState;

    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;
    let issue = |number| Item::Issue {
        repo: repo(),
        number,
    };
    let pull = |number| Item::PullRequest {
        repo: repo(),
        number,
    };
    // Closed before any pass read it.
    let (closed, version) = epic_with(&world, "items-closed", vec![issue(7100)]).await;
    world
        .area
        .update_epic(
            closed.clone(),
            UpdateEpicRequest {
                version,
                changes: vec![EpicChange::State(StateKind::Done)],
            },
        )
        .await
        .unwrap();
    // Pull request 7 was seen merged; it is open again on the app's list.
    let (open, _) = epic_with(&world, "items-reopen", vec![pull(7)]).await;
    let long_ago = Utc::now() - Span::days(1);
    world
        .area
        .hub()
        .await
        .unwrap()
        .report_epic_items(ReportEpicItemsRequest {
            items: vec![EpicItemReport {
                item: pull(7),
                title: "fix: number 7".into(),
                state: GithubState::Merged,
                closed_at: Some(long_ago),
                observed_at: long_ago,
            }],
        })
        .await
        .unwrap();
    world.app.item_states.lock().unwrap().insert(
        (PLATFORM.to_owned(), 7100),
        GhItemState {
            repo: PLATFORM.into(),
            number: 7100,
            pull_request: false,
            title: "Key rotation".into(),
            state: GithubState::Completed,
            closed_at: Some(Utc::now()),
        },
    );
    let mut listed = snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]);
    // A snapshot a few minutes old.
    let taken = Utc::now() - Span::minutes(4);
    listed.generated_at = taken;
    world.app.set_snapshot(listed);

    let pass = world.area.report_epic_items_once().await.unwrap();
    assert_eq!((pass.queries, pass.asked, pass.reported), (1, 1, 2));
    let done = world.area.epic(closed).await.unwrap().epic;
    assert_eq!(done.item_states.unwrap()[0].state, ItemState::Done);
    let reopened = world.area.epic(open).await.unwrap().epic;
    let seen = reopened.epic.items[0].seen.clone().unwrap();
    assert_eq!(seen.state, GithubState::Open);
    // Seen as of the snapshot, not of the pass.
    assert_eq!(seen.observed_at, taken);
}

#[tokio::test]
async fn should_ask_again_what_github_or_the_register_did_not_take() {
    use decisions_core::port::{Endpoint, ReportEpicItems};
    use decisions_core::roadmap::{GithubState, Item, ItemState};

    use crate::github::roadmap::GhItemState;

    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;
    let issue = |number| Item::Issue {
        repo: repo(),
        number,
    };
    let (id, _) = epic_with(&world, "items-retry", vec![issue(7100), issue(7101)]).await;
    for number in [7100, 7101] {
        world.app.item_states.lock().unwrap().insert(
            (PLATFORM.to_owned(), number),
            GhItemState {
                repo: PLATFORM.into(),
                number,
                pull_request: false,
                title: format!("Item {number}"),
                state: GithubState::Completed,
                closed_at: Some(Utc::now()),
            },
        );
    }
    world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]));

    // GitHub away: nothing is noted as asked.
    world.app.github_fails.store(true, Ordering::SeqCst);
    let away = world.area.report_epic_items_once().await.unwrap();
    assert_eq!((away.queries, away.reported), (1, 0));
    world.app.github_fails.store(false, Ordering::SeqCst);
    // The register refuses the report: what was read is not noted either.
    world.service.set_busy(&[ReportEpicItems::NAME]);
    world.area.items.allow_pass();
    assert!(world.area.report_epic_items_once().await.is_err());
    assert_eq!(world.app.item_queries.lock().unwrap().len(), 2);
    world.service.set_busy(&[]);
    world.area.connection().await;

    // The next pass asks about both again, and they are reported.
    world.area.items.allow_pass();
    let again = world.area.report_epic_items_once().await.unwrap();
    assert_eq!((again.queries, again.asked, again.reported), (1, 2, 2));
    let states: Vec<ItemState> = world
        .area
        .epic(id)
        .await
        .unwrap()
        .epic
        .item_states
        .unwrap()
        .iter()
        .map(|entry| entry.state)
        .collect();
    assert_eq!(states, [ItemState::Done, ItemState::Done]);
}

#[tokio::test]
async fn should_report_no_epic_issue_when_github_or_the_service_is_away() {
    use decisions_core::api::ReadRoadmapQuery;

    use super::roadmap::Imported;
    use crate::github::roadmap::GhEpicIssue;

    let issue = GhEpicIssue {
        number: 7005,
        title: "Epic 7005".into(),
        open: true,
        url: format!("https://github.com/{PLATFORM}/issues/7005"),
        milestone: None,
        sub_issues: None,
    };
    let tracked = || snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]);

    // GitHub cannot be read: nothing is reported, and it is not asked
    // again at once.
    let world = World::signed_in();
    world.app.set_epic_issues(PLATFORM, vec![issue.clone()]);
    world.app.set_snapshot(tracked());
    world.app.github_fails.store(true, Ordering::SeqCst);
    let failed = world.area.import_epics_once().await.unwrap();
    assert_eq!((failed.read, failed.reported, failed.created), (1, 0, 0));
    world.app.github_fails.store(false, Ordering::SeqCst);
    assert_eq!(
        world.area.import_epics_once().await.unwrap(),
        Imported::default()
    );
    assert_eq!(world.app.epic_queries().len(), 1);
    assert!(
        world
            .area
            .roadmap(ReadRoadmapQuery::default())
            .await
            .unwrap()
            .uncategorized
            .is_empty()
    );

    // Signed out of the service, or with none set up: GitHub is not even
    // read.
    for start in [
        Start {
            token: false,
            ..Start::default()
        },
        Start {
            address: false,
            token: false,
            ..Start::default()
        },
    ] {
        let world = World::start(start);
        world.app.set_epic_issues(PLATFORM, vec![issue.clone()]);
        world.app.set_snapshot(tracked());
        assert_eq!(
            world.area.import_epics_once().await.unwrap(),
            Imported::default()
        );
        assert!(world.app.epic_queries().is_empty());
    }

    // The service does not answer: what was read is not reported, and the
    // project is tried again later, not at once.
    let world = World::signed_in();
    world.area.hub().await.unwrap();
    world.app.set_epic_issues(PLATFORM, vec![issue]);
    world.app.set_snapshot(tracked());
    world.service.set_reachable(false);
    let unsent = world.area.import_epics_once().await.unwrap();
    assert_eq!((unsent.read, unsent.reported), (1, 0));
    world.service.set_reachable(true);
    world.area.importer.forget();
    // The hub has heard the service is away: it is asked again only once
    // the connection is known to be back.
    world.area.connection().await;
    let sent = world.area.import_epics_once().await.unwrap();
    assert_eq!((sent.read, sent.reported, sent.created), (1, 1, 1));
}

#[tokio::test]
async fn should_hand_a_question_to_prepare_to_the_runner_on_a_desktop_only() {
    let request = || PrepareQuestionRequest {
        question: "Are we using ML-DSA-44 for voting keys?".into(),
        context: String::new(),
        asked_of: login("ana"),
        project: repo(),
        blocks: Vec::new(),
    };
    // A phone has no runner, and never acts in T3 Code.
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    let refused = phone.area.prepare_question(request()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.message,
        "Having an agent prepare a question as a decision is only in PR Status on a desktop computer."
    );
    // Even with a runner handed to it, a phone build refuses.
    let runner = Arc::new(RunnerStandIn::default());
    phone.area.set_runner(runner.clone());
    assert_eq!(
        code(phone.area.prepare_question(request()).await),
        ErrorCode::NotAllowed
    );
    assert!(runner.prepared.lock().unwrap().is_empty());

    // A desktop without its runner refuses too; with it, the runner gets
    // the request as it was sent and the thread comes back.
    let world = World::signed_in();
    assert_eq!(
        code(world.area.prepare_question(request()).await),
        ErrorCode::NotAllowed
    );
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    let started = world.area.prepare_question(request()).await.unwrap();
    assert_eq!(
        serde_json::to_value(&started).unwrap(),
        json!({"thread": "thr_prepared"})
    );
    assert_eq!(*runner.prepared.lock().unwrap(), vec![request()]);
}

#[tokio::test]
async fn should_hand_an_expectation_to_task_to_the_runner_on_a_desktop_only() {
    let id = || ExpectationId::parse("E-2").unwrap();
    let request = || TaskExpectationRequest {
        id: id(),
        on: TaskTarget::OtherComputer,
        project: "/src/platform".into(),
        note: "Check the fingerprint first.".into(),
    };
    // A phone has no runner, and never acts in T3 Code.
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    let refused = phone.area.task_expectation(request()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.message,
        "Tasking an agent with an expectation is only in PR Status on a desktop computer."
    );
    assert_eq!(
        code(phone.area.expectation_tasking(id()).await),
        ErrorCode::NotAllowed
    );
    // Even with a runner handed to it, a phone build refuses.
    let runner = Arc::new(RunnerStandIn::default());
    phone.area.set_runner(runner.clone());
    assert_eq!(
        code(phone.area.task_expectation(request()).await),
        ErrorCode::NotAllowed
    );
    assert_eq!(
        code(phone.area.expectation_tasking(id()).await),
        ErrorCode::NotAllowed
    );
    assert!(runner.tasked.lock().unwrap().is_empty());

    // A desktop without its runner refuses too; with it, the runner gets
    // the request as it was sent and the thread comes back.
    let world = World::signed_in();
    assert_eq!(
        code(world.area.task_expectation(request()).await),
        ErrorCode::NotAllowed
    );
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    let started = world.area.task_expectation(request()).await.unwrap();
    assert_eq!(
        serde_json::to_value(&started).unwrap(),
        json!({"thread": "thr_tasked"})
    );
    assert_eq!(*runner.tasked.lock().unwrap(), vec![request()]);
    // What the page reads, as the UI reads it.
    assert_eq!(
        serde_json::to_value(world.area.expectation_tasking(id()).await.unwrap()).unwrap(),
        json!({
            "projects": [{"root": "/src/platform", "repo": "dashpay/platform"}],
            "other": null,
            "started": [{
                "thread": "thr_tasked",
                "project": "/src/platform",
                "environment": null,
                "startedAt": "2026-12-28T09:00:00Z"
            }]
        })
    );
}

// ----------------------------------------------------------------------
// Actions, and what the commands ask of the runner.

#[derive(Default)]
struct RunnerStandIn {
    queued: Mutex<HashMap<String, String>>,
    retried: Mutex<Vec<String>>,
    asked: Mutex<Vec<(String, String)>>,
    prepared: Mutex<Vec<PrepareQuestionRequest>>,
    tasked: Mutex<Vec<TaskExpectationRequest>>,
    /// How many times it was asked to group the roadmap now.
    grouped: std::sync::atomic::AtomicUsize,
    /// What it answers when asked to group the roadmap now.
    grouping_refused: Mutex<Option<ApiError>>,
    woken: std::sync::atomic::AtomicUsize,
    brought_in: Mutex<Vec<BringInMeetingRequest>>,
    forgotten: Mutex<Vec<String>>,
    approved: Mutex<Vec<String>>,
    /// How many times it was asked to ask the service for the Google
    /// client.
    refreshes: std::sync::atomic::AtomicUsize,
    /// The service never answers the asking for the Google client.
    refresh_never_ends: std::sync::atomic::AtomicBool,
}

impl RunnerSide for RunnerStandIn {
    fn queued_reason(&self, action: &ActionId) -> Option<String> {
        self.queued.lock().unwrap().get(action.as_str()).cloned()
    }

    fn retry(&self, failed: &[Action]) {
        self.retried
            .lock()
            .unwrap()
            .extend(failed.iter().map(|action| action.id.as_str().to_owned()));
    }

    fn wake(&self) {
        self.woken.fetch_add(1, Ordering::SeqCst);
    }

    fn ask_follow_up<'a>(
        &'a self,
        _hub: &'a Hub,
        decision: &'a DecisionId,
        text: &'a str,
    ) -> Boxed<'a, Result<(), ApiError>> {
        self.asked
            .lock()
            .unwrap()
            .push((decision.as_str().to_owned(), text.to_owned()));
        Box::pin(async { Ok(()) })
    }

    fn prepare_question<'a>(
        &'a self,
        _hub: &'a Hub,
        request: &'a PrepareQuestionRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>> {
        self.prepared.lock().unwrap().push(request.clone());
        Box::pin(async { Ok(ThreadId::parse("thr_prepared").unwrap()) })
    }

    fn expectation_tasking<'a>(
        &'a self,
        id: &'a ExpectationId,
    ) -> Boxed<'a, ExpectationTaskingResponse> {
        let started = self
            .tasked
            .lock()
            .unwrap()
            .iter()
            .filter(|request| &request.id == id)
            .map(|request| TaskedThread {
                thread: Some(ThreadId::parse("thr_tasked").unwrap()),
                project: request.project.clone(),
                environment: None,
                started_at: "2026-12-28T09:00:00Z".parse().unwrap(),
            })
            .collect();
        Box::pin(async move {
            ExpectationTaskingResponse {
                projects: Some(vec![T3ProjectChoice {
                    root: "/src/platform".to_owned(),
                    repo: Some("dashpay/platform".to_owned()),
                }]),
                other: None,
                started,
            }
        })
    }

    fn task_expectation<'a>(
        &'a self,
        _hub: &'a Hub,
        request: &'a TaskExpectationRequest,
    ) -> Boxed<'a, Result<ThreadId, ApiError>> {
        self.tasked.lock().unwrap().push(request.clone());
        Box::pin(async { Ok(ThreadId::parse("thr_tasked").unwrap()) })
    }

    fn group_roadmap_now<'a>(&'a self, _hub: &'a Hub) -> Boxed<'a, Result<(), ApiError>> {
        self.grouped.fetch_add(1, Ordering::SeqCst);
        let refused = self.grouping_refused.lock().unwrap().clone();
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }

    fn bring_in_meeting(
        &self,
        request: &BringInMeetingRequest,
    ) -> Result<MeetingQueueEntry, ApiError> {
        self.brought_in.lock().unwrap().push(request.clone());
        Ok(MeetingQueueEntry {
            id: "mq_1".to_owned(),
            title: request.title.clone(),
            held_at: request.held_at,
            source: decisions_core::meeting::MeetingSource::Pasted,
            chars: request.text.chars().count(),
            arrived_at: request.held_at,
            state: MeetingQueueState::Waiting,
            needs_approval: false,
            reason: None,
            forget_at: request.held_at,
        })
    }

    fn meeting_queue(&self) -> MeetingQueue {
        MeetingQueue {
            entries: Vec::new(),
        }
    }

    fn forget_meeting(&self, id: &str) -> Result<(), ApiError> {
        self.forgotten.lock().unwrap().push(id.to_owned());
        Ok(())
    }

    fn draft_meeting(&self, id: &str) -> Result<MeetingQueueEntry, ApiError> {
        self.approved.lock().unwrap().push(id.to_owned());
        Err(ApiError::new(ErrorCode::NotFound, "Not here."))
    }

    fn google_status(&self) -> GoogleMeetStatus {
        google_status_of(GoogleMeetState::SignedOut)
    }

    fn refresh_google<'a>(&'a self) -> Boxed<'a, ()> {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
        if self.refresh_never_ends.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        Box::pin(async {})
    }

    fn google_sign_in<'a>(
        &'a self,
        open: super::source::OpenUrl,
    ) -> Boxed<'a, Result<GoogleMeetStatus, ApiError>> {
        // The browser is "opened" with a made-up page; nothing is called.
        let opened = open("https://accounts.example.org/consent");
        Box::pin(async move {
            opened.map_err(|e| ApiError::new(ErrorCode::Unavailable, e.to_string()))?;
            Ok(google_status_of(GoogleMeetState::SignedIn))
        })
    }

    fn google_sign_out<'a>(&'a self) -> Boxed<'a, Result<GoogleMeetStatus, ApiError>> {
        Box::pin(async { Ok(google_status_of(GoogleMeetState::SignedOut)) })
    }

    fn set_google_reading(
        &self,
        settings: &GoogleReadingSettings,
    ) -> Result<GoogleMeetStatus, ApiError> {
        let mut status = google_status_of(GoogleMeetState::SignedOut);
        status.reading = settings.clone();
        Ok(status)
    }
}

fn google_status_of(state: GoogleMeetState) -> GoogleMeetStatus {
    GoogleMeetStatus {
        state,
        email: None,
        notes: false,
        reading: GoogleReadingSettings::default(),
        last_read_at: None,
        message: None,
        sign_in_kept: state == GoogleMeetState::SignedIn,
    }
}

#[tokio::test(start_paused = true)]
async fn should_show_google_meet_without_waiting_long_for_a_service_that_is_slow() {
    // Settings asks the runner to ask the team's service for the Google
    // client first. A service that does not answer holds it up for the
    // short wait and no longer, and what is known already is shown.
    let world = World::signed_in();
    let runner = Arc::new(RunnerStandIn::default());
    runner.refresh_never_ends.store(true, Ordering::SeqCst);
    world.area.set_runner(runner.clone());
    let asked = tokio::time::Instant::now();
    let status = world.area.google().await.unwrap();
    let waited = asked.elapsed();
    assert_eq!(status.state, GoogleMeetState::SignedOut);
    assert_eq!(runner.refreshes.load(Ordering::SeqCst), 1);
    let wait = super::api::GOOGLE_REFRESH_WAIT;
    assert!(
        waited >= wait && waited < wait * 2,
        "Settings waited {waited:?}"
    );

    // One that answers is not waited for beyond its answer.
    runner.refresh_never_ends.store(false, Ordering::SeqCst);
    let asked = tokio::time::Instant::now();
    world.area.google().await.unwrap();
    assert!(asked.elapsed() < wait, "an answer was waited out");
    assert_eq!(runner.refreshes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn should_read_and_settle_meeting_drafts_in_the_teams_service_on_any_device() {
    use decisions_core::api::{
        DiscardMeetingDraftRequest, EditMeetingDraftRequest, FileMeetingRequest, ListMeetingsQuery,
    };
    use decisions_core::meeting::{
        DraftKind, DraftProposal, MeetingDraftState, MeetingSource, NewMeeting, NewMeetingDraft,
    };

    let world = World::signed_in();
    // Handed in as the runner does it, after its thread drafted it.
    let proposal = DraftProposal {
        kind: DraftKind::Question,
        text: "Does the light client ship in 5.2?".to_owned(),
        detail: String::new(),
        who: None,
        who_named: "Ana".to_owned(),
        due: None,
        options: vec!["Yes".to_owned(), "No".to_owned()],
        project: None,
    };
    let filed = world
        .area
        .hub()
        .await
        .unwrap()
        .file_meeting(FileMeetingRequest {
            key: decisions_client::fixtures::key("meeting"),
            meeting: NewMeeting {
                title: "Platform standup".to_owned(),
                held_at: Utc::now(),
                source: MeetingSource::Pasted,
                notes: String::new(),
                skipped: 0,
                drafts: vec![NewMeetingDraft {
                    proposal: proposal.clone(),
                    quote: "We should ask Ana whether the light client ships in 5.2.".to_owned(),
                    said_by: "Sam".to_owned(),
                }],
            },
        })
        .await
        .unwrap();
    let id = filed.meeting.meeting.id.clone();
    let draft = filed.meeting.meeting.drafts[0].id.clone();
    let listed = world
        .area
        .meetings(ListMeetingsQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.items.len(), 1);
    assert_eq!(listed.items[0].new_drafts, 1);

    // Confirming as it stands is refused: nobody is named yet.
    let refused = world
        .area
        .confirm_meeting_draft(
            id.clone(),
            draft.clone(),
            decisions_core::api::ConfirmMeetingDraftRequest {
                expected_version: 1,
                filing: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    assert_eq!(refused.problems[0].field, "who");

    let edited = world
        .area
        .edit_meeting_draft(
            id.clone(),
            draft.clone(),
            EditMeetingDraftRequest {
                expected_version: 1,
                proposal: DraftProposal {
                    detail: "Asked in the standup.".to_owned(),
                    ..proposal
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.meeting.meeting.version, 2);

    // A phone reads and settles drafts too: they live in the team's
    // service, and nothing about them is kept on a device.
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    assert!(
        phone
            .area
            .meetings(ListMeetingsQuery::default())
            .await
            .unwrap()
            .items
            .is_empty()
    );
    let stale = world
        .area
        .discard_meeting_draft(
            id.clone(),
            draft.clone(),
            DiscardMeetingDraftRequest {
                expected_version: 1,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionConflict);
    let discarded = world
        .area
        .discard_meeting_draft(
            id.clone(),
            draft,
            DiscardMeetingDraftRequest {
                expected_version: 2,
            },
        )
        .await
        .unwrap();
    assert_eq!(discarded.meeting.new_drafts, 0);
    assert!(matches!(
        discarded.meeting.meeting.drafts[0].state,
        MeetingDraftState::Discarded { .. }
    ));
    assert!(discarded.meeting.meeting.drafts[0].content.is_none());
    assert_eq!(world.area.meeting(id).await.unwrap().meeting.new_drafts, 0);
}

#[tokio::test]
async fn should_hand_meetings_on_this_computer_to_the_runner_on_a_desktop_only() {
    let request = || BringInMeetingRequest {
        title: "Platform standup".to_owned(),
        held_at: Utc::now(),
        text: "Ana: Morning.".to_owned(),
    };
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    let runner = Arc::new(RunnerStandIn::default());
    phone.area.set_runner(runner.clone());
    let refused = phone.area.bring_in_meeting(request()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.message,
        "Meetings are brought in and drafted only in PR Status on a desktop computer."
    );
    assert_eq!(
        phone.area.meeting_queue().unwrap_err().code,
        ErrorCode::NotAllowed
    );
    assert_eq!(
        phone.area.forget_meeting("mq_1").unwrap_err().code,
        ErrorCode::NotAllowed
    );
    assert!(runner.brought_in.lock().unwrap().is_empty());

    let world = World::signed_in();
    assert_eq!(
        world.area.bring_in_meeting(request()).unwrap_err().code,
        ErrorCode::NotAllowed,
        "no runner"
    );
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    let kept = world.area.bring_in_meeting(request()).unwrap();
    assert_eq!(kept.chars, 13);
    let brought_in = runner.brought_in.lock().unwrap().clone();
    assert_eq!(brought_in.len(), 1);
    assert_eq!(brought_in[0].title, "Platform standup");
    assert!(world.area.meeting_queue().unwrap().entries.is_empty());
    world.area.forget_meeting("mq_1").unwrap();
    assert_eq!(*runner.forgotten.lock().unwrap(), vec!["mq_1".to_owned()]);
    assert_eq!(
        world.area.draft_meeting("mq_2").unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(*runner.approved.lock().unwrap(), vec!["mq_2".to_owned()]);
    assert_eq!(
        phone.area.draft_meeting("mq_2").unwrap_err().code,
        ErrorCode::NotAllowed
    );

    // Google Meet is the runner's too, on a desktop only.
    assert_eq!(
        world.area.google().await.unwrap().state,
        GoogleMeetState::SignedOut
    );
    let signed_in = world
        .area
        .google_sign_in(Box::new(|_link: &str| Ok(())))
        .await
        .unwrap();
    assert_eq!(signed_in.state, GoogleMeetState::SignedIn);
    let reading = GoogleReadingSettings {
        organized: true,
        series: vec!["abc-mnop-xyz".to_owned()],
    };
    assert_eq!(
        world
            .area
            .set_google_reading(reading.clone())
            .unwrap()
            .reading,
        reading
    );
    assert_eq!(
        world.area.google_sign_out().await.unwrap().state,
        GoogleMeetState::SignedOut
    );
    let refusals = [
        phone.area.google().await.map(drop),
        phone.area.set_google_reading(reading).map(drop),
        phone.area.google_sign_out().await.map(drop),
        phone
            .area
            .google_sign_in(Box::new(|_link: &str| Ok(())))
            .await
            .map(drop),
    ];
    for refused in refusals {
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotAllowed);
        assert_eq!(
            refused.message,
            "Google Meet is read only by PR Status on a desktop computer."
        );
    }
}

#[tokio::test]
async fn should_hand_group_now_to_the_runner_on_a_desktop_only() {
    // A phone has no runner, and never acts in T3 Code.
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    let refused = phone.area.group_roadmap_now().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.message,
        "Grouping the roadmap is only started from PR Status on a desktop computer."
    );
    // Even with a runner handed to it, a phone build refuses.
    let runner = Arc::new(RunnerStandIn::default());
    phone.area.set_runner(runner.clone());
    assert_eq!(
        code(phone.area.group_roadmap_now().await),
        ErrorCode::NotAllowed
    );
    assert_eq!(runner.grouped.load(Ordering::SeqCst), 0);

    // A desktop without its runner refuses too. With it, the runner is
    // asked once, and what it refuses with reaches the UI as it is.
    let world = World::signed_in();
    assert_eq!(
        code(world.area.group_roadmap_now().await),
        ErrorCode::NotAllowed
    );
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    world.area.group_roadmap_now().await.unwrap();
    assert_eq!(runner.grouped.load(Ordering::SeqCst), 1);
    *runner.grouping_refused.lock().unwrap() = Some(ApiError::new(
        ErrorCode::RateLimited,
        "Today's limit of 5 started threads is reached.",
    ));
    let refused = world.area.group_roadmap_now().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::RateLimited);
    assert_eq!(
        refused.message,
        "Today's limit of 5 started threads is reached."
    );
}

#[tokio::test]
async fn should_show_why_an_action_waits_and_serve_confirm_as_the_retry() {
    let world = World::signed_in();
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());

    let decision = world
        .waiting(
            "threads",
            blocking(World::filing(), vec![waiting_thread("thr_waits")]),
        )
        .await;
    let id = decision.decision.id.clone();
    let planned = answer(&world, &decision, "A").await;
    assert_eq!(planned.len(), 1);
    assert!(matches!(planned[0].kind, ActionKind::MessageThread { .. }));
    let action = planned[0].id.clone();
    runner
        .queued
        .lock()
        .unwrap()
        .insert(action.as_str().to_owned(), "Waiting for a slot.".to_owned());

    // Not confirmed yet: it is not waiting on the runner.
    let before = world.area.actions(id.clone()).await.unwrap();
    assert_eq!(before.actions[0].queued_reason, None);
    assert_eq!(
        serde_json::to_value(&before).unwrap()["actions"][0]["action"]["state"]["state"],
        "awaitingConfirmation"
    );

    let confirm = ConfirmPlanRequest {
        expected_version: version(&world, &id).await,
    };
    let confirmed = world.area.confirm_plan(id.clone(), confirm).await.unwrap();
    assert_eq!(confirmed.actions[0].action.state, ActionState::Planned);
    assert_eq!(
        confirmed.actions[0].queued_reason.as_deref(),
        Some("Waiting for a slot.")
    );
    assert_eq!(
        serde_json::to_value(&confirmed).unwrap()["actions"][0]["queuedReason"],
        "Waiting for a slot."
    );
    assert!(runner.retried.lock().unwrap().is_empty());
    assert!(runner.woken.load(Ordering::SeqCst) >= 1);

    // Confirming again with nothing failed is the register's own refusal.
    assert_eq!(
        code(world.area.confirm_plan(id.clone(), confirm).await),
        ErrorCode::InvalidTransition
    );

    // The action fails on this computer.
    let hub = world.area.hub().await.unwrap();
    hub.claim_action(&action, ClaimRequest::default())
        .await
        .unwrap();
    hub.fail_action(
        &action,
        FailRequest {
            error: "T3 Code was not running.".into(),
        },
    )
    .await
    .unwrap();

    // Retry: only the decider, at the version they saw.
    assert_eq!(
        code(
            world
                .area
                .confirm_plan(
                    id.clone(),
                    ConfirmPlanRequest {
                        expected_version: confirm.expected_version + 5
                    }
                )
                .await
        ),
        ErrorCode::VersionConflict
    );
    assert!(runner.retried.lock().unwrap().is_empty());
    let retried = world.area.confirm_plan(id.clone(), confirm).await.unwrap();
    assert!(matches!(
        retried.actions[0].action.state,
        ActionState::Failed { .. }
    ));
    assert_eq!(
        *runner.retried.lock().unwrap(),
        vec![action.as_str().to_owned()]
    );
}

#[tokio::test]
async fn should_refuse_a_retry_by_someone_who_is_not_the_decider() {
    let world = World::signed_in();
    // Ana's to decide; the thread that waits is the viewer's, so the
    // action is the viewer's computer's to run.
    let decision = world
        .waiting(
            "theirs",
            blocking(filing_for("ana"), vec![waiting_thread("thr_waits")]),
        )
        .await;
    let id = decision.decision.id.clone();
    // Ana answers and confirms, on her own device.
    let ana_token = world.service.token("ana", "ana's mac", DeviceKind::Person);
    let ana = Hub::new(
        decisions_client::Service::Ready(world.service.client(&ana_token)),
        None,
        decisions_client::Outbox::in_memory().unwrap(),
        "ana".parse().unwrap(),
    );
    let answered = ana
        .record_outcome(
            &id,
            RecordOutcomeRequest {
                expected_version: decision.decision.version,
                answer: option("A"),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
        )
        .await
        .unwrap();
    let confirm = ConfirmPlanRequest {
        expected_version: answered.decision.decision.version,
    };
    ana.confirm_plan(&id, confirm).await.unwrap();
    let action = answered.actions[0].id.clone();
    let hub = world.area.hub().await.unwrap();
    hub.claim_action(&action, ClaimRequest::default())
        .await
        .unwrap();
    hub.fail_action(
        &action,
        FailRequest {
            error: "It failed.".into(),
        },
    )
    .await
    .unwrap();

    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    assert_eq!(
        code(world.area.confirm_plan(id, confirm).await),
        ErrorCode::NotTheDecider
    );
    assert!(runner.retried.lock().unwrap().is_empty());
}

// ----------------------------------------------------------------------
// Desktop only.

#[tokio::test]
async fn should_refuse_on_a_phone_what_is_desktop_only_and_keep_no_register_there() {
    let phone = World::start(Start {
        desktop: false,
        ..Start::default()
    });
    assert_eq!(code(phone.area.runner_settings()), ErrorCode::NotAllowed);
    assert_eq!(
        code(phone.area.set_runner_settings(RunnerSettingsInput {
            enabled: true,
            max_starts_per_day: 5.0,
            grade_new_decisions: true,
            group_roadmap: false,
            draft_meetings: false,
            answer_whats_left: false,
            run_qa: false,
        })),
        ErrorCode::NotAllowed
    );
    assert!(!phone.app.settings.lock().unwrap().runner.enabled);
    assert_eq!(
        code(
            phone
                .area
                .change_type(
                    DecisionId::local(1),
                    ChangeTypeRequest {
                        expected_version: 1,
                        visibility: Visibility::Team,
                    }
                )
                .await
        ),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(
            phone
                .area
                .preview_move(DecisionId::local(1), Visibility::Team)
                .await
        ),
        ErrorCode::NotAllowed
    );
    assert_eq!(
        code(
            phone
                .area
                .ask_follow_up(
                    DecisionId::service(1),
                    FollowUpRequest {
                        text: "Why B?".into()
                    }
                )
                .await
        ),
        ErrorCode::NotAllowed
    );

    // The team's decisions work; a hub there has no register of its own.
    let team = phone.file("team", World::filing()).await;
    assert_eq!(team.decision.id, DecisionId::service(1));
    assert_eq!(
        *phone.area.test_hubs().setups.lock().unwrap(),
        vec![(true, false)]
    );
    assert!(phone.area.test_local().is_none());
    assert_eq!(
        code(
            phone
                .area
                .file(FileDecisionRequest {
                    key: key("local"),
                    filing: kept_local(World::filing()),
                    thread: None,
                    moved: None,
                })
                .await
        ),
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn should_move_a_local_decision_to_the_team_on_the_desktop() {
    let world = World::signed_in();
    let mut filing = kept_local(World::filing());
    filing.why_it_matters = "An audit named it, and L-9 waits on it.".to_owned();
    let local = world.waiting("local", filing).await;
    let warnings = world
        .area
        .preview_move(local.decision.id.clone(), Visibility::Restricted)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&warnings).unwrap(),
        json!({
            "id": "L-1",
            "version": local.decision.version,
            "staysBehind": [],
            "mentions": [{"place": "why it matters", "decision": "L-9"}],
            "securitySigns": [{"place": "why it matters", "words": "audit"}],
        })
    );
    let moved = world
        .area
        .change_type(
            local.decision.id.clone(),
            ChangeTypeRequest {
                expected_version: local.decision.version,
                visibility: Visibility::Team,
            },
        )
        .await
        .unwrap()
        .decision;
    assert_eq!(moved.decision.id, DecisionId::service(1));
    assert_eq!(
        serde_json::to_value(
            &world
                .area
                .read(local.decision.id.clone())
                .await
                .unwrap()
                .decision
                .decision
                .status
        )
        .unwrap(),
        json!({"state": "replaced", "by": "D-1"})
    );
}

#[tokio::test]
async fn should_keep_the_runner_settings_within_their_limits() {
    let world = World::signed_in();
    assert_eq!(
        serde_json::to_value(world.area.runner_settings().unwrap()).unwrap(),
        json!({
            "enabled": false,
            "maxStartsPerDay": 5,
            "gradeNewDecisions": true,
            "groupRoadmap": false,
            "draftMeetings": false,
            "answerWhatsLeft": false,
            "runQa": false
        })
    );
    for bad in [0.0, 51.0, 2.5, -1.0, f64::NAN] {
        let refused = world
            .area
            .set_runner_settings(RunnerSettingsInput {
                enabled: true,
                max_starts_per_day: bad,
                grade_new_decisions: true,
                group_roadmap: false,
                draft_meetings: false,
                answer_whats_left: false,
                run_qa: false,
            })
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{bad}");
        assert_eq!(refused.problems[0].field, "maxStartsPerDay");
    }
    assert!(!world.app.settings.lock().unwrap().runner.enabled);

    // The grader's provider and models, set in the file, are left alone.
    world.app.settings.lock().unwrap().runner.grader_provider = "claudeAgent_cliproxy".into();
    world
        .app
        .settings
        .lock()
        .unwrap()
        .runner
        .grader_standard_model = "my-standard-model".into();
    let saved = world
        .area
        .set_runner_settings(
            serde_json::from_value(
                json!({"enabled": true, "maxStartsPerDay": 50, "gradeNewDecisions": false}),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(saved).unwrap(),
        json!({
            "enabled": true,
            "maxStartsPerDay": 50,
            "gradeNewDecisions": false,
            "groupRoadmap": false,
            "draftMeetings": false,
            "answerWhatsLeft": false,
            "runQa": false
        })
    );
    let held = world.app.settings.lock().unwrap().runner.clone();
    assert!(held.enabled && !held.grade_new_decisions);
    assert_eq!(held.max_starts_per_day, 50);
    assert_eq!(held.grader_provider, "claudeAgent_cliproxy");
    assert_eq!(held.grader_model, "claude-fable-5-2");
    assert_eq!(held.grader_standard_model, "my-standard-model");
    // "Group the roadmap on this computer" is off until the person turns
    // it on, and is saved like the rest.
    assert!(!held.group_roadmap);
    let saved = world
        .area
        .set_runner_settings(RunnerSettingsInput {
            enabled: true,
            max_starts_per_day: 50.0,
            grade_new_decisions: false,
            group_roadmap: true,
            draft_meetings: false,
            answer_whats_left: false,
            run_qa: false,
        })
        .unwrap();
    assert!(saved.group_roadmap);
    assert!(world.app.settings.lock().unwrap().runner.group_roadmap);
    // "Draft from meetings on this computer" too.
    assert!(!saved.draft_meetings);
    let saved = world
        .area
        .set_runner_settings(RunnerSettingsInput {
            enabled: true,
            max_starts_per_day: 50.0,
            grade_new_decisions: false,
            group_roadmap: true,
            draft_meetings: true,
            answer_whats_left: false,
            run_qa: false,
        })
        .unwrap();
    assert!(saved.draft_meetings);
    assert!(world.app.settings.lock().unwrap().runner.draft_meetings);
    // "Answer “What's left?” on this computer" too.
    assert!(!saved.answer_whats_left);
    let saved = world
        .area
        .set_runner_settings(RunnerSettingsInput {
            enabled: true,
            max_starts_per_day: 50.0,
            grade_new_decisions: false,
            group_roadmap: true,
            draft_meetings: true,
            answer_whats_left: true,
            run_qa: false,
        })
        .unwrap();
    assert!(saved.answer_whats_left);
    assert!(world.app.settings.lock().unwrap().runner.answer_whats_left);
    // "Run QA on this computer" too.
    assert!(!saved.run_qa);
    let saved = world
        .area
        .set_runner_settings(RunnerSettingsInput {
            enabled: true,
            max_starts_per_day: 50.0,
            grade_new_decisions: false,
            group_roadmap: true,
            draft_meetings: true,
            answer_whats_left: true,
            run_qa: true,
        })
        .unwrap();
    assert!(saved.run_qa);
    assert!(world.app.settings.lock().unwrap().runner.run_qa);
    // A config file written before the setting loads, with it off.
    let old: crate::model::RunnerConfig = serde_json::from_value(json!({
        "enabled": true,
        "maxStartsPerDay": 7,
        "gradeNewDecisions": true,
        "graderProvider": "claudeAgent",
        "graderModel": "claude-fable-5-2"
    }))
    .unwrap();
    assert!(old.enabled && !old.group_roadmap);
    assert_eq!(old.max_starts_per_day, 7);
    // And with the standard grading model it had no name for.
    assert_eq!(old.grader_standard_model, "claude-opus-5-6");
    assert!(!crate::model::RunnerConfig::default().group_roadmap);
    assert!(!old.draft_meetings);
    assert!(!crate::model::RunnerConfig::default().draft_meetings);
    assert!(!old.answer_whats_left);
    assert!(!crate::model::RunnerConfig::default().answer_whats_left);
    assert!(!old.run_qa);
    assert!(!crate::model::RunnerConfig::default().run_qa);
    assert_eq!(
        old.google_reading,
        crate::model::GoogleReadingConfig::default()
    );

    world.app.save_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        code(world.area.set_runner_settings(RunnerSettingsInput {
            enabled: false,
            max_starts_per_day: 5.0,
            grade_new_decisions: true,
            group_roadmap: false,
            draft_meetings: false,
            answer_whats_left: false,
            run_qa: false,
        })),
        ErrorCode::Unavailable
    );
}

#[tokio::test]
async fn should_hand_a_follow_up_to_the_runner_and_refuse_without_one() {
    let world = World::signed_in();
    let ask = |text: &str| FollowUpRequest { text: text.into() };
    // No runner (it was never set): the same answer as on a phone.
    assert_eq!(
        code(
            world
                .area
                .ask_follow_up(DecisionId::service(1), ask("Why B?"))
                .await
        ),
        ErrorCode::NotAllowed
    );
    let runner = Arc::new(RunnerStandIn::default());
    world.area.set_runner(runner.clone());
    let empty = world
        .area
        .ask_follow_up(DecisionId::service(1), ask("  "))
        .await
        .unwrap_err();
    assert_eq!(empty.code, ErrorCode::InvalidInput);
    assert_eq!(empty.problems[0].field, "text");
    world
        .area
        .ask_follow_up(DecisionId::service(1), ask(" Why B? "))
        .await
        .unwrap();
    assert_eq!(
        *runner.asked.lock().unwrap(),
        vec![("D-1".to_owned(), "Why B?".to_owned())]
    );
}

// ----------------------------------------------------------------------
// The address and the token.

#[tokio::test]
async fn should_apply_the_address_rule_and_forget_the_token_of_an_address_replaced() {
    let world = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    let not_set = world.area.connection().await;
    assert_eq!(serde_json::to_value(&not_set).unwrap()["state"], "notSetUp");
    assert!(not_set.message.unwrap().contains("still work"));

    for bad in [
        "http://decisions.example.org",
        "decisions.example.org",
        "https://x.org/api",
    ] {
        let refused = world.area.set_address(Some(bad.into())).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{bad}");
        assert_eq!(refused.problems[0].field, "address");
        assert_eq!(world.app.settings.lock().unwrap().address, None);
    }

    let set = world
        .area
        .set_address(Some(" https://Decisions.Test/ ".into()))
        .await
        .unwrap();
    assert_eq!(set.address.as_deref(), Some(ADDRESS));
    assert_eq!(serde_json::to_value(&set).unwrap()["state"], "signedOut");
    assert_eq!(
        world.app.settings.lock().unwrap().address.as_deref(),
        Some(ADDRESS)
    );

    world.area.sign_in(world.token.clone()).await.unwrap();
    assert_eq!(world.kept().len(), 1);
    // Another address: the token of the old one is not kept around.
    let other = world
        .area
        .set_address(Some("https://other.example.org".into()))
        .await
        .unwrap();
    assert_eq!(other.address.as_deref(), Some("https://other.example.org"));
    assert_eq!(serde_json::to_value(&other).unwrap()["state"], "signedOut");
    assert!(world.kept().is_empty());

    let forgotten = world.area.set_address(None).await.unwrap();
    assert_eq!(forgotten.address, None);
    assert_eq!(
        serde_json::to_value(&forgotten).unwrap()["state"],
        "notSetUp"
    );
    assert_eq!(world.app.settings.lock().unwrap().address, None);

    world.app.save_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        code(world.area.set_address(Some(ADDRESS.into())).await),
        ErrorCode::Unavailable
    );
}

#[tokio::test]
async fn should_keep_a_token_only_when_the_service_says_it_is_the_viewers_own() {
    let world = World::start(Start {
        token: false,
        ..Start::default()
    });
    let account = format!("decisions:{ADDRESS}");

    // Refused by the service: kept nowhere.
    let refused = world
        .area
        .sign_in("dcs_not-a-token".into())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unauthorized);
    assert!(world.kept().is_empty());

    // An agent's token can never answer a decision: the app must hold a
    // person's.
    let agent = world.service.token(VIEWER, "decide", DeviceKind::Agent);
    let refused = world
        .area
        .sign_in(agent.expose().to_owned())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    assert!(
        refused.message.contains("a person's token"),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains(agent.expose()));
    assert!(world.kept().is_empty());

    // A feed token reads the feed and nothing else, not even who it is.
    let feed = world
        .service
        .token(VIEWER, "roadmap tool", DeviceKind::Feed);
    let refused = world
        .area
        .sign_in(feed.expose().to_owned())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    assert!(
        refused.message.contains("reads the feed"),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains(feed.expose()));
    assert!(world.kept().is_empty());

    // Another person's token.
    let theirs = world.service.token("ana", "ana's mac", DeviceKind::Person);
    let refused = world
        .area
        .sign_in(theirs.expose().to_owned())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    assert!(refused.message.contains("belongs to ana"));
    assert!(world.kept().is_empty());

    for nothing in ["", "   ", "two words"] {
        assert_eq!(
            code(world.area.sign_in(nothing.into()).await),
            ErrorCode::InvalidInput
        );
    }
    assert!(world.kept().is_empty());
    assert_eq!(
        serde_json::to_value(world.area.connection().await).unwrap()["state"],
        "signedOut"
    );

    // The viewer's own: kept in the keychain, under the address, and
    // nowhere else.
    let signed_in = world
        .area
        .sign_in(format!("  {}\n", world.token))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&signed_in).unwrap(),
        json!({"address": ADDRESS, "state": "connected", "login": VIEWER, "message": null})
    );
    assert_eq!(
        world.kept(),
        HashMap::from([(account, world.token.clone())])
    );
    assert!(
        !serde_json::to_string(&*world.app.settings.lock().unwrap())
            .unwrap()
            .contains(&world.token)
    );
    assert!(
        !serde_json::to_string(&world.events.all())
            .unwrap()
            .contains(&world.token)
    );
    assert_eq!(
        world.events.connection_states().last().unwrap(),
        "connected"
    );
    // And it works.
    assert_eq!(
        world
            .file("team", World::filing())
            .await
            .decision
            .id
            .as_str(),
        "D-1"
    );

    let signed_out = world.area.sign_out().await.unwrap();
    assert_eq!(
        serde_json::to_value(&signed_out).unwrap()["state"],
        "signedOut"
    );
    assert!(world.kept().is_empty());
    assert_eq!(
        code(world.area.read(DecisionId::service(1)).await),
        ErrorCode::Unauthorized
    );
}

#[tokio::test]
async fn should_need_an_address_before_a_sign_in_and_keep_nothing_the_keychain_refused() {
    let world = World::start(Start {
        address: false,
        token: false,
        ..Start::default()
    });
    assert_eq!(
        code(world.area.sign_in(world.token.clone()).await),
        ErrorCode::InvalidInput
    );

    world.area.set_address(Some(ADDRESS.into())).await.unwrap();
    world.keychain.fail.store(true, Ordering::SeqCst);
    let refused = world.area.sign_in(world.token.clone()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert!(refused.message.contains("not signed in"));
    world.keychain.fail.store(false, Ordering::SeqCst);
    assert!(world.kept().is_empty());
    assert_eq!(
        serde_json::to_value(world.area.connection().await).unwrap()["state"],
        "signedOut"
    );
}

#[tokio::test]
async fn should_read_the_keychain_once_when_commands_arrive_together_and_once_when_it_is_locked() {
    let world = World::signed_in();
    let (needs, who, connection) = tokio::join!(
        world.area.needs_me(),
        world.area.who_am_i(),
        world.area.connection()
    );
    needs.unwrap();
    who.unwrap();
    assert_eq!(
        serde_json::to_value(connection).unwrap()["state"],
        "connected"
    );
    assert_eq!(world.keychain.gets.load(Ordering::SeqCst), 1);
    assert_eq!(world.area.test_hubs().builds.load(Ordering::SeqCst), 1);

    // A keychain that cannot be read counts as signed out for the run: the
    // person is not asked again by every command.
    let locked = World::signed_in();
    locked.keychain.fail.store(true, Ordering::SeqCst);
    for _ in 0..3 {
        assert_eq!(
            serde_json::to_value(locked.area.connection().await).unwrap()["state"],
            "signedOut"
        );
        assert!(locked.area.needs_me().await.unwrap().is_empty());
    }
    assert_eq!(locked.keychain.gets.load(Ordering::SeqCst), 1);
    // Signing in again puts it right.
    locked.keychain.fail.store(false, Ordering::SeqCst);
    locked.area.sign_in(locked.token.clone()).await.unwrap();
    assert_eq!(
        locked
            .file("team", World::filing())
            .await
            .decision
            .id
            .as_str(),
        "D-1"
    );
}

#[tokio::test]
async fn should_read_the_keychain_once_per_run() {
    let world = World::signed_in();
    for _ in 0..3 {
        world.area.needs_me().await.unwrap();
        world.area.connection().await;
        world.area.who_am_i().await.unwrap();
    }
    assert_eq!(world.keychain.gets.load(Ordering::SeqCst), 1);
    // A token the service stops accepting is said, not read again.
    let device = world.area.who_am_i().await.unwrap().device.unwrap();
    world
        .service
        .register()
        .operator_revoke_device(&device.id, chrono::Utc::now())
        .unwrap();
    assert_eq!(code(world.area.people().await), ErrorCode::Unauthorized);
    let connection = world.area.connection().await;
    assert_eq!(
        serde_json::to_value(&connection).unwrap()["state"],
        "signedOut"
    );
    assert!(connection.message.unwrap().contains("did not accept"));
    assert_eq!(world.keychain.gets.load(Ordering::SeqCst), 1);
}

// ----------------------------------------------------------------------
// The change feed.

#[tokio::test]
async fn should_emit_every_change_of_both_registers_and_end_the_feed_of_a_hub_replaced() {
    let world = World::signed_in();
    world.area.hub().await.unwrap();
    settle().await;

    world.file("team", World::filing()).await;
    world.file("local", kept_local(World::filing())).await;
    settle().await;
    let changes = world.events.decision_changes();
    assert!(
        changes.contains(&("D-1".to_owned(), "filed".to_owned())),
        "{changes:?}"
    );
    assert!(
        changes.contains(&("L-1".to_owned(), "filed".to_owned())),
        "{changes:?}"
    );
    // A change says which decision, never what it holds.
    let event = world
        .events
        .all()
        .into_iter()
        .find(|event| event["decision"] == "L-1")
        .unwrap();
    let mut keys: Vec<&str> = event
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["at", "change", "decision", "seq", "subject", "version"]
    );

    // Signing out replaces the hub. The old feed ends: a later change is
    // told once, not once per hub that ever was.
    world.area.sign_out().await.unwrap();
    settle().await;
    world
        .area
        .comment(
            DecisionId::local(1),
            AddCommentRequest {
                kind: Default::default(),
                text: "Still here.".into(),
            },
        )
        .await
        .unwrap();
    settle().await;
    let commented = world
        .events
        .decision_changes()
        .into_iter()
        .filter(|change| change == &("L-1".to_owned(), "commented".to_owned()))
        .count();
    assert_eq!(commented, 1);
}

#[tokio::test]
async fn should_bring_back_a_deferred_local_decision_when_its_date_has_come() {
    let world = World::signed_in();
    let local = world.waiting("local", kept_local(World::filing())).await;
    let id = local.decision.id.clone();
    // Put aside until a moment from now.
    let until = chrono::Utc::now() + chrono::TimeDelta::milliseconds(300);
    let deferred = world
        .area
        .defer(
            id.clone(),
            serde_json::from_value(json!({
                "expectedVersion": local.decision.version,
                "until": {"kind": "date", "at": until.to_rfc3339()}
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&deferred.decision.decision.status).unwrap()["state"],
        "deferred"
    );
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(world.area.needs_me().await.unwrap().is_empty());

    // The date has come. The register on this computer takes its step
    // once a minute: with the clock held, the next minute is now.
    tokio::time::pause();
    let mut back = false;
    for _ in 0..200 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        if !world.area.needs_me().await.unwrap().is_empty() {
            back = true;
            break;
        }
    }
    tokio::time::resume();
    assert!(back, "the deferred decision did not come back");
    assert_eq!(
        ids(&world.area.needs_me().await.unwrap()),
        vec![id.as_str().to_owned()]
    );
}

// ----------------------------------------------------------------------
// Reporting pull request states.

async fn observed(world: &World, id: &DecisionId) -> Vec<(u64, Option<String>, Option<String>)> {
    world
        .area
        .read(id.clone())
        .await
        .unwrap()
        .decision
        .decision
        .links
        .iter()
        .filter_map(|link| match &link.target {
            LinkTarget::PullRequest {
                number, observed, ..
            } => Some((
                *number,
                observed.as_ref().map(|seen| {
                    serde_json::to_value(seen.state)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned()
                }),
                observed
                    .as_ref()
                    .and_then(|seen| seen.head.as_ref())
                    .map(|head| head.as_str().to_owned()),
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn should_report_listed_pull_requests_and_read_the_dropped_ones_in_one_query_once() {
    let world = World::signed_in();
    // Nothing before the first good sync says anything about what merged.
    let decision = world
        .waiting(
            "links",
            blocking(
                World::filing(),
                vec![
                    pull_request(7),
                    pull_request(8),
                    pull_request(9),
                    LinkTarget::pull_request(Repo::parse("dashpay/grovedb").unwrap(), 3),
                ],
            ),
        )
        .await;
    let id = decision.decision.id.clone();
    let mut bad = snapshot(Some(VIEWER), Vec::new());
    bad.github.ok = false;
    world.app.set_snapshot(bad);
    assert_eq!(world.area.observe_once().await.unwrap().reported, 0);
    assert!(world.app.state_queries().is_empty());

    // #7 is on the list. #8 merged and #3 closed, so the list dropped them.
    // GitHub knows nothing of #9.
    world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]));
    {
        let mut known = world.app.pr_states.lock().unwrap();
        known.insert(
            (PLATFORM.into(), 8),
            (GhPrLife::Merged, Some("b".repeat(40))),
        );
        known.insert(("dashpay/grovedb".into(), 3), (GhPrLife::Closed, None));
    }
    let first = world.area.observe_once().await.unwrap();
    assert_eq!((first.asked, first.reported), (3, 3));
    // One query for all three.
    assert_eq!(
        world.app.state_queries(),
        vec![vec![
            (PLATFORM.to_owned(), 8),
            (PLATFORM.to_owned(), 9),
            ("dashpay/grovedb".to_owned(), 3),
        ]]
    );
    assert_eq!(
        observed(&world, &id).await,
        vec![
            (7, Some("open".into()), Some("a".repeat(40))),
            (8, Some("merged".into()), Some("b".repeat(40))),
            (9, None, None),
            (3, Some("closed".into()), None),
        ]
    );

    // Again at once: the merged and the closed one are never read again,
    // the unknown one not within five minutes, and nothing is reported
    // twice.
    world.area.observer.forget_links();
    let second = world.area.observe_once().await.unwrap();
    assert_eq!((second.asked, second.reported), (0, 0));
    assert_eq!(world.app.state_queries().len(), 1);

    // A moved head is news at once.
    let mut moved = pr(PLATFORM, 7, VIEWER);
    moved.head_sha = "c".repeat(40);
    world.app.set_snapshot(snapshot(Some(VIEWER), vec![moved]));
    let third = world.area.observe_once().await.unwrap();
    assert_eq!((third.asked, third.reported), (0, 1));
    assert_eq!(
        observed(&world, &id).await[0],
        (7, Some("open".into()), Some("c".repeat(40)))
    );
    assert_eq!(world.app.state_queries().len(), 1);
}

#[tokio::test]
async fn should_not_ask_github_again_soon_when_it_could_not_be_read() {
    let world = World::signed_in();
    world
        .waiting("links", blocking(World::filing(), vec![pull_request(8)]))
        .await;
    world.app.set_snapshot(snapshot(Some(VIEWER), Vec::new()));
    world.app.github_fails.store(true, Ordering::SeqCst);
    let first = world.area.observe_once().await.unwrap();
    assert_eq!((first.asked, first.reported), (1, 0));
    world.app.github_fails.store(false, Ordering::SeqCst);
    let second = world.area.observe_once().await.unwrap();
    assert_eq!((second.asked, second.reported), (0, 0));
    assert_eq!(world.app.state_queries().len(), 1);
}

#[tokio::test]
async fn should_follow_a_decision_until_what_it_blocked_has_landed() {
    let world = World::signed_in();
    let decision = world
        .waiting("links", blocking(World::filing(), vec![pull_request(7)]))
        .await;
    let id = decision.decision.id.clone();
    world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 7, VIEWER)]));
    world.area.observe_once().await.unwrap();

    // Answered and confirmed. The one thing the answer runs, a comment on
    // the pull request, is reported as posted by this computer.
    let planned = answer(&world, &decision, "A").await;
    assert!(matches!(planned[0].kind, ActionKind::Comment { .. }));
    world
        .area
        .confirm_plan(
            id.clone(),
            ConfirmPlanRequest {
                expected_version: version(&world, &id).await,
            },
        )
        .await
        .unwrap();
    let hub = world.area.hub().await.unwrap();
    hub.claim_action(&planned[0].id, ClaimRequest::default())
        .await
        .unwrap();
    hub.complete_action(
        &planned[0].id,
        decisions_core::api::CompleteActionRequest {
            result: decisions_core::ActionResult::Commented { url: None },
        },
    )
    .await
    .unwrap();
    // Carried out, and still followed: its pull request is open.
    let status = |world: &World| {
        let area = Arc::clone(&world.area);
        let id = id.clone();
        async move {
            serde_json::to_value(&area.read(id).await.unwrap().decision.decision.status).unwrap()
                ["state"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    assert_eq!(status(&world).await, "carriedOut");

    // The pull request merges and drops off the list.
    world.app.set_snapshot(snapshot(Some(VIEWER), Vec::new()));
    world.app.pr_states.lock().unwrap().insert(
        (PLATFORM.into(), 7),
        (GhPrLife::Merged, Some("a".repeat(40))),
    );
    world.area.observer.forget_links();
    let landed = world.area.observe_once().await.unwrap();
    assert_eq!((landed.asked, landed.reported), (1, 1));
    assert_eq!(status(&world).await, "done");
}

mod observer {
    //! The five-minute rules, on times made up by the test.

    use std::collections::HashMap;
    use std::time::Duration;

    use chrono::Utc;
    use decisions_core::ids::Repo;
    use decisions_core::link::PullRequestState;
    use tokio::time::Instant;

    use super::super::observe::{LinkedPr, Observer, SAME_PULL_REQUEST_EVERY};
    use crate::github::decisions::{BATCH, GhPrLife, GhPrObserved};

    fn linked(number: u64, settled: bool) -> LinkedPr {
        LinkedPr {
            repo: Repo::parse("dashpay/platform").unwrap(),
            number,
            settled,
        }
    }

    fn seen(number: u64, state: GhPrLife) -> GhPrObserved {
        GhPrObserved {
            repo: "Dashpay/Platform".into(),
            number,
            state,
            head_sha: Some("a".repeat(40)),
        }
    }

    #[test]
    fn should_ask_about_a_pull_request_at_most_every_five_minutes_and_never_once_it_has_landed() {
        let observer = Observer::default();
        let start = Instant::now();
        let listed = HashMap::new();
        let all = [
            linked(1, false),
            linked(2, false),
            linked(3, false),
            linked(4, true),
        ];

        // The settled one is the registers' already.
        let ask = observer.test_to_ask(&all, &listed, start);
        assert_eq!(
            ask.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        // #1 is open, #2 merged, #3 unknown to GitHub.
        observer.test_note_read(
            &ask,
            &[seen(1, GhPrLife::Open), seen(2, GhPrLife::Merged)],
            start,
        );

        let soon = start + SAME_PULL_REQUEST_EVERY - Duration::from_secs(1);
        assert!(observer.test_to_ask(&all, &listed, soon).is_empty());
        let later = start + SAME_PULL_REQUEST_EVERY;
        assert_eq!(
            observer
                .test_to_ask(&all, &listed, later)
                .iter()
                .map(|(_, n)| *n)
                .collect::<Vec<_>>(),
            vec![1, 3]
        );
        // GitHub answers nothing this time: what was known of #1 stands.
        observer.test_note_read(&[("dashpay/platform".into(), 1)], &[], later);
        let due = observer.test_due(&all, &listed, later, Utc::now());
        assert_eq!(
            due.iter().map(|r| (r.number, r.state)).collect::<Vec<_>>(),
            vec![(1, PullRequestState::Open), (2, PullRequestState::Merged)]
        );
    }

    #[test]
    fn should_ask_about_no_more_than_one_query_holds() {
        let observer = Observer::default();
        let many: Vec<LinkedPr> = (1..=120).map(|n| linked(n, false)).collect();
        let now = Instant::now();
        let first = observer.test_to_ask(&many, &HashMap::new(), now);
        assert_eq!(first.len(), BATCH);
        observer.test_note_read(&first, &[], now);
        // The rest are asked about on the next pass.
        let next = observer.test_to_ask(&many, &HashMap::new(), now);
        assert_eq!(next.len(), BATCH);
        assert_eq!(next[0].1, BATCH as u64 + 1);
    }

    #[test]
    fn should_report_the_same_observation_at_most_every_five_minutes() {
        let observer = Observer::default();
        let start = Instant::now();
        let all = [linked(1, false)];
        let ask = observer.test_to_ask(&all, &HashMap::new(), start);
        observer.test_note_read(&ask, &[seen(1, GhPrLife::Open)], start);

        let first = observer.test_due(&all, &HashMap::new(), start, Utc::now());
        assert_eq!(first.len(), 1);
        observer.test_note_reported(&all, &HashMap::new(), start);
        assert!(
            observer
                .test_due(
                    &all,
                    &HashMap::new(),
                    start + Duration::from_secs(299),
                    Utc::now()
                )
                .is_empty()
        );
        // Still the same after five minutes: said again, for a decision
        // that linked it since.
        assert_eq!(
            observer
                .test_due(
                    &all,
                    &HashMap::new(),
                    start + Duration::from_secs(300),
                    Utc::now()
                )
                .len(),
            1
        );
    }
}
