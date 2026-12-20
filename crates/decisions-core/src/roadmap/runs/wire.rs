//! Pins the JSON of runs of roadmap jobs: a finished "What's left?" run
//! about a category (`roadmap-run.json`) and a finished QA run about
//! everything (`qa-run.json`), written exactly as the fixture files show
//! them. A
//! change to a field's name, order or form fails here first. The fixture
//! is also the example to write a store, a screen or the mock against.
//!
//! The example is made through the rules, step by step: the input is
//! built from records by `build_input`, the run is asked for, taken and
//! answered through `RoadmapRun`'s own moves, so the fixture is always a
//! state the rules can produce.

use chrono::TimeDelta;
use pretty_assertions::assert_eq;

use super::qa::{
    CheckSource, QA_MODEL, QaCheckReport, QaNetworkKind, QaNetworkReport, QaReport, Verdict,
};
use super::whats_left::{CommitEntry, ReportLeftLine, ReportLine, RunWorld, build_input};
use super::{
    NextAction, RoadmapRun, RunInput, RunKind, RunReport, RunScope, RunState, WhatsLeftReport,
};
use crate::ids::{DecisionId, RoadmapRunId};
use crate::roadmap::testing::{
    category, epic, imported, issue, noon, person, pull_request, sighting,
};
use crate::roadmap::way::testing::waiting;
use crate::roadmap::{Category, EpicChange, GithubState, Item};
use crate::testing::{device, login, repo, thread};

const RUN_JSON: &str = include_str!("../../../tests/fixtures/roadmap-run.json");
const QA_JSON: &str = include_str!("../../../tests/fixtures/qa-run.json");

fn pretty(run: &RoadmapRun) -> String {
    let mut text = serde_json::to_string_pretty(run).unwrap();
    text.push('\n');
    text
}

/// The report the thread hands in.
pub(super) fn example_report() -> WhatsLeftReport {
    WhatsLeftReport {
        summary: "The new key types are merged in Platform. What is left is the wallet side and one decision.".to_owned(),
        done: vec![ReportLine {
            epic: "R-1".to_owned(),
            text: "The post-quantum key types are merged.".to_owned(),
            refs: vec!["dashpay/platform#7140".to_owned()],
        }],
        left: vec![
            ReportLeftLine {
                epic: "R-1".to_owned(),
                text: "Decide which key type the wallet offers first.".to_owned(),
                next: NextAction::Decide,
                waits_on: "sam".to_owned(),
                refs: vec!["D-12".to_owned()],
            },
            ReportLeftLine {
                epic: "R-2".to_owned(),
                text: "Write the wallet's backup of the new keys.".to_owned(),
                next: NextAction::Build,
                waits_on: String::new(),
                refs: vec!["dashpay/platform#7100".to_owned()],
            },
        ],
        not_listed: vec![ReportLine {
            epic: String::new(),
            text: "Core has no RPC to read the new keys yet.".to_owned(),
            refs: vec!["dashpay/platform#7188".to_owned()],
        }],
        commits: vec![CommitEntry {
            repository: "dashpay/platform".to_owned(),
            sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        }],
    }
}

/// The category `pqai` holds two open epics of dashpay/platform: R-1 with
/// pull request 7140 and decision D-12, and R-2 with issue 7100. An app
/// last saw the pull request merged and the issue open. Sam asks
/// "What's left?" of the category at noon on 2026-12-20. His Mac Studio
/// takes it a minute later, its thread answers, and the answer is kept
/// twelve minutes after that.
pub(super) fn example() -> RoadmapRun {
    let sam = person("sam");
    let at = noon(2026, 12, 18);
    let pqai = Category::put(None, category("pqai"), "PQAI", None, &sam, at).unwrap();
    let placed = |number: u64, items: Vec<Item>| {
        let mut held = epic(number, "sam");
        let version = held.version;
        held.apply(
            vec![
                EpicChange::Title(format!("Epic {number}")),
                EpicChange::Category(Some(category("pqai"))),
                EpicChange::Project(Some(repo("dashpay/platform"))),
            ],
            &sam,
            version,
            at,
        )
        .unwrap();
        for item in items {
            let version = held.version;
            held.join(item, &sam, version, at).unwrap();
        }
        held
    };
    let mut epics = [
        placed(
            1,
            vec![
                pull_request(7140),
                Item::Decision {
                    decision: DecisionId::service(12),
                },
            ],
        ),
        placed(2, vec![issue(7100)]),
    ];
    assert!(epics[0].see_item(
        &pull_request(7140),
        sighting("Add the post-quantum key types", GithubState::Merged, 19),
    ));
    assert!(epics[1].see_item(
        &issue(7100),
        sighting("Back up the new keys in the wallet", GithubState::Open, 19),
    ));
    let decisions = [waiting(12, None)];
    let world = RunWorld {
        categories: std::slice::from_ref(&pqai),
        epics: &epics,
        decisions: &decisions,
        questions: &[],
        expectations: &[],
    };
    let scope = RunScope::Category {
        category: category("pqai"),
    };
    let (title, repository) = super::whats_left::scope_target(&world, &scope).unwrap();
    let asked_at = noon(2026, 12, 20);
    let mut run = RoadmapRun::ask(
        RoadmapRunId::parse("run_1").unwrap(),
        RunKind::WhatsLeft,
        scope.clone(),
        title,
        repository.clone(),
        &login("sam"),
        asked_at,
    );
    let input = build_input(&world, &scope, &repository, None).unwrap();
    let taken = asked_at + TimeDelta::minutes(1);
    run.claim(
        &login("sam"),
        &device("dev_mac"),
        "Sam's Mac Studio",
        RunInput::WhatsLeft(input),
        taken,
    )
    .unwrap();
    let answer = run
        .accept(
            &device("dev_mac"),
            &RunReport::WhatsLeft(example_report()),
            "claude-opus-5-5",
        )
        .unwrap();
    run.finish(
        &device("dev_mac"),
        answer,
        thread("thr_whats_left"),
        "claude-opus-5-5",
        taken + TimeDelta::minutes(12),
    )
    .unwrap();
    run
}

