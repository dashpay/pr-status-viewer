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
use crate::decisions::runner::expectations::{MSG_NO_OTHER, MSG_NO_T3, MSG_TASK_SWITCH_OFF};
use crate::decisions::types::{
    OtherComputerChoice, OtherProjectChoice, T3ProjectChoice, TaskExpectationRequest, TaskTarget,
    TaskedThread,
};
use crate::t3::remote::act::{RemoteProject, RemoteProjects};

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
        on: TaskTarget::ThisComputer,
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
            computer: None,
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

// ---- On the T3 Code on another computer ----

const STUDIO: &str = "Sam's Mac Studio";
const REMOTE_PLATFORM: &str = "7c1d2e3f-0000-4000-8000-000000000001";

/// PR Status is connected to another computer with a sign-in that can
/// start threads, and it has two projects.
fn with_other_computer(bench: &Bench) {
    *bench.world.app.remote.lock().unwrap() = Some(RemoteProjects {
        label: STUDIO.to_owned(),
        projects: vec![
            RemoteProject {
                id: REMOTE_PLATFORM.to_owned(),
                title: "platform".to_owned(),
                root: "/Users/sam/src/platform".to_owned(),
                repo: Some("dashpay/platform".to_owned()),
            },
            RemoteProject {
                id: "p-scratch".to_owned(),
                title: "Scratch notes".to_owned(),
                root: "/Users/sam/scratch".to_owned(),
                repo: None,
            },
        ],
        message: None,
    });
}

fn to_task_there(id: &ExpectationId) -> TaskExpectationRequest {
    TaskExpectationRequest {
        on: TaskTarget::OtherComputer,
        project: REMOTE_PLATFORM.to_owned(),
        ..to_task(id)
    }
}

#[tokio::test]
async fn should_start_the_thread_on_the_other_computer_when_asked_to() {
    let bench = Bench::new();
    with_other_computer(&bench);
    let expectation = expected_of_the_viewer(&bench).await;
    let id = expectation.id.clone();

    let started = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap();
    assert_eq!(started.thread, thread("thr_remote_1"));

    // Nothing was started on this computer.
    assert!(bench.t3.starts().is_empty());
    let starts = bench.world.app.remote_starts.lock().unwrap().clone();
    assert_eq!(starts.len(), 1);
    let start = &starts[0];
    assert_eq!(start.project_id, REMOTE_PLATFORM);
    assert_eq!(start.title, format!("{id}: {WHAT}"));
    assert!(
        start
            .request_id
            .starts_with(&format!("pr-status-task-{id}-")),
        "{}",
        start.request_id
    );
    let viewer = VIEWER.parse().unwrap();
    assert_eq!(
        start.message,
        brief::render_expectation(&brief::ExpectationBrief {
            expectation: &expectation,
            person: &viewer,
            note: "Check the fingerprint against the merged pull request first.",
            project: Path::new("/Users/sam/src/platform"),
            repo: Some("dashpay/platform"),
            computer: Some(STUDIO),
            base: brief::DEFAULT_BRANCH_WORDS,
        })
        .unwrap()
    );
    assert!(start.message.contains(
        "the T3 Code project at /Users/sam/src/platform on Sam's Mac Studio, a clone of dashpay/platform, based on the project's default branch."
    ));

    // It counts against the same allowance, and the page says where it
    // runs and offers both computers.
    assert_eq!(bench.state_file().starts.count, 1);
    let tasking = bench.world.area.expectation_tasking(id).await.unwrap();
    assert_eq!(
        tasking.other,
        Some(OtherComputerChoice {
            label: STUDIO.to_owned(),
            projects: vec![
                OtherProjectChoice {
                    id: REMOTE_PLATFORM.to_owned(),
                    title: "platform".to_owned(),
                    root: "/Users/sam/src/platform".to_owned(),
                    repo: Some("dashpay/platform".to_owned()),
                },
                OtherProjectChoice {
                    id: "p-scratch".to_owned(),
                    title: "Scratch notes".to_owned(),
                    root: "/Users/sam/scratch".to_owned(),
                    repo: None,
                },
            ],
            message: None,
        })
    );
    assert_eq!(tasking.projects.map(|projects| projects.len()), Some(2));
    assert_eq!(tasking.started.len(), 1);
    assert_eq!(tasking.started[0].thread, Some(thread("thr_remote_1")));
    assert_eq!(tasking.started[0].project, "/Users/sam/src/platform");
    assert_eq!(tasking.started[0].environment.as_deref(), Some(STUDIO));
}

