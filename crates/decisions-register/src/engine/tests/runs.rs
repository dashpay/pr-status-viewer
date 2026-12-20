//! Runs of roadmap jobs ("What's left?"): a person asks, a computer of
//! theirs takes the run, hands its thread's report in or fails it, and the
//! person may stop it.

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::api::{
    AskRoadmapRunRequest, ChangeEvent, ClaimRoadmapRunRequest, ClaimRoadmapRunResponse,
    CompleteRoadmapRunRequest, EpicView, ErrorCode, FailRoadmapRunRequest, ListRoadmapRunsQuery,
    RoadmapRunView, ScopeKind, UpdateEpicRequest,
};
use decisions_core::ids::RoadmapRunId;
use decisions_core::roadmap::runs::whats_left::{CommitEntry, ReportLeftLine, ReportLine};
use decisions_core::roadmap::runs::{
    NextAction, RUN_HOLD_RAN_OUT, RunInput, RunKind, RunReport, RunScope, RunState, RunStateKind,
    WhatsLeftReport, nobody_took_it,
};
use decisions_core::roadmap::{EpicChange, StateKind};
use pretty_assertions::assert_eq;

use super::refused;
use super::roadmap::{category, create, issue, join, new_epic, noon, put_category, rid};
use crate::testing::*;
use crate::{Caller, Register};

/// Noon on 2026-12-20, plus minutes.
fn when(minutes: i64) -> DateTime<Utc> {
    noon(2026, 12, 20) + TimeDelta::minutes(minutes)
}

/// The register with the category `pqai` and its open epic R-1 about
/// dashpay/platform, with issue 7100 joined. Sam made both.
fn roadmap_with_an_epic() -> (Register, EpicView) {
    let register = team();
    put_category(&register, "pqai", "PQAI");
    let mut new = new_epic("Post-quantum keys");
    new.category = Some(category("pqai"));
    new.project = Some(repo("dashpay/platform"));
    let epic = create(&register, &person("sam"), "keys", new);
    let epic = join(&register, &person("sam"), &epic.epic.id, issue(7100));
    (register, epic)
}

fn epic_scope() -> RunScope {
    RunScope::Epic { epic: rid(1) }
}

fn asking(scope: RunScope) -> AskRoadmapRunRequest {
    AskRoadmapRunRequest {
        kind: RunKind::WhatsLeft,
        scope,
    }
}

fn ask(register: &Register, who: &Caller, scope: RunScope, now: DateTime<Utc>) -> RoadmapRunView {
    register
        .ask_roadmap_run(who, asking(scope), now)
        .unwrap()
        .run
}

fn claiming(name: &str) -> ClaimRoadmapRunRequest {
    ClaimRoadmapRunRequest {
        key: key(&format!("whats-left-{name}")),
    }
}

fn claim(
    register: &Register,
    who: &Caller,
    run: &RoadmapRunId,
    name: &str,
    now: DateTime<Utc>,
) -> ClaimRoadmapRunResponse {
    register
        .claim_roadmap_run(who, run, claiming(name), now)
        .unwrap()
}

fn report() -> WhatsLeftReport {
    WhatsLeftReport {
        summary: "Little is done.".to_owned(),
        done: Vec::new(),
        left: vec![ReportLeftLine {
            epic: "R-1".to_owned(),
            text: "Fix the issue.".to_owned(),
            next: NextAction::Build,
            waits_on: String::new(),
            refs: vec!["dashpay/platform#7100".to_owned()],
        }],
        not_listed: vec![ReportLine {
            epic: String::new(),
            text: "An open pull request no epic holds.".to_owned(),
            refs: vec!["dashpay/platform#7200".to_owned()],
        }],
        commits: vec![CommitEntry {
            repository: "dashpay/platform".to_owned(),
            sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        }],
    }
}

fn handing_in(report: WhatsLeftReport) -> CompleteRoadmapRunRequest {
    CompleteRoadmapRunRequest {
        report: RunReport::WhatsLeft(report),
        thread: thread("thr_left"),
        model: "claude-opus-5-5".to_owned(),
    }
}

fn mine(register: &Register, who: &Caller, now: DateTime<Utc>) -> Vec<String> {
    register
        .list_roadmap_runs(
            who,
            ListRoadmapRunsQuery {
                waiting: true,
                ..ListRoadmapRunsQuery::default()
            },
            now,
        )
        .unwrap()
        .scopes
        .into_iter()
        .map(|scope| scope.latest.id.to_string())
        .collect()
}

