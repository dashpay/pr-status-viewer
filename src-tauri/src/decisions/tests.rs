//! Tests of the Decisions area: every command's routing and error shape
//! through a hub over the service run in process, the keychain rules on the
//! keychain in memory, the change feed, Goals, and the reports of pull
//! request states. Nothing here reaches a real service, GitHub or T3 Code.

use decisions_client::Hub;
use decisions_client::fixtures::{asking, filing_for, key, restricted};
use decisions_core::Action;
use decisions_core::action::{ActionKind, ActionState};
use decisions_core::api::{
    AddCommentRequest, ApiError, ClaimRequest, ConfirmPlanRequest, CreateDeviceRequest,
    DecisionView, DeviceKind, ErrorCode, FailRequest, FileDecisionRequest, ListDecisionsQuery,
    ListDevicesQuery, RecordOutcomeRequest, UpdateDecisionRequest,
};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{ActionId, DecisionId, Repo, ThreadId};
use decisions_core::link::{LinkTarget, NewLink, PullRequestState};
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
    EVENT_DECISIONS_CHANGED, EventsQuery, FollowUpRequest, GoalKind, MoveToTeamRequest,
    RunnerSettingsInput,
};
use crate::github::decisions::GhPrLife;
use crate::model::{NextActor, NextStep};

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
        json!({"login": VIEWER, "admin": false, "device": null})
    );
    // Nothing was asked of any service.
    assert!(alone.service.seen().is_empty());
}

// ----------------------------------------------------------------------
// Routing.