#[tokio::test]
async fn should_start_nothing_on_the_other_computer_while_the_switch_is_off() {
    let bench = Bench::with_switch(false);
    with_other_computer(&bench);
    let id = ExpectationId::parse("E-1").unwrap();
    let refused = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    assert_eq!(refused.message, MSG_TASK_SWITCH_OFF);
    assert!(bench.world.app.remote_starts.lock().unwrap().is_empty());
    // What there is to choose from is still told.
    let tasking = bench.world.area.expectation_tasking(id).await.unwrap();
    assert_eq!(
        tasking.other.map(|other| other.label),
        Some(STUDIO.to_owned())
    );
}

#[tokio::test]
async fn should_start_on_the_other_computer_only_in_a_project_it_lists() {
    let bench = Bench::new();
    let id = expected_of_the_viewer(&bench).await.id;

    // No other computer, or a sign-in that only reads.
    let refused = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(refused.message, MSG_NO_OTHER);
    assert_eq!(
        bench
            .world
            .area
            .expectation_tasking(id.clone())
            .await
            .unwrap()
            .other,
        None
    );

    // An id it does not list, and a folder of this computer.
    with_other_computer(&bench);
    for project in ["p-unknown", PROJECT_ROOT, ""] {
        let refused = bench
            .world
            .area
            .task_expectation(TaskExpectationRequest {
                project: project.to_owned(),
                ..to_task_there(&id)
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{project}");
        assert_eq!(refused.problems[0].field, "project");
        assert_eq!(
            refused.problems[0].message,
            "Choose one of T3 Code's projects on Sam's Mac Studio."
        );
    }
    // An id of the other computer names no folder of this one.
    let refused = bench
        .world
        .area
        .task_expectation(TaskExpectationRequest {
            project: REMOTE_PLATFORM.to_owned(),
            ..to_task(&id)
        })
        .await
        .unwrap_err();
    assert_eq!(
        refused.problems[0].message,
        "Choose one of T3 Code's projects on this computer."
    );

    // The other computer does not answer.
    bench
        .world
        .app
        .remote
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .message = Some(
        "It did not answer. Check that the computer is awake and T3 Code is running.".to_owned(),
    );
    let refused = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(
        refused.message,
        "Sam's Mac Studio cannot be asked now. It did not answer. Check that the computer is awake and T3 Code is running."
    );

    assert!(bench.world.app.remote_starts.lock().unwrap().is_empty());
    assert!(bench.t3.starts().is_empty());
    assert_eq!(bench.state_file().starts.count, 0);
    assert!(bench.state_file().tasked.is_empty());
}

#[tokio::test]
async fn should_note_a_start_on_the_other_computer_that_may_run() {
    let bench = Bench::new();
    with_other_computer(&bench);
    let id = expected_of_the_viewer(&bench).await.id;
    *bench.world.app.remote_start_fails.lock().unwrap() =
        Some(ActFailure::not_done("It refused to start the thread."));
    let refused = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(refused.message, "It refused to start the thread.");
    assert_eq!(bench.state_file().starts.count, 0);
    assert!(bench.state_file().tasked.is_empty());

    *bench.world.app.remote_start_fails.lock().unwrap() = Some(ActFailure::unclear(
        "It gave no clear answer to the start. Look in T3 Code there before trying again.",
    ));
    let refused = bench
        .world
        .area
        .task_expectation(to_task_there(&id))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    // A thread may run there: it counts, and the page says so and where.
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
    assert_eq!(started[0].environment.as_deref(), Some(STUDIO));
}