#[test]
fn should_ask_once_per_scope_while_a_run_waits_and_for_the_askers_computers_only() {
    let (register, _) = roadmap_with_an_epic();
    let changes = register.subscribe();
    let asked = register
        .ask_roadmap_run(&person("sam"), asking(epic_scope()), when(0))
        .unwrap();
    assert!(!asked.already);
    let run = asked.run;
    assert_eq!(run.id.as_str(), "run_1");
    assert_eq!(run.state, RunState::Asked);
    assert_eq!(run.asked_by, login("sam"));
    assert_eq!(run.run_by, login("sam"));
    assert_eq!(run.repo, repo("dashpay/platform"));
    assert_eq!(run.title, "Post-quantum keys");
    match changes.try_recv().unwrap().event {
        ChangeEvent::RoadmapRun { run: named, .. } => assert_eq!(named, run.id),
        other => panic!("{other:?}"),
    }
    // Asked again, from the web page or another person: the same run.
    let again = register
        .ask_roadmap_run(&person("ana"), asking(epic_scope()), when(5))
        .unwrap();
    assert!(again.already);
    assert_eq!(again.run.id, run.id);
    assert!(changes.try_recv().is_err());
    // The category is a scope of its own.
    let pqai = ask(
        &register,
        &person("sam"),
        RunScope::Category {
            category: category("pqai"),
        },
        when(6),
    );
    assert_eq!(pqai.id.as_str(), "run_2");
    assert_eq!(pqai.title, "PQAI");
    // What waits for Sam's computers; Ana's have nothing.
    assert_eq!(
        mine(&register, &mac("sam"), when(7)),
        vec!["run_1", "run_2"]
    );
    assert!(mine(&register, &mac("ana"), when(7)).is_empty());
    let categories = register
        .list_roadmap_runs(
            &person("ana"),
            ListRoadmapRunsQuery {
                about: Some(ScopeKind::Category),
                ..ListRoadmapRunsQuery::default()
            },
            when(7),
        )
        .unwrap();
    assert_eq!(categories.scopes.len(), 1);
    let read = register
        .read_roadmap_run(&person("ana"), &run.id, when(7))
        .unwrap();
    assert_eq!(read.run, run);
}

#[test]
fn should_refuse_to_ask_about_what_is_not_there_or_closed_or_about_no_repository() {
    let (register, epic) = roadmap_with_an_epic();
    let missing = refused(
        register.ask_roadmap_run(
            &person("sam"),
            asking(RunScope::Epic { epic: rid(9) }),
            when(0),
        ),
        ErrorCode::NotFound,
    );
    assert_eq!(missing.message, "There is no epic R-9.");
    refused(
        register.ask_roadmap_run(
            &person("sam"),
            asking(RunScope::Category {
                category: category("gone"),
            }),
            when(0),
        ),
        ErrorCode::NotFound,
    );
    let bare = create(&register, &person("sam"), "bare", new_epic("Bare"));
    let no_project = refused(
        register.ask_roadmap_run(
            &person("sam"),
            asking(RunScope::Epic {
                epic: bare.epic.id.clone(),
            }),
            when(0),
        ),
        ErrorCode::InvalidTransition,
    );
    assert!(
        no_project.message.contains("Set the project"),
        "{}",
        no_project.message
    );
    register
        .update_epic(
            &person("sam"),
            &epic.epic.id,
            UpdateEpicRequest {
                version: epic.epic.version,
                changes: vec![EpicChange::State(StateKind::Done)],
            },
            when(1),
        )
        .unwrap();
    let closed = refused(
        register.ask_roadmap_run(&person("sam"), asking(epic_scope()), when(2)),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        closed.message,
        "R-1 is closed, so there is nothing left in it to ask about."
    );
    refused(
        register.ask_roadmap_run(
            &person("sam"),
            asking(RunScope::Category {
                category: category("pqai"),
            }),
            when(2),
        ),
        ErrorCode::InvalidTransition,
    );
    // The local register holds no roadmap.
    refused(
        local().ask_roadmap_run(&person("sam"), asking(epic_scope()), when(0)),
        ErrorCode::NotAllowed,
    );
}