#[test]
fn should_write_a_finished_run_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), RUN_JSON);
}

#[test]
fn should_read_the_run_fixture_back_unchanged() {
    let read: RoadmapRun = serde_json::from_str(RUN_JSON).unwrap();
    assert_eq!(read, example());
    let json: serde_json::Value = serde_json::from_str(RUN_JSON).unwrap();
    assert_eq!(json["id"], "run_1");
    assert_eq!(json["kind"], "whatsLeft");
    assert_eq!(
        json["scope"],
        serde_json::json!({"kind": "category", "category": "pqai"})
    );
    assert_eq!(json["repo"], "dashpay/platform");
    assert_eq!(json["askedBy"], "sam");
    assert_eq!(json["runBy"], "sam");
    assert_eq!(json["claim"]["computer"], "Sam's Mac Studio");
    assert_eq!(json["claim"]["expiresAt"], "2026-12-20T15:01:00Z");
    assert_eq!(json["state"]["state"], "done");
    assert_eq!(json["state"]["answer"]["kind"], "whatsLeft");
    assert_eq!(
        json["state"]["answer"]["left"][0]["refs"][0],
        serde_json::json!({"kind": "decision", "decision": "D-12"})
    );
    assert_eq!(
        json["state"]["answer"]["notListed"][0]["refs"][0],
        serde_json::json!({"kind": "github", "repo": "dashpay/platform", "number": 7188})
    );
    assert_eq!(
        json["state"]["answer"]["left"][1]["waitsOn"],
        serde_json::Value::Null
    );
    assert_eq!(json["endedAt"], "2026-12-20T12:13:00Z");
    assert_eq!(json["thread"], "thr_whats_left");
    assert_eq!(json["input"]["kind"], "whatsLeft");
    assert_eq!(json["input"]["epics"].as_array().unwrap().len(), 2);
    assert_eq!(
        json["input"]["epics"][0]["items"][0],
        serde_json::json!({
            "ref": "dashpay/platform#7140",
            "kind": "pullRequest",
            "title": "Add the post-quantum key types",
            "state": "merged"
        })
    );
    assert_eq!(json["input"]["epics"][1]["items"][0]["state"], "open");
    assert!(matches!(read.state, RunState::Done { .. }));
}

/// The report the QA thread hands in.
pub(super) fn qa_example_report() -> QaReport {
    let check =
        |id: &str, title: &str, source, epics: &[&str], verdict, note: &str| QaCheckReport {
            id: id.to_owned(),
            title: title.to_owned(),
            source,
            epics: epics.iter().map(|epic| (*epic).to_owned()).collect(),
            verdict,
            note: note.to_owned(),
        };
    QaReport {
        summary: "Identities and their keys work on a local network of three nodes. The Swift app does not offer the new key type yet, and the Kotlin plan could not run.".to_owned(),
        network: QaNetworkReport {
            kind: QaNetworkKind::Local,
            nodes: 3,
            platform: "2.1.0-dev.3".to_owned(),
            core: "dashpay/dashd:22.1.0".to_owned(),
            commits: vec![CommitEntry {
                repository: "dashpay/platform".to_owned(),
                sha: "abc1234def5678abc1234def5678abc1234def56".to_owned(),
            }],
        },
        checks: vec![
            check(
                "CORE-05",
                "Create an identity with a post-quantum key",
                CheckSource::SwiftPlan,
                &["R-1"],
                Verdict::Fail,
                "The key type list has no post-quantum entry.",
            ),
            check(
                "Platform Identity should be able to create an identity",
                "Create an identity",
                CheckSource::TestSuite,
                &["R-1"],
                Verdict::Pass,
                "",
            ),
            check(
                "KOT-01",
                "Create a wallet",
                CheckSource::KotlinPlan,
                &["R-1"],
                Verdict::Blocked,
                "No Android emulator on this computer.",
            ),
        ],
        uncovered_epics: vec!["R-2".to_owned()],
        network_problems: Vec::new(),
    }
}