#[tokio::test]
async fn should_keep_a_restricted_decision_on_this_computer_and_route_by_id() {
    let world = World::signed_in();
    let secret = asking(
        restricted(World::filing()),
        "Should the unannounced finding be fixed before the release?",
    );
    let local = world.file("restricted", secret).await;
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
    // The restricted one's text never reached the service.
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
    let local = world
        .waiting("restricted", restricted(World::filing()))
        .await;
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
            restricted(in_area("SDK", "Is the SDK finding public yet?")),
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

// ----------------------------------------------------------------------
// Actions, and what the commands ask of the runner.

#[derive(Default)]
struct RunnerStandIn {
    queued: Mutex<HashMap<String, String>>,
    retried: Mutex<Vec<String>>,
    asked: Mutex<Vec<(String, String)>>,
    woken: std::sync::atomic::AtomicUsize,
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
        })),
        ErrorCode::NotAllowed
    );
    assert!(!phone.app.settings.lock().unwrap().runner.enabled);
    assert_eq!(
        code(
            phone
                .area
                .move_to_team(
                    DecisionId::local(1),
                    MoveToTeamRequest {
                        expected_version: 1
                    }
                )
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
                    key: key("restricted"),
                    filing: restricted(World::filing()),
                    thread: None,
                })
                .await
        ),
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn should_move_a_restricted_decision_to_the_team_on_the_desktop() {
    let world = World::signed_in();
    let local = world
        .waiting("restricted", restricted(World::filing()))
        .await;
    let moved = world
        .area
        .move_to_team(
            local.decision.id.clone(),
            MoveToTeamRequest {
                expected_version: local.decision.version,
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
        json!({"enabled": false, "maxStartsPerDay": 5, "gradeNewDecisions": true})
    );
    for bad in [0.0, 51.0, 2.5, -1.0, f64::NAN] {
        let refused = world
            .area
            .set_runner_settings(RunnerSettingsInput {
                enabled: true,
                max_starts_per_day: bad,
                grade_new_decisions: true,
            })
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{bad}");
        assert_eq!(refused.problems[0].field, "maxStartsPerDay");
    }
    assert!(!world.app.settings.lock().unwrap().runner.enabled);

    // The grader's provider and model, set in the file, are left alone.
    world.app.settings.lock().unwrap().runner.grader_provider = "claudeAgent_cliproxy".into();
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
        json!({"enabled": true, "maxStartsPerDay": 50, "gradeNewDecisions": false})
    );
    let held = world.app.settings.lock().unwrap().runner.clone();
    assert!(held.enabled && !held.grade_new_decisions);
    assert_eq!(held.max_starts_per_day, 50);
    assert_eq!(held.grader_provider, "claudeAgent_cliproxy");

    world.app.save_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        code(world.area.set_runner_settings(RunnerSettingsInput {
            enabled: false,
            max_starts_per_day: 5.0,
            grade_new_decisions: true,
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
    world.file("local", restricted(World::filing())).await;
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
async fn should_bring_back_a_deferred_restricted_decision_when_its_date_has_come() {
    let world = World::signed_in();
    let local = world
        .waiting("restricted", restricted(World::filing()))
        .await;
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
// Goals.

#[tokio::test]
async fn should_build_goals_from_epics_and_milestones() {
    let world = World::signed_in();
    world
        .app
        .titles
        .lock()
        .unwrap()
        .insert((PLATFORM.into(), 7005), "5.2 roadmap: SDK".into());
    let milestone = |number: u64, author: &str, title: &str| {
        let mut listed = pr(PLATFORM, number, author);
        listed.milestone = Some(title.to_owned());
        listed
    };
    let mut second = milestone(8, "ana", "v5.1.0");
    second.next_step = Some(NextStep {
        stage: "waiting-self-review".into(),
        label: "Your move".into(),
        detail: Some("Bots are done: post /self-reviewed.".into()),
        actor: NextActor::Author,
    });
    let mut later = milestone(30, "ana", "v5.2.0");
    later.next_step = second.next_step.clone();
    world.app.set_snapshot(snapshot(
        Some(VIEWER),
        vec![
            milestone(7, VIEWER, "v5.1.0"),
            second,
            pr(PLATFORM, 9, VIEWER),
            later,
        ],
    ));

    // D-1 holds up the epic and two pull requests, one of them listed.
    let first = world
        .waiting(
            "first",
            blocking(
                World::filing(),
                vec![epic(7005), pull_request(7), pull_request(40)],
            ),
        )
        .await;
    // D-2 is ana's to decide and holds up the same epic.
    let theirs = world
        .waiting(
            "theirs",
            blocking(
                asking(filing_for("ana"), "Which index should Drive keep?"),
                vec![epic(7005), epic(7010)],
            ),
        )
        .await;
    assert_eq!(first.decision.id.as_str(), "D-1");
    assert_eq!(theirs.decision.id.as_str(), "D-2");

    let goals = world.area.goals().await.unwrap();
    let by_id = |id: &str| {
        goals
            .goals
            .iter()
            .find(|goal| goal.id == id)
            .unwrap_or_else(|| panic!("no goal {id} in {:?}", goals.goals))
    };

    let sdk = by_id("epic:dashpay/platform#7005");
    assert_eq!(sdk.kind, GoalKind::Epic);
    assert_eq!(sdk.title, "5.2 roadmap: SDK");
    assert_eq!(sdk.url, "https://github.com/dashpay/platform/issues/7005");
    assert_eq!(sdk.repo.as_str(), PLATFORM);
    assert_eq!(
        sdk.decisions
            .iter()
            .map(DecisionId::as_str)
            .collect::<Vec<_>>(),
        vec!["D-1", "D-2"]
    );
    assert_eq!(sdk.next_step.as_deref(), Some("Decide D-1"));
    assert!(sdk.yours);
    // Its pull requests are the ones its decisions block: the listed one
    // with its title, the other by its name.
    assert_eq!(
        sdk.pull_requests
            .iter()
            .map(|p| (p.number, p.title.as_str(), p.url.as_str(), p.state))
            .collect::<Vec<_>>(),
        vec![
            (
                7,
                "fix: number 7",
                "https://github.com/dashpay/platform/pull/7",
                PullRequestState::Open
            ),
            (
                40,
                "dashpay/platform#40",
                "https://github.com/dashpay/platform/pull/40",
                PullRequestState::Open
            ),
        ]
    );

    // An epic GitHub gave no title for goes by its name. It is ana's.
    let other = by_id("epic:dashpay/platform#7010");
    assert_eq!(other.title, "dashpay/platform#7010");
    assert_eq!(other.url, "https://github.com/dashpay/platform/issues/7010");
    assert_eq!(
        other.next_step.as_deref(),
        Some("Waiting for ana to decide D-2")
    );
    assert!(!other.yours);
    assert!(other.pull_requests.is_empty());

    // A milestone: its open pull requests, and the decision in the way of
    // one of them.
    let v51 = by_id("milestone:dashpay/platform:v5.1.0");
    assert_eq!(v51.kind, GoalKind::Milestone);
    assert_eq!(v51.title, "v5.1.0");
    assert!(
        v51.url
            .starts_with("https://github.com/dashpay/platform/pulls?q=")
    );
    assert!(v51.url.contains("milestone%3A%22v5.1.0%22"));
    assert_eq!(
        v51.pull_requests
            .iter()
            .map(|p| p.number)
            .collect::<Vec<_>>(),
        vec![7, 8]
    );
    assert_eq!(
        v51.decisions
            .iter()
            .map(DecisionId::as_str)
            .collect::<Vec<_>>(),
        vec!["D-1"]
    );
    assert_eq!(v51.next_step.as_deref(), Some("Decide D-1"));
    assert!(v51.yours);

    // No decision in the way: what is next for its first pull request.
    let v52 = by_id("milestone:dashpay/platform:v5.2.0");
    assert!(v52.decisions.is_empty());
    assert_eq!(
        v52.next_step.as_deref(),
        Some("dashpay/platform#30: Bots are done: post /self-reviewed.")
    );
    assert!(!v52.yours);
    // Epics first, then milestones; a pull request without a milestone
    // makes no goal.
    assert_eq!(
        goals
            .goals
            .iter()
            .map(|g| g.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "epic:dashpay/platform#7005",
            "epic:dashpay/platform#7010",
            "milestone:dashpay/platform:v5.1.0",
            "milestone:dashpay/platform:v5.2.0",
        ]
    );
    assert_eq!(
        goals
            .top_decisions
            .iter()
            .map(DecisionId::as_str)
            .collect::<Vec<_>>(),
        vec!["D-1", "D-2"]
    );

    // The titles were one query, and are not asked for again.
    assert_eq!(world.app.title_queries.lock().unwrap().len(), 1);
    assert_eq!(
        world.app.title_queries.lock().unwrap()[0],
        vec![(PLATFORM.to_owned(), 7005), (PLATFORM.to_owned(), 7010)]
    );
    world.area.goals().await.unwrap();
    assert_eq!(world.app.title_queries.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn should_put_the_three_decisions_that_free_the_most_on_top_and_survive_github_being_away() {
    let world = World::signed_in();
    world.app.github_fails.store(true, Ordering::SeqCst);
    let frees = |name: &str, count: u64, start: u64| {
        let targets = (start..start + count).map(pull_request).collect();
        blocking(
            asking(World::filing(), &format!("Question {name}?")),
            targets,
        )
    };
    world.waiting("none", frees("none", 0, 0)).await; // D-1
    world.waiting("three", frees("three", 3, 100)).await; // D-2
    world.waiting("one", frees("one", 1, 200)).await; // D-3
    // Not graded yet: still open, and it frees the most.
    world
        .file("five", {
            let mut filing = frees("five", 5, 300);
            filing.links.push(NewLink::blocks(epic(7005)));
            filing
        })
        .await; // D-4
    world
        .file("local", restricted(frees("local", 2, 400)))
        .await; // L-1

    let goals = world.area.goals().await.unwrap();
    assert_eq!(
        goals
            .top_decisions
            .iter()
            .map(DecisionId::as_str)
            .collect::<Vec<_>>(),
        vec!["D-4", "D-2", "L-1"]
    );
    // GitHub could not be read: the epic goes by its name.
    assert_eq!(goals.goals.len(), 1);
    assert_eq!(goals.goals[0].title, "dashpay/platform#7005");
    assert_eq!(goals.goals[0].pull_requests.len(), 5);

    // No viewer, no goals: there is nobody to build them for.
    let nobody = World::start(Start {
        viewer: false,
        ..Start::default()
    });
    assert_eq!(code(nobody.area.goals().await), ErrorCode::Unavailable);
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
