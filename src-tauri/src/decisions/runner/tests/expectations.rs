//! Tasking an agent with an expectation, on fakes: the register is the
//! real service run in process, T3 Code is a stand-in. No test here starts
//! a real thread.

use chrono::Days;
use decisions_client::fixtures::key;
use decisions_client::{Hub, Outbox, Service};
use decisions_core::api::{DeviceKind, FileExpectationRequest, MoveExpectationRequest};
use decisions_core::expectation::{About, Expectation, Move, NewExpectation, NewParty};
use decisions_core::ids::ExpectationId;
use pretty_assertions::assert_eq;

use super::*;
use crate::decisions::runner::expectations::{MSG_NO_T3, MSG_TASK_SWITCH_OFF};
use crate::decisions::types::{T3ProjectChoice, TaskExpectationRequest, TaskedThread};

const WHAT: &str = "Enroll your release-signing key in the APT publisher keyring.";
const WHY: &str = "Until it is enrolled only ana can publish stable releases.";

/// The hub of `who` on a computer of their own, signed in to the same
/// service.
fn hub_of(bench: &Bench, who: &str) -> Hub {
    let token = bench
        .world
        .service
        .token(who, &format!("{who}'s mac"), DeviceKind::Person);
    Hub::new(
        Service::Ready(bench.world.service.client(&token)),
        None,
        Outbox::in_memory().unwrap(),
        who.parse().unwrap(),
    )
}

fn expected(of: &str) -> NewExpectation {
    NewExpectation {
        what: WHAT.to_owned(),
        why: WHY.to_owned(),
        expected_of: NewParty::Person {
            login: of.parse().unwrap(),
        },
        due: Utc::now().date_naive() + Days::new(7),
        parent: None,
        project: Some(repo()),
        about: vec![About::PullRequest {
            repo: repo(),
            number: 7522,
        }],
    }
}

/// Ana expects something of the viewer.
async fn expected_of_the_viewer(bench: &Bench) -> Expectation {
    hub_of(bench, "ana")
        .file_expectation(FileExpectationRequest {
            key: key("task-expectation"),
            expectation: expected(VIEWER),
            thread: None,
        })
        .await
        .unwrap()
        .expectation
        .expectation
}

fn to_task(id: &ExpectationId) -> TaskExpectationRequest {
    TaskExpectationRequest {
        id: id.clone(),
        project: PROJECT_ROOT.to_owned(),
        note: "  Check the fingerprint against the merged pull request first. ".to_owned(),
    }
}

#[tokio::test]
async fn should_start_one_thread_that_works_on_the_expectation_in_the_chosen_project() {
    let bench = Bench::new();
    bench.set_runner(|runner| {
        runner.grader_provider = "claudeAgent_cliproxy".to_owned();
        runner.grader_model = "claude-test-model".to_owned();
    });
    let expectation = expected_of_the_viewer(&bench).await;
    let id = expectation.id.clone();
    bench.world.service.forget_seen();

    let started = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap();
    assert_eq!(started.thread, thread("thr_1"));

    let starts = bench.t3.starts();
    assert_eq!(starts.len(), 1);
    let start = &starts[0];
    // In the project the person chose, on its default base, with the
    // grader's provider and model, effort high.
    assert_eq!(start.project, PROJECT_ROOT);
    assert_eq!(start.worktree, DEFAULT_REF);
    assert_eq!(start.provider, "claudeAgent_cliproxy");
    assert_eq!(start.model, "claude-test-model");
    assert_eq!(start.effort, "high");
    assert_eq!(start.output_schema, None);
    assert_eq!(start.title, format!("{id}: {WHAT}"));
    let viewer = VIEWER.parse().unwrap();
    assert_eq!(
        start.message,
        brief::render_expectation(&brief::ExpectationBrief {
            expectation: &expectation,
            person: &viewer,
            note: "Check the fingerprint against the merged pull request first.",
            project: Path::new(PROJECT_ROOT),
            repo: Some("Dashpay/Platform"),
            base: DEFAULT_REF,
        })
        .unwrap()
    );
    assert!(start.message.contains("You are doing work for sam."));
    assert!(
        start
            .message
            .contains("- pull request dashpay/platform#7522")
    );

    // It counts against the day's allowance of started threads.
    assert_eq!(bench.state_file().starts.count, 1);
    // The register was read for the expectation and nothing was written
    // to it: no move, no new expectation.
    let calls = bench.world.service.calls();
    assert!(calls.contains(&"readExpectation"), "{calls:?}");
    assert!(
        !calls.contains(&"moveExpectation") && !calls.contains(&"fileExpectation"),
        "{calls:?}"
    );
    assert!(bench.t3.sends().is_empty());

    // The page is told which thread was started, and what there is to
    // choose from.
    let tasking = bench.world.area.expectation_tasking(id).await.unwrap();
    assert_eq!(
        tasking.projects,
        Some(vec![
            T3ProjectChoice {
                root: "/src/scratch".to_owned(),
                repo: None,
            },
            T3ProjectChoice {
                root: PROJECT_ROOT.to_owned(),
                repo: Some("Dashpay/Platform".to_owned()),
            },
        ])
    );
    assert_eq!(tasking.started.len(), 1);
    assert_eq!(tasking.started[0].thread, Some(thread("thr_1")));
    assert_eq!(tasking.started[0].project, PROJECT_ROOT);
}