#[test]
fn should_let_one_computer_of_the_asker_take_a_run_and_answer_the_same_key_again() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    // Not Ana's to take, and not a browser's.
    refused(
        register.claim_roadmap_run(&mac("ana"), &run.id, claiming("ana"), when(1)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.claim_roadmap_run(&person("sam"), &run.id, claiming("web"), when(1)),
        ErrorCode::NotAllowed,
    );
    let taken = claim(&register, &mac("sam"), &run.id, "one", when(1));
    assert_eq!(taken.run.state, RunState::Running);
    assert_eq!(taken.lease_until, when(1) + TimeDelta::hours(3));
    let RunInput::WhatsLeft(input) = &taken.input;
    assert_eq!(input.epics.len(), 1);
    assert_eq!(input.epics[0].items[0].reference, "dashpay/platform#7100");
    assert_eq!(input.repository, repo("dashpay/platform"));
    // The answer was lost: the same key gets the same run back.
    let again = claim(&register, &mac("sam"), &run.id, "one", when(2));
    assert_eq!(again.input, taken.input);
    assert_eq!(again.lease_until, taken.lease_until);
    // Another key, or another computer of Sam's: it runs already.
    let running = refused(
        register.claim_roadmap_run(&mac("sam"), &run.id, claiming("two"), when(2)),
        ErrorCode::InvalidTransition,
    );
    assert!(
        running.message.contains("runs this now"),
        "{}",
        running.message
    );
    refused(
        register.claim_roadmap_run(&on("sam", "laptop"), &run.id, claiming("one"), when(2)),
        ErrorCode::NotAllowed,
    );
    // Once the hold has run out, the same key gets nothing.
    refused(
        register.claim_roadmap_run(&mac("sam"), &run.id, claiming("one"), when(200)),
        ErrorCode::InvalidTransition,
    );
    // Nothing waits for Sam now.
    assert!(mine(&register, &mac("sam"), when(3)).is_empty());
}

#[test]
fn should_keep_an_answer_that_fits_and_refuse_one_that_does_not() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    claim(&register, &mac("sam"), &run.id, "one", when(1));
    let mut bad = report();
    bad.left[0].refs = vec!["D-99".to_owned()];
    let error = refused(
        register.complete_roadmap_run(&mac("sam"), &run.id, handing_in(bad), when(20)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "left[0].refs[0]");
    // Only the computer that holds it hands in.
    refused(
        register.complete_roadmap_run(
            &on("sam", "laptop"),
            &run.id,
            handing_in(report()),
            when(20),
        ),
        ErrorCode::NotAllowed,
    );
    let done = register
        .complete_roadmap_run(&mac("sam"), &run.id, handing_in(report()), when(21))
        .unwrap()
        .run;
    assert_eq!(done.state.kind(), RunStateKind::Done);
    assert_eq!(done.ended_at, Some(when(21)));
    assert_eq!(done.computer.as_deref(), Some("sam's mac-sam"));
    assert_eq!(done.model.as_deref(), Some("claude-opus-5-5"));
    // Asked again: a new run, with the answer beside it.
    let next = ask(&register, &person("sam"), epic_scope(), when(30));
    assert_eq!(next.id.as_str(), "run_2");
    let listed = register
        .list_roadmap_runs(
            &person("sam"),
            ListRoadmapRunsQuery {
                epic: Some(rid(1)),
                ..ListRoadmapRunsQuery::default()
            },
            when(31),
        )
        .unwrap();
    assert_eq!(listed.scopes[0].latest.id, next.id);
    assert_eq!(
        listed.scopes[0].answer.as_ref().map(|run| &run.id),
        Some(&run.id)
    );
    // The next thread is given the last answer.
    let taken = claim(&register, &mac("sam"), &next.id, "two", when(32));
    let RunInput::WhatsLeft(input) = taken.input;
    let previous = input.previous.unwrap();
    assert_eq!(previous.answered_at, when(21));
    assert_eq!(previous.answer.summary, "Little is done.");
}

#[test]
fn should_let_the_holder_fail_a_run() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    claim(&register, &mac("sam"), &run.id, "one", when(1));
    let failing = FailRoadmapRunRequest {
        error: "The thread failed.".to_owned(),
        thread: Some(thread("thr_left")),
    };
    refused(
        register.fail_roadmap_run(&on("sam", "laptop"), &run.id, failing.clone(), when(2)),
        ErrorCode::NotAllowed,
    );
    let failed = register
        .fail_roadmap_run(&mac("sam"), &run.id, failing.clone(), when(2))
        .unwrap()
        .run;
    assert_eq!(
        failed.state,
        RunState::Failed {
            error: "The thread failed.".to_owned()
        }
    );
    assert_eq!(failed.thread, Some(thread("thr_left")));
    refused(
        register.fail_roadmap_run(&mac("sam"), &run.id, failing, when(3)),
        ErrorCode::InvalidTransition,
    );
    // Asked again at once: nothing makes the person wait.
    assert_eq!(
        ask(&register, &person("sam"), epic_scope(), when(4))
            .id
            .as_str(),
        "run_2"
    );
}

