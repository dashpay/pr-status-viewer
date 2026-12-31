//! Tests that pin the JSON of the record: a full decision and a full
//! grading report, written exactly as the fixture files show them. A change
//! to a field's name, order or form fails here first. The fixture files are
//! also the examples to write a store or a screen against.

use chrono::TimeDelta;
use pretty_assertions::assert_eq;

use crate::decision::{
    Actor, Decision, DecisionOption, Importance, Level, OptionEffort, OptionSource, Pick, ReadAt,
    Visibility,
};
use crate::grading::{
    Confidence, Grading, GradingDepth, GradingEffort, GradingReport, OptionGrade, PickConflict,
    ProposedOption, VerifiedFact,
};
use crate::ids::DecisionId;
use crate::link::{
    Direction, Effect, Link, LinkTarget, OnChoice, PullRequestObserved, PullRequestState,
    ThreadEffort, WorkBrief,
};
use crate::status::Status;
use crate::testing::{at, link_id, login, option_id, repo, scores, sha, thread};

const DECISION_JSON: &str = include_str!("../tests/fixtures/decision.json");
const REPORT_JSON: &str = include_str!("../tests/fixtures/grading_report.json");

fn example_report() -> GradingReport {
    GradingReport {
        grades: vec![
            OptionGrade {
                option: option_id("A"),
                scores: scores([6, 4, 9, 9, 10, 3, 8]),
                pros: vec!["Nothing changes, so nothing can break.".to_owned()],
                cons: vec!["The two pull requests stay blocked.".to_owned()],
            },
            OptionGrade {
                option: option_id("B"),
                scores: scores([9, 8, 8, 7, 7, 9, 9]),
                pros: vec!["It frees both pull requests this week.".to_owned()],
                cons: vec!["Callers of the old name need a one-line change.".to_owned()],
            },
            OptionGrade {
                option: option_id("C"),
                scores: scores([7, 6, 8, 9, 8, 5, 8]),
                pros: vec!["It keeps the choice open until the release is cut.".to_owned()],
                cons: vec!["The blocked work waits two more weeks.".to_owned()],
            },
        ],
        added_options: vec![ProposedOption {
            id: option_id("C"),
            title: "Decide after the release is cut".to_owned(),
            what_it_means: "Leave the name as it is until 5.2 ships, then choose.".to_owned(),
            what_happens_next: "The decision is deferred until the 5.2 release.".to_owned(),
            effort: OptionEffort::None,
            can_be_undone: true,
        }],
        pick: Pick {
            option: option_id("B"),
            reason: "The rename is small, it can be undone, and it frees two pull requests now."
                .to_owned(),
        },
        confidence: Confidence::High,
        verified: vec![VerifiedFact {
            fact: "The old name is used in 14 places, all inside packages/rs-sdk.".to_owned(),
            links: vec![
                "https://github.com/dashpay/platform/blob/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/packages/rs-sdk/src/lib.rs#L40"
                    .to_owned(),
            ],
        }],
        unverified: vec![
            "Could not check: that no application outside the repository uses the old name."
                .to_owned(),
        ],
        would_change_mind: vec![
            "A published application that calls the old name and cannot be updated.".to_owned(),
        ],
        conflicts: vec![PickConflict {
            decision: DecisionId::service(9),
            explanation: "D-9 chose to keep every public name until 6.0, so one of the two has to give."
                .to_owned(),
        }],
        proposed_level: Level::High,
        proposed_cannot_be_undone: false,
    }
}