/// The roadmap holds two open epics: R-1, imported from the epic issue
/// 7012 in the milestone v5.2 and put in `pqai`, and R-2. Sam asks for QA
/// of everything at noon on 2026-12-20, with every part and no branch
/// named. His Mac Studio takes it a minute later, and its thread reports
/// six hours after that.
pub(super) fn qa_example() -> RoadmapRun {
    let sam = person("sam");
    let at = noon(2026, 12, 18);
    let pqai = Category::put(None, category("pqai"), "PQAI", None, &sam, at).unwrap();
    let mut first = imported(1, 7012);
    let version = first.version;
    first
        .apply(
            vec![
                EpicChange::Title("Post-quantum identity keys".to_owned()),
                EpicChange::Category(Some(category("pqai"))),
            ],
            &sam,
            version,
            at,
        )
        .unwrap();
    let mut second = epic(2, "sam");
    let version = second.version;
    second
        .apply(
            vec![EpicChange::Title("Key rotation".to_owned())],
            &sam,
            version,
            at,
        )
        .unwrap();
    let epics = [first, second];
    let world = RunWorld {
        categories: std::slice::from_ref(&pqai),
        epics: &epics,
        decisions: &[],
        questions: &[],
        expectations: &[],
    };
    let scope = RunScope::everything();
    let (title, repository) = super::scope_target(RunKind::Qa, &world, &scope).unwrap();
    let asked_at = noon(2026, 12, 20);
    let mut run = RoadmapRun::ask(
        RoadmapRunId::parse("run_2").unwrap(),
        RunKind::Qa,
        scope,
        title,
        repository,
        &login("sam"),
        asked_at,
    );
    run.qa = super::qa::ask_of(RunKind::Qa, None).unwrap();
    let input = super::build_input(&world, &run, None).unwrap();
    let taken = asked_at + TimeDelta::minutes(1);
    run.claim(
        &login("sam"),
        &device("dev_mac"),
        "Sam's Mac Studio",
        input,
        taken,
    )
    .unwrap();
    let answer = run
        .accept(
            &device("dev_mac"),
            &RunReport::Qa(qa_example_report()),
            QA_MODEL,
        )
        .unwrap();
    run.finish(
        &device("dev_mac"),
        answer,
        thread("thr_qa"),
        QA_MODEL,
        taken + TimeDelta::hours(6),
    )
    .unwrap();
    run
}

#[test]
fn should_write_a_finished_qa_run_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&qa_example()), QA_JSON);
}

#[test]
fn should_read_the_qa_fixture_back_unchanged() {
    let read: RoadmapRun = serde_json::from_str(QA_JSON).unwrap();
    assert_eq!(read, qa_example());
    let json: serde_json::Value = serde_json::from_str(QA_JSON).unwrap();
    assert_eq!(json["kind"], "qa");
    assert_eq!(json["scope"], serde_json::json!({"kind": "everything"}));
    assert_eq!(json["title"], "Everything");
    assert_eq!(json["repo"], "dashpay/platform");
    assert_eq!(
        json["qa"],
        serde_json::json!({"branch": null, "parts": ["testSuite", "swiftPlan", "kotlinPlan"]})
    );
    // Held for nine hours.
    assert_eq!(json["claim"]["expiresAt"], "2026-12-20T21:01:00Z");
    assert_eq!(json["input"]["kind"], "qa");
    assert_eq!(json["input"]["suggestedBranch"], "v5.2-dev");
    assert_eq!(json["input"]["epics"].as_array().unwrap().len(), 2);
    let answer = &json["state"]["answer"];
    assert_eq!(answer["kind"], "qa");
    assert_eq!(answer["network"]["kind"], "local");
    assert_eq!(answer["checks"][0]["verdict"], "fail");
    assert_eq!(answer["checks"][2]["source"], "kotlinPlan");
    assert_eq!(
        answer["counts"],
        serde_json::json!({"passed": 1, "failed": 1, "blocked": 1, "notRun": 0, "total": 3})
    );
    assert_eq!(answer["uncovered"], serde_json::json!(["R-2"]));
    assert_eq!(json["model"], "claude-opus-5-5");
    assert_eq!(json["endedAt"], "2026-12-20T18:01:00Z");
}
