//! Pins the JSON of an epic: a full one, written exactly as the fixture
//! file shows it. A change to a field's name, order or form fails here
//! first. The fixture is also the example to write a store or a screen
//! against.
//!
//! The example is made through the rules, change by change, so the
//! fixture is always a state the rules can produce.

use pretty_assertions::assert_eq;

use super::testing::{category, id, issue, issue_ref, noon, person, pull_request, seen, sighting};
use super::{Area, Epic, EpicChange, EpicState, GithubState, Item, Source, StateKind, SubIssues};
use crate::ids::{DecisionId, ExpectationId, QuestionId};

const EPIC_JSON: &str = include_str!("../../tests/fixtures/epic.json");

fn pretty(epic: &Epic) -> String {
    let mut text = serde_json::to_string_pretty(epic).unwrap();
    text.push('\n');
    text
}

/// An app sees the epic issue 7012 and the register imports it. The
/// machine puts it in a category, writes a summary, gives it the Platform
/// area and joins two issues and a pull request. Sam gives it a title of
/// his own, the areas Platform and Mobile and the version Platform v5.2.0,
/// joins a decision, a question
/// and an expectation, and takes one issue out. The machine then tries to
/// rename it and to join that issue again: both are skipped. An app sees
/// the pull request merged and the issue closed as completed, and then
/// the epic issue closed with more sub-issues done: noted, and the epic
/// stays open. Sam marks it done.
fn example() -> Epic {
    let sam = person("sam");
    let machine = Source::Machine;
    let mut epic = Epic::from_issue(
        issue_ref(7012),
        seen(7012, "Epic: post-quantum identity keys", true),
        id(3),
        noon(2026, 12, 17),
    )
    .unwrap();

    let version = epic.version;
    let skipped = epic
        .apply(
            vec![
                EpicChange::Category(Some(category("pqai"))),
                EpicChange::Summary(Some(
                    "Identity keys that stay safe against a quantum computer.".to_owned(),
                )),
                EpicChange::Areas(vec![Area::Platform]),
            ],
            &machine,
            version,
            noon(2026, 12, 17),
        )
        .unwrap();
    assert!(skipped.is_empty());
    for item in [issue(7100), issue(7101), pull_request(6101)] {
        let version = epic.version;
        epic.join(item, &machine, version, noon(2026, 12, 17))
            .unwrap();
    }

    let version = epic.version;
    epic.apply(
        vec![
            EpicChange::Title("Post-quantum identity keys".to_owned()),
            EpicChange::Areas(vec![Area::Platform, Area::Mobile]),
            EpicChange::Release(Some("Platform v5.2.0".to_owned())),
        ],
        &sam,
        version,
        noon(2026, 12, 18),
    )
    .unwrap();
    for item in [
        Item::Decision {
            decision: DecisionId::service(15),
        },
        Item::Question {
            question: QuestionId::numbered(3),
        },
        Item::Expectation {
            expectation: ExpectationId::numbered(7),
        },
    ] {
        let version = epic.version;
        epic.join(item, &sam, version, noon(2026, 12, 18)).unwrap();
    }
    let version = epic.version;
    epic.leave(&issue(7101), &sam, version, noon(2026, 12, 18))
        .unwrap();

    // The machine comes back: what Sam set by hand stays.
    let version = epic.version;
    let skipped = epic
        .apply(
            vec![EpicChange::Title("PQ keys".to_owned())],
            &machine,
            version,
            noon(2026, 12, 19),
        )
        .unwrap();
    assert_eq!(skipped.len(), 1);
    let version = epic.version;
    let skipped = epic
        .join(issue(7101), &machine, version, noon(2026, 12, 19))
        .unwrap();
    assert!(skipped.is_some());

    assert!(epic.see_item(
        &pull_request(6101),
        sighting("Hybrid signer for identity keys", GithubState::Merged, 19)
    ));
    assert!(epic.see_item(
        &issue(7100),
        sighting("Key rotation for identity keys", GithubState::Completed, 19)
    ));
    let mut later = seen(7012, "Epic: post-quantum identity keys", false);
    later.sub_issues = Some(SubIssues { total: 8, done: 6 });
    later.observed_at = noon(2026, 12, 19);
    assert!(epic.see(later));
    // Seen closed on GitHub: the epic is still open. Only Sam closes it.
    assert!(epic.is_open());

    let version = epic.version;
    epic.apply(
        vec![EpicChange::State(StateKind::Done)],
        &sam,
        version,
        noon(2026, 12, 20),
    )
    .unwrap();
    epic
}