fn example_decision() -> Decision {
    let option = |id: &str, title: &str, effort, source| DecisionOption {
        id: option_id(id),
        title: title.to_owned(),
        what_it_means: format!("{title}."),
        pros: Vec::new(),
        cons: Vec::new(),
        what_happens_next: "See the grading.".to_owned(),
        effort,
        can_be_undone: true,
        source,
    };
    let mut keep = option(
        "A",
        "Keep the old name",
        OptionEffort::None,
        OptionSource::Filer,
    );
    keep.pros = vec!["No caller has to change.".to_owned()];
    keep.cons = vec!["The name stays misleading.".to_owned()];
    keep.what_happens_next = "Both pull requests are closed.".to_owned();
    let mut rename = option(
        "B",
        "Rename it now",
        OptionEffort::Small,
        OptionSource::Filer,
    );
    rename.pros = vec!["The name says what the call does.".to_owned()];
    rename.cons = vec!["Callers need a one-line change.".to_owned()];
    rename.what_happens_next = "The rename lands and both pull requests rebase.".to_owned();
    let later = ProposedOption::into_option(example_report().added_options[0].clone());
    let read_at = vec![
        ReadAt::Commit {
            repo: repo("dashpay/platform"),
            commit: sha('a'),
        },
        ReadAt::PullRequest {
            repo: repo("dashpay/platform"),
            number: 6790,
            head: sha('b'),
        },
    ];
    Decision {
        id: DecisionId::service(12),
        question: "Should the SDK's fetch call be renamed before 5.2?".to_owned(),
        why_it_matters:
            "Two pull requests build on the name. After 5.2 ships it can only change in 6.0."
                .to_owned(),
        decider: login("QuantumExplorer"),
        filed_by: Actor::thread(login("QuantumExplorer"), thread("thr_8f2c")),
        project: Some(repo("dashpay/platform")),
        area: Some("sdk".to_owned()),
        importance: Importance::computed(Level::High),
        cannot_be_undone: false,
        grading_depth: GradingDepth::Full,
        options: vec![keep, rename, later],
        author_pick: Some(Pick {
            option: option_id("A"),
            reason: "Renaming this close to the release is a risk.".to_owned(),
        }),
        links: vec![
            Link {
                id: link_id("1"),
                target: LinkTarget::PullRequest {
                    repo: repo("dashpay/platform"),
                    number: 6790,
                    observed: Some(PullRequestObserved {
                        state: PullRequestState::Open,
                        head: Some(sha('b')),
                        observed_at: at(-30),
                    }),
                },
                direction: Direction::Blocks,
                on_choice: Vec::new(),
                added_by: login("QuantumExplorer"),
            },
            Link {
                id: link_id("2"),
                target: LinkTarget::Thread {
                    thread: thread("thr_8f2c"),
                },
                direction: Direction::Blocks,
                on_choice: vec![OnChoice {
                    option: option_id("B"),
                    effect: Effect::Run {
                        text: Some("Rebase onto the rename first.".to_owned()),
                    },
                }],
                added_by: login("QuantumExplorer"),
            },
            Link {
                id: link_id("3"),
                target: LinkTarget::Work {
                    brief: WorkBrief {
                        title: "Rename the SDK fetch call".to_owned(),
                        t3_project: "/Users/sam/src/platform".to_owned(),
                        base_branch: "v5.2-dev".to_owned(),
                        provider: "claudeAgent_cliproxy".to_owned(),
                        model: "claude-fable-5-2".to_owned(),
                        effort: ThreadEffort::High,
                        prompt: "Rename the call and its 14 uses, then open a pull request."
                            .to_owned(),
                    },
                    started: None,
                },
                direction: Direction::Blocks,
                on_choice: vec![
                    OnChoice {
                        option: option_id("B"),
                        effect: Effect::Run { text: None },
                    },
                    OnChoice {
                        option: option_id("A"),
                        effect: Effect::Skip,
                    },
                ],
                added_by: login("QuantumExplorer"),
            },
            Link {
                id: link_id("4"),
                target: LinkTarget::Epic {
                    repo: repo("dashpay/platform"),
                    number: 7005,
                    release: false,
                    next_step: true,
                },
                direction: Direction::Blocks,
                on_choice: Vec::new(),
                added_by: login("QuantumExplorer"),
            },
        ],
        linked_decisions: vec![DecisionId::service(9)],
        read_at: read_at.clone(),
        due_at: Some(at(0) + TimeDelta::days(14)),
        visibility: Visibility::Team,
        status: Status::NeedsYou,
        closed_by_agent: None,
        moved_by_agent: None,
        together: None,
        outcome: None,
        grading: Some(Grading {
            report: example_report(),
            model: "claude-fable-5-2".to_owned(),
            effort: GradingEffort::High,
            read_at,
            thread: thread("thr_grade_41"),
            graded_at: at(-20),
            graded_by: None,
            asked_at: None,
        }),
        version: 4,
        created_at: at(-90),
        updated_at: at(-20),
    }
}

fn pretty<T: serde::Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

#[test]
fn should_write_a_decision_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example_decision()), DECISION_JSON);
}

#[test]
fn should_read_the_decision_fixture_back_unchanged() {
    let read: Decision = serde_json::from_str(DECISION_JSON).unwrap();
    assert_eq!(read, example_decision());
}

#[test]
fn should_read_a_decision_stored_before_it_said_how_much_thought_grading_needs() {
    let mut json: serde_json::Value = serde_json::from_str(DECISION_JSON).unwrap();
    assert_eq!(json["gradingDepth"], "full");
    json.as_object_mut().unwrap().remove("gradingDepth");
    let read: Decision = serde_json::from_value(json).unwrap();
    assert_eq!(read.grading_depth, GradingDepth::Full);
    assert_eq!(read, example_decision());
}

#[test]
fn should_write_a_grading_report_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example_report()), REPORT_JSON);
}

#[test]
fn should_read_the_report_fixture_back_unchanged() {
    let read: GradingReport = serde_json::from_str(REPORT_JSON).unwrap();
    assert_eq!(read, example_report());
}

#[test]
fn should_use_fixtures_that_pass_the_crates_own_checks() {
    let decision = example_decision();
    assert_eq!(crate::validate::validate_decision(&decision), Vec::new());
    assert!(!decision.grading_is_stale());
    // The report was checked against the decision as it was before the
    // grader's option was added to it.
    let mut before = decision.clone();
    before.options.pop();
    assert_eq!(example_report().problems(&before), Vec::new());
}

#[test]
fn should_write_every_time_as_rfc_3339_in_utc() {
    let json: serde_json::Value = serde_json::from_str(DECISION_JSON).unwrap();
    assert_eq!(json["createdAt"], "2026-12-16T10:30:00Z");
    assert_eq!(json["dueAt"], "2026-12-30T12:00:00Z");
    assert_eq!(json["grading"]["gradedAt"], "2026-12-16T11:40:00Z");
    assert_eq!(
        json["links"][0]["target"]["observed"]["observedAt"],
        "2026-12-16T11:30:00Z"
    );
}