#[tokio::test]
async fn should_refuse_to_task_an_agent_while_the_switch_is_off() {
    let bench = Bench::with_switch(false);
    let id = ExpectationId::parse("E-1").unwrap();
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(refused.message, MSG_TASK_SWITCH_OFF);
    assert!(
        refused
            .message
            .contains("This computer carries out decisions")
    );
    assert!(bench.t3.starts().is_empty());
    // What there is to choose from is only read, so it is still told.
    let tasking = bench.world.area.expectation_tasking(id).await.unwrap();
    assert_eq!(tasking.projects.map(|projects| projects.len()), Some(2));
    assert_eq!(tasking.started, Vec::<TaskedThread>::new());
}

#[tokio::test]
async fn should_task_an_agent_only_with_an_open_expectation_of_the_viewer() {
    let bench = Bench::new();
    // One the viewer expects of ana is ana's to work on.
    let of_ana = bench
        .world
        .area
        .file_expectation(FileExpectationRequest {
            key: key("of-ana"),
            expectation: expected("ana"),
            thread: None,
        })
        .await
        .unwrap()
        .expectation
        .expectation;
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&of_ana.id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.message,
        format!(
            "{} is expected of ana, so it is theirs to task an agent with.",
            of_ana.id
        )
    );

    // One that does not exist.
    let missing = ExpectationId::parse("E-99").unwrap();
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&missing))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);

    // One that ana took back.
    let mine = expected_of_the_viewer(&bench).await;
    hub_of(&bench, "ana")
        .move_expectation(
            &mine.id,
            MoveExpectationRequest {
                version: mine.version,
                thread: None,
                movement: Move::Withdraw { reason: None },
            },
        )
        .await
        .unwrap();
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&mine.id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidTransition);
    assert_eq!(
        refused.message,
        format!(
            "{} is closed, so there is nothing left to work on.",
            mine.id
        )
    );

    assert!(bench.t3.starts().is_empty());
    assert_eq!(bench.state_file().starts.count, 0);
    assert!(bench.state_file().tasked.is_empty());
}

#[tokio::test]
async fn should_start_only_in_one_of_t3_codes_own_projects() {
    let bench = Bench::new();
    let id = expected_of_the_viewer(&bench).await.id;
    // A folder typed by hand, a path inside a project, and nothing.
    for project in ["/src/elsewhere", "/src/platform/packages", ""] {
        let refused = bench
            .world
            .area
            .task_expectation(TaskExpectationRequest {
                project: project.to_owned(),
                ..to_task(&id)
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{project}");
        assert_eq!(refused.problems.len(), 1);
        assert_eq!(refused.problems[0].field, "project");
        assert_eq!(
            refused.problems[0].message,
            "Choose one of T3 Code's projects on this computer."
        );
    }

    // A note that is too long.
    let refused = bench
        .world
        .area
        .task_expectation(TaskExpectationRequest {
            note: "x".repeat(4_001),
            ..to_task(&id)
        })
        .await
        .unwrap_err();
    assert_eq!(refused.problems[0].field, "note");
    assert_eq!(
        refused.problems[0].message,
        "The note is longer than 4000 characters."
    );

    // The clone does not say what its default branch is.
    *bench.projects.default_ref.lock().unwrap() = None;
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.problems[0].field, "project");
    assert_eq!(
        refused.problems[0].message,
        "The default branch of the clone at /src/platform could not be read, so the thread has nothing to start from."
    );

    // T3 Code is not installed at all.
    *bench.projects.projects.lock().unwrap() = None;
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(refused.message, MSG_NO_T3);
    let tasking = bench.world.area.expectation_tasking(id).await.unwrap();
    assert_eq!(tasking.projects, None);

    assert!(bench.t3.starts().is_empty());
    assert_eq!(bench.state_file().starts.count, 0);
}

#[tokio::test]
async fn should_count_a_tasked_expectation_against_the_days_started_threads() {
    let bench = Bench::new();
    bench.set_runner(|runner| runner.max_starts_per_day = 1);
    let id = expected_of_the_viewer(&bench).await.id;
    bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap();
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::RateLimited);
    assert_eq!(
        refused.message,
        "Today's limit of 1 started threads is reached."
    );
    assert_eq!(bench.t3.starts().len(), 1);

    // Tomorrow there is room again, and the page lists both, newest first.
    bench.pass_time(TimeDelta::days(1));
    bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap();
    let started = bench
        .world
        .area
        .expectation_tasking(id)
        .await
        .unwrap()
        .started;
    assert_eq!(
        started
            .iter()
            .map(|task| task.thread.clone())
            .collect::<Vec<_>>(),
        vec![Some(thread("thr_2")), Some(thread("thr_1"))]
    );
    assert!(started[0].started_at > started[1].started_at);
}

#[tokio::test]
async fn should_say_why_no_thread_was_started_and_note_one_that_may_run() {
    let bench = Bench::new();
    let id = expected_of_the_viewer(&bench).await.id;
    *bench.t3.start_fails.lock().unwrap() = Some(ActFailure::not_done(
        "T3 Code could not start the thread: it is not running.",
    ));
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(
        refused.message,
        "T3 Code could not start the thread: it is not running."
    );
    // Nothing was started for certain: the allowance is untouched and
    // nothing is noted.
    assert_eq!(bench.state_file().starts.count, 0);
    assert!(bench.state_file().tasked.is_empty());

    *bench.t3.start_fails.lock().unwrap() = Some(ActFailure::unclear(
        "T3 Code gave no answer within 180 seconds.",
    ));
    let refused = bench
        .world
        .area
        .task_expectation(to_task(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    // A thread may run: it counts, and the page says so.
    assert_eq!(bench.state_file().starts.count, 1);
    let started = bench
        .world
        .area
        .expectation_tasking(id)
        .await
        .unwrap()
        .started;
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].thread, None);
}