#[test]
fn should_let_only_the_asker_stop_a_run_and_refuse_what_its_computer_hands_in_after() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    claim(&register, &mac("sam"), &run.id, "one", when(1));
    refused(
        register.stop_roadmap_run(&person("ana"), &run.id, when(2)),
        ErrorCode::NotAllowed,
    );
    let stopped = register
        .stop_roadmap_run(&person("sam"), &run.id, when(2))
        .unwrap()
        .run;
    assert_eq!(stopped.state, RunState::Stopped { by: login("sam") });
    refused(
        register.complete_roadmap_run(&mac("sam"), &run.id, handing_in(report()), when(3)),
        ErrorCode::InvalidTransition,
    );
    refused(
        register.stop_roadmap_run(&person("sam"), &run.id, when(3)),
        ErrorCode::InvalidTransition,
    );
    // One that waits can be stopped too, and is then not waiting.
    let waiting = ask(&register, &person("sam"), epic_scope(), when(4));
    register
        .stop_roadmap_run(&person("sam"), &waiting.id, when(5))
        .unwrap();
    assert!(mine(&register, &mac("sam"), when(6)).is_empty());
    refused(
        register.claim_roadmap_run(&mac("sam"), &waiting.id, claiming("late"), when(6)),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_give_up_a_run_nobody_took_and_one_whose_computer_went_away() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    let a_day_on = when(24 * 60);
    let shown = register
        .read_roadmap_run(&person("sam"), &run.id, a_day_on)
        .unwrap()
        .run;
    assert_eq!(
        shown.state,
        RunState::Failed {
            error: nobody_took_it(&login("sam"))
        }
    );
    refused(
        register.claim_roadmap_run(&mac("sam"), &run.id, claiming("late"), a_day_on),
        ErrorCode::InvalidTransition,
    );
    // A run asked now is a new one.
    let next = ask(&register, &person("sam"), epic_scope(), a_day_on);
    assert_eq!(next.id.as_str(), "run_2");
    claim(&register, &mac("sam"), &next.id, "next", a_day_on);
    let later = a_day_on + TimeDelta::hours(4);
    let third = ask(&register, &person("sam"), epic_scope(), later);
    assert_eq!(third.id.as_str(), "run_3");
    let gone = register
        .read_roadmap_run(&person("sam"), &next.id, later)
        .unwrap()
        .run;
    assert_eq!(
        gone.state,
        RunState::Failed {
            error: RUN_HOLD_RAN_OUT.to_owned()
        }
    );
    // Its late report is refused: the run was given up when the next was
    // asked.
    refused(
        register.complete_roadmap_run(&mac("sam"), &next.id, handing_in(report()), later),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_fail_a_run_whose_category_is_gone_when_a_computer_comes_for_it() {
    let (register, _) = roadmap_with_an_epic();
    let pqai = RunScope::Category {
        category: category("pqai"),
    };
    let run = ask(&register, &person("sam"), pqai, when(0));
    register
        .remove_category(&person("sam"), &category("pqai"), when(1))
        .unwrap();
    let error = refused(
        register.claim_roadmap_run(&mac("sam"), &run.id, claiming("one"), when(2)),
        ErrorCode::NotFound,
    );
    assert_eq!(error.message, "There is no category pqai.");
    let failed = register
        .read_roadmap_run(&person("sam"), &run.id, when(3))
        .unwrap()
        .run;
    assert_eq!(
        failed.state,
        RunState::Failed {
            error: "There is no category pqai.".to_owned()
        }
    );
    assert!(mine(&register, &mac("sam"), when(3)).is_empty());
}

#[test]
fn should_export_every_run_with_its_input() {
    let (register, _) = roadmap_with_an_epic();
    let run = ask(&register, &person("sam"), epic_scope(), when(0));
    claim(&register, &mac("sam"), &run.id, "one", when(1));
    let export = register.export(&mac("sam").with_admin(), when(2)).unwrap();
    assert_eq!(export.roadmap_runs.len(), 1);
    assert!(export.roadmap_runs[0].input.is_some());
}