#[test]
fn should_write_an_epic_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), EPIC_JSON);
}

#[test]
fn should_read_the_epic_fixture_back_unchanged() {
    let read: Epic = serde_json::from_str(EPIC_JSON).unwrap();
    assert_eq!(read, example());
}

#[test]
fn should_write_the_state_and_the_sources_tagged_and_times_as_rfc_3339_in_utc() {
    let json: serde_json::Value = serde_json::from_str(EPIC_JSON).unwrap();
    assert_eq!(json["id"], "R-3");
    assert_eq!(json["title"], "Post-quantum identity keys");
    assert_eq!(json["category"], "pqai");
    assert_eq!(json["project"], "dashpay/platform");
    assert_eq!(
        json["anchor"],
        serde_json::json!({"repo": "dashpay/platform", "number": 7012})
    );
    assert_eq!(json["madeBy"], serde_json::json!({"kind": "import"}));
    assert_eq!(json["createdAt"], "2026-12-17T12:00:00Z");
    assert_eq!(json["updatedAt"], "2026-12-20T12:00:00Z");
    assert_eq!(json["state"]["state"], "done");
    assert_eq!(json["state"]["at"], "2026-12-20T12:00:00Z");
    assert_eq!(
        json["held"],
        serde_json::json!({
            "title": true,
            "summary": false,
            "category": false,
            "state": true,
            "project": false,
            "anchor": false,
            "areas": true,
            "release": true
        })
    );
    assert_eq!(json["areas"], serde_json::json!(["mobile", "platform"]));
    assert_eq!(json["release"], "Platform v5.2.0");
    // Two GitHub items and three of the register's, in the order joined.
    let kinds: Vec<&str> = json["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|join| join["item"]["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "issue",
            "pullRequest",
            "decision",
            "question",
            "expectation"
        ]
    );
    assert_eq!(
        json["items"][0]["by"],
        serde_json::json!({"kind": "machine"})
    );
    assert_eq!(
        json["items"][2]["by"],
        serde_json::json!({"kind": "person", "login": "sam"})
    );
    assert_eq!(json["items"][2]["item"]["decision"], "D-15");
    assert_eq!(
        json["leftOut"],
        serde_json::json!([{"kind": "issue", "repo": "dashpay/platform", "number": 7101}])
    );
    assert_eq!(json["observed"]["open"], false);
    assert_eq!(
        json["items"][1]["seen"],
        serde_json::json!({
            "title": "Hybrid signer for identity keys",
            "state": "merged",
            "closedAt": "2026-12-19T12:00:00Z",
            "observedAt": "2026-12-19T12:00:00Z"
        })
    );
    assert_eq!(json["items"][0]["seen"]["state"], "completed");
    // A decision, a question and an expectation are not seen on GitHub.
    assert!(json["items"][2].get("seen").is_none());
    assert_eq!(json["observed"]["milestone"], "v5.2");
    assert_eq!(
        json["observed"]["subIssues"],
        serde_json::json!({"total": 8, "done": 6})
    );
    assert_eq!(json["observed"]["observedAt"], "2026-12-19T12:00:00Z");
    // One import, then ten changes that were made. The two the machine
    // was refused and the sight an app reported raised nothing.
    assert_eq!(json["version"], 11);
    assert!(matches!(example().state, EpicState::Done { .. }));
}

#[test]
fn should_read_an_epic_stored_before_versions_as_planned_for_none() {
    let mut json: serde_json::Value = serde_json::from_str(EPIC_JSON).unwrap();
    let record = json.as_object_mut().unwrap();
    record.remove("release");
    record["held"].as_object_mut().unwrap().remove("release");
    let read: Epic = serde_json::from_value(json).unwrap();
    assert_eq!(read.release, None);
    assert!(!read.held.release);
    // Its version is then guessed from the milestone of its GitHub issue.
    assert_eq!(
        read.effective_release(),
        (Some("Platform v5.2".to_owned()), true)
    );
    assert_eq!(read.title, example().title);
}
