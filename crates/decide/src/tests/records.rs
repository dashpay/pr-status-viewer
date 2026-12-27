//! Expectations, questions and the roadmap through the tool: it reads them,
//! finds them, and can set and move expectations in its person's name.

use chrono::{Days, NaiveDate, Utc};
use decisions_client::ServiceClient;
use decisions_client::{HubError, Settings};
use decisions_core::api::{
    CreateEpicRequest, DeviceKind, ErrorCode, FileExpectationRequest, FileQuestionRequest,
    JoinEpicRequest, MoveExpectationRequest, MoveQuestionRequest, PutCategoryRequest,
    PutTeamRequest, UpdateEpicRequest,
};
use decisions_core::expectation::{About, NewExpectation, NewParty};
use decisions_core::ids::{CategoryName, EpicId, ExpectationId, QuestionId, TeamName, ThreadId};
use decisions_core::port;
use decisions_core::question::NewQuestion;
use decisions_core::roadmap::{EpicChange, IssueRef, Item, NewEpic, StateKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{World, empty_world, world};
use crate::app::Env;
use crate::mcp;
use crate::output::Exit;
use crate::present;

fn repo() -> decisions_core::ids::Repo {
    "dashpay/platform".parse().unwrap()
}

fn epic_issue() -> About {
    About::Epic {
        repo: repo(),
        number: 7012,
    }
}

/// The dates the seeded expectations are due: a month and ten days out.
fn dues() -> (NaiveDate, NaiveDate) {
    let today = Utc::now().date_naive();
    (
        today.checked_add_days(Days::new(30)).unwrap(),
        today.checked_add_days(Days::new(10)).unwrap(),
    )
}

/// A person's own client, as PR Status would hold it.
pub(super) fn person(world: &World, who: &str) -> ServiceClient {
    let token = world
        .service
        .token(who, &format!("{who}'s Mac"), DeviceKind::Person);
    world.service.client(&token)
}

/// What people did in the team's register before the tool looks, each as
/// a person, never as the tool:
///
/// - the team `mobile` (lead ana, member sam), the category `pqai`;
/// - R-1, in `pqai` and anchored to dashpay/platform#7012, holding pull
///   request #7044 and question Q-2; R-2 in no category;
/// - E-1, sam expects of ana, agreed, about the epic's issue; E-2, ana
///   expects of sam under E-1, not answered yet;
/// - Q-1, sam asks ana, answered "Yes" with a note; Q-2, sam asks the
///   mobile team, waiting on ana.
///
/// Then the service forgets what it saw, so that only the tool's own
/// calls are counted after. Answers with E-1's and E-2's due dates, worked
/// out once, so a test that runs across midnight still holds.
pub(super) async fn seed(world: &World) -> (NaiveDate, NaiveDate) {
    let sam = person(world, "sam");
    let ana = person(world, "ana");
    let (due, sub_due) = dues();
    sam.call::<port::PutTeam>(
        &TeamName::parse("mobile").unwrap(),
        &PutTeamRequest {
            title: "Mobile".to_owned(),
            lead: "ana".parse().unwrap(),
            members: vec!["sam".parse().unwrap()],
        },
    )
    .await
    .unwrap();
    sam.call::<port::PutCategory>(
        &CategoryName::parse("pqai").unwrap(),
        &PutCategoryRequest {
            title: "PQAI".to_owned(),
            summary: Some("Post-quantum work.".to_owned()),
        },
    )
    .await
    .unwrap();
    for (key, epic) in [
        (
            "seed-epic-1",
            NewEpic {
                title: "Post-quantum identity keys".to_owned(),
                summary: Some("Wallets register and sign with post-quantum keys.".to_owned()),
                category: Some(CategoryName::parse("pqai").unwrap()),
                project: Some(repo()),
                anchor: Some(IssueRef {
                    repo: repo(),
                    number: 7012,
                }),
                areas: Vec::new(),
                release: None,
            },
        ),
        (
            "seed-epic-2",
            NewEpic {
                title: "Segwit addresses".to_owned(),
                summary: None,
                category: None,
                project: Some(repo()),
                anchor: None,
                areas: Vec::new(),
                release: None,
            },
        ),
    ] {
        sam.call::<port::CreateEpic>(
            &(),
            &CreateEpicRequest {
                key: key.parse().unwrap(),
                epic,
            },
        )
        .await
        .unwrap();
    }
    sam.call::<port::FileExpectation>(
        &(),
        &FileExpectationRequest {
            key: "seed-expectation-1".parse().unwrap(),
            expectation: NewExpectation {
                what: "Post-quantum identity registration is complete on iOS.".to_owned(),
                why: "The 5.2 wallets cannot ship without it.".to_owned(),
                expected_of: NewParty::Person {
                    login: "ana".parse().unwrap(),
                },
                due,
                parent: None,
                project: Some(repo()),
                about: vec![epic_issue()],
            },
            thread: None,
        },
    )
    .await
    .unwrap();
    ana.call::<port::MoveExpectation>(
        &ExpectationId::numbered(1),
        &MoveExpectationRequest {
            thread: None,
            version: 1,
            movement: decisions_core::expectation::Move::Agree,
        },
    )
    .await
    .unwrap();
    ana.call::<port::FileExpectation>(
        &(),
        &FileExpectationRequest {
            key: "seed-expectation-2".parse().unwrap(),
            expectation: NewExpectation {
                what: "The signer is merged.".to_owned(),
                why: String::new(),
                expected_of: NewParty::Person {
                    login: "sam".parse().unwrap(),
                },
                due: sub_due,
                parent: Some(ExpectationId::numbered(1)),
                project: Some(repo()),
                about: vec![],
            },
            thread: None,
        },
    )
    .await
    .unwrap();
    for (key, question, asked_of, choices) in [
        (
            "seed-question-1",
            "Are we using ML-DSA-44 for voting keys?",
            NewParty::Person {
                login: "ana".parse().unwrap(),
            },
            vec!["Yes".to_owned(), "No".to_owned()],
        ),
        (
            "seed-question-2",
            "Who reviews the iOS signer?",
            NewParty::Team {
                team: TeamName::parse("mobile").unwrap(),
            },
            vec![],
        ),
    ] {
        sam.call::<port::FileQuestion>(
            &(),
            &FileQuestionRequest {
                key: key.parse().unwrap(),
                question: NewQuestion {
                    question: question.to_owned(),
                    context: "The wallet needs to know before 5.2.".to_owned(),
                    asked_of,
                    choices,
                    project: Some(repo()),
                    blocks: vec![epic_issue()],
                    threads: vec![],
                },
            },
        )
        .await
        .unwrap();
    }
    ana.call::<port::MoveQuestion>(
        &QuestionId::numbered(1),
        &MoveQuestionRequest {
            version: 1,
            movement: decisions_core::question::Move::Answer {
                choice: Some(0),
                text: Some("For now.".to_owned()),
            },
        },
    )
    .await
    .unwrap();
    let mut version = 1;
    for item in [
        Item::PullRequest {
            repo: repo(),
            number: 7044,
        },
        Item::Question {
            question: QuestionId::numbered(2),
        },
    ] {
        let joined = sam
            .call::<port::JoinEpic>(
                &EpicId::numbered(1),
                &JoinEpicRequest {
                    version,
                    item,
                    move_here: false,
                },
            )
            .await
            .unwrap();
        version = joined.epic.epic.version;
    }
    world.service.forget_seen();
    (due, sub_due)
}

/// Runs every read command and every read tool once, on seeded records.
pub(super) async fn read_everything(world: &World) {
    for args in [
        vec!["expectation", "list"],
        vec!["expectation", "read", "E-1"],
        vec!["expectation", "trace", "E-1"],
        vec!["expectation", "find", "signer"],
        vec!["expectation", "move", "E-2", "agree", "--version", "1"],
        vec![
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            "2099-01-15",
            "The review of the signer is done.",
        ],
        vec!["question", "list"],
        vec!["question", "read", "Q-1"],
        vec!["question", "find", "signer"],
        vec!["epic", "list"],
        vec!["epic", "read", "R-1"],
        vec!["epic", "find", "segwit"],
        vec!["epic", "find", "--item", "dashpay/platform#7044"],
        vec!["category", "list"],
        vec!["epic", "whats-left", "R-1"],
        vec!["category", "whats-left", "pqai"],
        vec!["epic", "qa", "R-1"],
        vec!["team", "list"],
    ] {
        world.ok(&args).await;
    }
    for (name, arguments) in [
        ("expectations_list", json!({})),
        ("expectations_read", json!({"id": "E-2"})),
        ("expectations_trace", json!({"id": "E-2"})),
        ("expectations_find", json!({"text": "signer"})),
        (
            "expectations_set",
            json!({"expectation": {
                "what": "The release notes are written.",
                "expectedOf": {"kind": "team", "team": "mobile"},
                "due": "2099-02-01",
            }}),
        ),
        (
            "expectations_move",
            json!({"id":"E-2","version":2,"move":{"move":"deliver"}}),
        ),
        ("questions_list", json!({"show": "all"})),
        ("questions_read", json!({"id": "Q-2"})),
        ("questions_find", json!({"text": "signer"})),
        ("epics_list", json!({})),
        ("epics_read", json!({"id": "R-2"})),
        ("epics_find", json!({"item": "E-1"})),
        ("categories_list", json!({})),
        ("epics_whats_left", json!({"id": "R-1"})),
        ("categories_whats_left", json!({"name": "pqai"})),
        ("epics_qa", json!({"id": "R-1"})),
        ("teams_list", json!({})),
    ] {
        mcp::call_tool(&world.app, name, arguments)
            .await
            .unwrap_or_else(|| panic!("{name} is not a tool"))
            .unwrap_or_else(|failure| panic!("{name}: {failure:?}"));
    }
    // One run, which nobody asked for here: the register says so, and the
    // call was made.
    let missing = world.app.roadmap_run(&"run_99".parse().unwrap()).await;
    assert!(missing.is_err());
    assert!(
        mcp::call_tool(&world.app, "runs_read", json!({"id": "run_99"}))
            .await
            .unwrap()
            .is_err()
    );
}

fn lines(output: &crate::output::Output) -> Vec<&str> {
    output.text.lines().collect()
}

#[tokio::test]
async fn should_list_and_read_expectations_with_their_exchange() {
    let world = world();
    let (due, sub_due) = seed(&world).await;

    let listed = world.ok(&["expectation", "list"]).await;
    assert_eq!(
        lines(&listed),
        vec![
            format!(
                "E-2  Not agreed yet  due {sub_due}  ana expects of sam: The signer is merged.  [waits on sam]"
            ),
            format!(
                "E-1  On track  due {due}  sam expects of ana: Post-quantum identity registration is complete on iOS."
            ),
        ]
    );
    assert_eq!(listed.json["expectations"].as_array().unwrap().len(), 2);
    assert_eq!(listed.json["expectations"][0]["expectation"]["id"], "E-2");
    assert_eq!(listed.json["nextCursor"], Value::Null);

    for (args, ids) in [
        (vec!["expectation", "list", "--mine"], vec!["E-2", "E-1"]),
        (
            vec!["expectation", "list", "--waits-on", "sam"],
            vec!["E-2"],
        ),
        (
            vec!["expectation", "list", "--involves", "ana"],
            vec!["E-2", "E-1"],
        ),
        (vec!["expectation", "list", "--parent", "E-1"], vec!["E-2"]),
        (vec!["expectation", "list", "--team", "mobile"], vec![]),
        (vec!["expectation", "list", "--show", "closed"], vec![]),
        (
            vec!["expectation", "list", "--show", "all", "--limit", "1"],
            vec!["E-2"],
        ),
    ] {
        let output = world.ok(&args).await;
        let got: Vec<&str> = output.json["expectations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|view| view["expectation"]["id"].as_str().unwrap())
            .collect();
        assert_eq!(got, ids, "{args:?}");
        if ids.is_empty() {
            assert_eq!(output.text, "No expectations match.", "{args:?}");
        }
    }
    let first = world
        .ok(&["expectation", "list", "--show", "all", "--limit", "1"])
        .await;
    let cursor = first.json["nextCursor"].as_str().unwrap().to_owned();
    assert!(
        first
            .text
            .ends_with(&format!("Next page: --cursor {cursor}"))
    );
    let second = world
        .ok(&["expectation", "list", "--show", "all", "--cursor", &cursor])
        .await;
    assert_eq!(second.json["expectations"][0]["expectation"]["id"], "E-1");

    let read = world.ok(&["expectation", "read", "E-1"]).await;
    let text = &read.text;
    for line in [
        "Expectation E-1: Post-quantum identity registration is complete on iOS.".to_owned(),
        format!("sam expects it of ana, by {due}."),
        "Standing: On track. State: agreed.".to_owned(),
        "Why: The 5.2 wallets cannot ship without it.".to_owned(),
        "Project: dashpay/platform.".to_owned(),
        "It is about: epic dashpay/platform#7012.".to_owned(),
        "Sub-expectations: E-2.".to_owned(),
        "Exchange:".to_owned(),
        "Version 2.".to_owned(),
    ] {
        assert!(text.lines().any(|held| held == line), "{line}\n{text}");
    }
    assert!(
        text.contains(&format!("  sam expected this by {due}.")),
        "{text}"
    );
    assert!(text.contains("  ana agreed"), "{text}");
    assert_eq!(read.json["expectation"]["expectation"]["id"], "E-1");
    assert_eq!(read.json["expectation"]["standing"], "onTrack");
    // `show` is the same command.
    assert_eq!(world.ok(&["expectation", "show", "E-1"]).await, read);

    // E-2 waits on sam: the moves are sam's, and the tool says so.
    let waiting = world.ok(&["expectation", "read", "E-2"]).await;
    assert!(waiting.text.contains("Waits on sam."), "{}", waiting.text);
    assert!(waiting.text.contains("It serves E-1."), "{}", waiting.text);
    assert!(
        waiting.text.contains("sam can now: Agree (agree), ")
            && waiting.text.contains(
                "When sam told you to make one: decide expectation move E-2 <move> --version 1"
            ),
        "{}",
        waiting.text
    );

    let trace = world.ok(&["expectation", "trace", "E-1"]).await;
    assert!(trace.text.starts_with("Trace of E-1:\n"), "{}", trace.text);
    assert!(
        trace.text.ends_with("Nothing beneath it slipped."),
        "{}",
        trace.text
    );
    assert_eq!(trace.json["trace"]["of"], "E-1");

    let missing = world
        .run(&["expectation", "read", "E-99"])
        .await
        .unwrap_err();
    assert_eq!(missing.exit, Exit::Refused);
    assert_eq!(missing.api.unwrap().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn should_list_and_read_questions_with_their_answer() {
    let world = world();
    seed(&world).await;

    let open = world.ok(&["question", "list"]).await;
    assert_eq!(
        open.text,
        "Q-2  Asked  sam asked the mobile team (ana): Who reviews the iOS signer?  [waits on ana]"
    );
    let all = world.ok(&["question", "list", "--show", "all"]).await;
    assert_eq!(
        lines(&all)[1],
        "Q-1  Answered  sam asked ana: Are we using ML-DSA-44 for voting keys?  Answer: Yes: For now."
    );
    for (args, ids) in [
        (vec!["question", "list", "--show", "closed"], vec!["Q-1"]),
        (vec!["question", "list", "--waits-on", "ana"], vec!["Q-2"]),
        (
            vec!["question", "list", "--mine", "--show", "all"],
            vec!["Q-2", "Q-1"],
        ),
        (vec!["question", "list", "--involves", "bruno"], vec![]),
    ] {
        let output = world.ok(&args).await;
        let got: Vec<&str> = output.json["questions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|view| view["question"]["id"].as_str().unwrap())
            .collect();
        assert_eq!(got, ids, "{args:?}");
    }

    let read = world.ok(&["question", "read", "Q-1"]).await;
    let text = &read.text;
    for line in [
        "Question Q-1: Are we using ML-DSA-44 for voting keys?",
        "State: Answered.",
        "Context: The wallet needs to know before 5.2.",
        "Answers to pick from: Yes, No.",
        "What waits on the answer: epic dashpay/platform#7012.",
        "Nothing waits on sam here.",
        "Version 2.",
    ] {
        assert!(text.lines().any(|held| held == line), "{line}\n{text}");
    }
    assert!(text.contains("sam asked ana on "), "{text}");
    assert!(text.contains(": Yes: For now."), "{text}");
    assert!(
        text.contains("  ana answered: \"Yes\", with a note: \"For now.\""),
        "{text}"
    );
    assert_eq!(
        read.json["question"]["question"]["state"]["state"],
        "answered"
    );

    let waiting = world.ok(&["question", "show", "Q-2"]).await;
    assert!(waiting.text.contains("Waits on ana."), "{}", waiting.text);
    assert!(
        waiting.text.contains("sam can now: Add context, Withdraw."),
        "{}",
        waiting.text
    );
}

#[tokio::test]
async fn should_list_epics_by_category_and_read_one() {
    let world = world();
    seed(&world).await;

    let listed = world.ok(&["epic", "list"]).await;
    assert_eq!(
        lines(&listed),
        vec![
            "PQAI (pqai)  Platform, 0 of 1 epics done, 0 of 2 items done",
            "  R-1  Open  Post-quantum identity keys  dashpay/platform  Platform  issue dashpay/platform#7012  0 issues, 1 pull request  0 of 2 done, 1 not read yet  1 question, 1 expectation in its way",
            "No category  Platform, 0 of 1 epics done, 1 open epic with nothing in it",
            "  R-2  Open  Segwit addresses  dashpay/platform  Platform",
        ]
    );
    // Only the epics in an area, set or guessed: none is Core here.
    let core = world.ok(&["epic", "list", "--area", "core"]).await;
    assert_eq!(lines(&core), vec!["No epics match."]);
    let platform = world.ok(&["epic", "list", "--area", "Platform"]).await;
    assert_eq!(lines(&platform).len(), 4);
    // A category with no epic in the area is there all the same: empty.
    let pqai_core = world
        .ok(&["epic", "list", "--category", "pqai", "--area", "core"])
        .await;
    assert_eq!(lines(&pqai_core), vec!["No epics match."]);
    assert_eq!(pqai_core.json["categories"], json!([]));
    let missing = world
        .run(&["epic", "list", "--category", "nope", "--area", "core"])
        .await
        .unwrap_err();
    assert_eq!(
        missing.message,
        "There is no category named nope. The categories are: pqai."
    );
    assert_eq!(listed.json["categories"][0]["category"]["name"], "pqai");
    assert_eq!(
        listed.json["categories"][0]["epics"][0]["epic"]["id"],
        "R-1"
    );
    assert_eq!(listed.json["uncategorized"][0]["epic"]["id"], "R-2");

    let pqai = world.ok(&["epic", "list", "--category", "pqai"]).await;
    assert_eq!(lines(&pqai).len(), 2);
    assert_eq!(pqai.json["uncategorized"], json!([]));
    let none = world.ok(&["epic", "list", "--uncategorized"]).await;
    assert_eq!(
        lines(&none)[0],
        "No category  Platform, 0 of 1 epics done, 1 open epic with nothing in it"
    );
    assert_eq!(none.json["categories"], json!([]));
    let elsewhere = world
        .ok(&["epic", "list", "--project", "dashpay/other"])
        .await;
    assert_eq!(elsewhere.text, "No epics match.");
    let closed = world.ok(&["epic", "list", "--show", "closed"]).await;
    assert_eq!(closed.text, "No epics match.");
    let unknown = world
        .run(&["epic", "list", "--category", "nope"])
        .await
        .unwrap_err();
    assert_eq!(unknown.exit, Exit::BadInput);
    assert_eq!(
        unknown.message,
        "There is no category named nope. The categories are: pqai."
    );

    let read = world.ok(&["epic", "read", "R-1"]).await;
    let text = &read.text;
    for line in [
        "Epic R-1: Post-quantum identity keys",
        "State: Open. Category: pqai. Made by sam.",
        "Project: dashpay/platform.",
        "Summary: Wallets register and sign with post-quantum keys.",
        "In its way: question Q-2, expectation E-1.",
        "What belongs to it:",
        "Version 3.",
    ] {
        assert!(text.lines().any(|held| held == line), "{line}\n{text}");
    }
    assert!(
        text.contains("Its GitHub issue: issue dashpay/platform#7012"),
        "{text}"
    );
    assert!(
        text.contains("  pull request dashpay/platform#7044  Not read yet  (joined by sam on "),
        "{text}"
    );
    assert!(
        text.contains("  question Q-2  Open  (joined by sam on "),
        "{text}"
    );
    for line in [
        "Areas: Platform (guessed from its project).",
        "Progress: 0 of 2 done, 1 not read yet.",
    ] {
        assert!(text.lines().any(|held| held == line), "{line}\n{text}");
    }
    assert_eq!(read.json["epic"]["epic"]["id"], "R-1");
    let other = world.ok(&["epic", "show", "R-2"]).await;
    assert!(other.text.contains("In no category."), "{}", other.text);
    assert!(
        other.text.contains("Nothing open is in its way."),
        "{}",
        other.text
    );
    assert!(
        other.text.contains("Nothing belongs to it yet."),
        "{}",
        other.text
    );

    let categories = world.ok(&["category", "list"]).await;
    assert_eq!(
        categories.text,
        "pqai  PQAI  1 open, 0 done or dropped  (made by sam)\n     Post-quantum work.\nIn no category: 1 open, 0 done or dropped."
    );
    assert_eq!(categories.json["categories"][0]["open"], 1);
    assert_eq!(categories.json["uncategorized"]["open"], 1);

    let teams = world.ok(&["team", "list"]).await;
    assert_eq!(teams.text, "mobile  Mobile  lead ana  members: sam");
    assert_eq!(teams.json["teams"][0]["lead"], "ana");
}

#[tokio::test]
async fn should_find_records_by_words_and_epics_by_what_they_hold() {
    let world = world();
    seed(&world).await;

    let signer = world.ok(&["expectation", "find", "signer"]).await;
    assert_eq!(signer.json["expectations"][0]["expectation"]["id"], "E-2");
    assert_eq!(signer.json["expectations"].as_array().unwrap().len(), 1);
    assert_eq!(signer.json["searched"], 2);
    assert_eq!(signer.json["complete"], true);
    assert_eq!(signer.json["includeClosed"], false);
    assert!(
        signer
            .text
            .ends_with("Closed ones were not searched. Add --include-closed (includeClosed over MCP) to look there too."),
        "{}",
        signer.text
    );
    // Any word finds, and the one holding the most comes first.
    let both = world
        .ok(&["expectation", "find", "iOS", "registration", "signer"])
        .await;
    let ids: Vec<&str> = both.json["expectations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|view| view["expectation"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["E-1", "E-2"]);
    let nothing = world.ok(&["expectation", "find", "android"]).await;
    assert!(
        nothing
            .text
            .starts_with("No expectation like this was found.")
    );

    // An answered question is closed: found only when asked to look there.
    let open = world.ok(&["question", "find", "ML-DSA"]).await;
    assert!(open.text.starts_with("No question like this was found."));
    let closed = world
        .ok(&["question", "find", "ML-DSA", "--include-closed"])
        .await;
    assert_eq!(closed.json["questions"][0]["question"]["id"], "Q-1");
    assert_eq!(closed.json["includeClosed"], true);
    assert!(!closed.text.contains("Closed ones were not searched"));

    let epics = world.ok(&["epic", "find", "post", "quantum"]).await;
    assert_eq!(epics.json["epics"][0]["epic"]["id"], "R-1");
    assert_eq!(epics.json["epics"].as_array().unwrap().len(), 1);

    for (item, reason) in [
        (
            "dashpay/platform#7044",
            "It holds pull request dashpay/platform#7044, joined by sam.",
        ),
        (
            "issue:dashpay/platform#7044",
            "It holds pull request dashpay/platform#7044, joined by sam.",
        ),
        (
            "https://github.com/dashpay/platform/issues/7012",
            "Its GitHub issue is dashpay/platform#7012.",
        ),
        ("E-1", "Expectation E-1 is in its way."),
        ("Q-2", "It holds question Q-2, joined by sam."),
    ] {
        let found = world.ok(&["epic", "find", "--item", item]).await;
        assert_eq!(found.json["epics"][0]["epic"]["id"], "R-1", "{item}");
        assert!(
            found.text.contains(&format!("     {reason}")),
            "{item}: {}",
            found.text
        );
        assert!(
            found.json["reasons"]["R-1"]
                .as_array()
                .unwrap()
                .contains(&json!(reason)),
            "{item}"
        );
    }
    let q2 = world.ok(&["epic", "find", "--item", "question:Q-2"]).await;
    assert!(
        q2.text.contains("Question Q-2 is in its way."),
        "{}",
        q2.text
    );
    // An answered question is in no epic's way.
    let q1 = world.ok(&["epic", "find", "--item", "Q-1"]).await;
    assert!(
        q1.text
            .starts_with("No epic holds question Q-1, and it is in no epic's way."),
        "{}",
        q1.text
    );
    assert_eq!(q1.json["epics"], json!([]));
    assert!(!q1.text.contains("the issue it closes"), "{}", q1.text);
    let pull = world
        .ok(&["epic", "find", "--item", "dashpay/platform#7999"])
        .await;
    assert_eq!(
        lines(&pull),
        vec![
            "No epic holds dashpay/platform#7999, and it is in no epic's way.",
            "Only what was joined to an epic itself counts. For a pull request, look for the issue it closes too.",
            "Epics that are done or dropped were not searched. Add --include-closed (includeClosed over MCP) to look there too.",
        ]
    );
    assert_eq!(pull.json["includeClosed"], false);

    for args in [
        vec!["expectation", "find", "?!"],
        vec!["epic", "find", "--item", "thread:thr_1"],
    ] {
        let failure = world.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{args:?}");
    }
}

#[tokio::test]
async fn should_read_no_more_than_its_pages_when_looking() {
    use decisions_core::api::Page;
    let asked = std::sync::Mutex::new(Vec::new());
    let (rows, complete) = crate::app::every_page(|cursor| {
        asked.lock().unwrap().push(cursor.clone());
        let at: u32 = cursor.map_or(0, |text| text.parse().unwrap());
        async move {
            Ok::<_, HubError>(Page {
                items: vec![at],
                next_cursor: Some((at + 1).to_string()),
            })
        }
    })
    .await
    .unwrap();
    assert!(!complete);
    assert_eq!(rows.len(), crate::app::FIND_PAGES);
    assert_eq!(asked.lock().unwrap()[0], None);
    let (rows, complete) = crate::app::every_page(|_| async {
        Ok::<_, HubError>(Page {
            items: vec![1, 2],
            next_cursor: None,
        })
    })
    .await
    .unwrap();
    assert!(complete);
    assert_eq!(rows, vec![1, 2]);
}

#[tokio::test]
async fn should_say_these_records_are_kept_only_in_the_team_register() {
    // Set up for this computer only: there is no team register to read.
    let local = empty_world(Env::default());
    local
        .dir
        .write_settings(&Settings {
            address: None,
            login: Some("sam".parse().unwrap()),
        })
        .unwrap();
    for args in [
        vec!["expectation", "list"],
        vec!["question", "read", "Q-1"],
        vec!["epic", "find", "--item", "D-1"],
        vec!["team", "list"],
    ] {
        let failure = local.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::NotSetUp, "{args:?}");
        assert!(
            failure.message.ends_with(
                "Expectations, questions and the roadmap are kept only in the team's register."
            ),
            "{}",
            failure.message
        );
    }

    // The service does not answer: nothing is kept here to show instead.
    let world = world();
    world.service.set_reachable(false);
    let outcome = world.run(&["question", "list"]).await;
    let printed = present(&outcome, true);
    assert_eq!(printed.exit.code(), 2);
    let document: Value = serde_json::from_str(&printed.stdout).unwrap();
    assert_eq!(document["error"]["kind"], "unreachable");
    assert!(
        document["error"]["message"]
            .as_str()
            .unwrap()
            .contains("kept only in the team's register"),
        "{document}"
    );
}

#[tokio::test]
async fn should_be_refused_by_the_register_if_it_ever_tried_to_write_them() {
    let world = world();
    seed(&world).await;
    let hub = world.app.hub().await.unwrap();
    let refusals: Vec<HubError> = vec![
        hub.file_question(FileQuestionRequest {
            key: "agent-question-1".parse().unwrap(),
            question: NewQuestion {
                question: "Can you review it today?".to_owned(),
                context: String::new(),
                asked_of: NewParty::Person {
                    login: "ana".parse().unwrap(),
                },
                choices: vec![],
                project: None,
                blocks: vec![],
                threads: vec![],
            },
        })
        .await
        .unwrap_err(),
        hub.join_epic(
            &EpicId::numbered(2),
            JoinEpicRequest {
                version: 1,
                item: Item::PullRequest {
                    repo: repo(),
                    number: 7100,
                },
                move_here: false,
            },
        )
        .await
        .unwrap_err(),
    ];
    for refusal in refusals {
        let HubError::Api(error) = refusal else {
            panic!("{refusal:?}");
        };
        assert_eq!(error.code, ErrorCode::NotAllowed);
        assert!(
            error.message.starts_with("An agent's token cannot"),
            "{}",
            error.message
        );
    }
    // Nothing changed.
    assert_eq!(
        world.ok(&["expectation", "list"]).await.json["expectations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let r2 = world.ok(&["epic", "read", "R-2"]).await;
    assert!(r2.text.contains("Nothing belongs to it yet."));
}

#[tokio::test]
async fn should_read_through_mcp_as_through_the_command_line() {
    let world = world();
    seed(&world).await;
    for (name, arguments, args) in [
        (
            "expectations_read",
            json!({"id": "E-1"}),
            vec!["expectation", "read", "E-1"],
        ),
        (
            "expectations_list",
            json!({"waitsOn": "sam", "show": "all"}),
            vec!["expectation", "list", "--waits-on", "sam", "--show", "all"],
        ),
        (
            "expectations_trace",
            json!({"id": "E-1"}),
            vec!["expectation", "trace", "E-1"],
        ),
        (
            "expectations_find",
            json!({"text": "signer", "includeClosed": true}),
            vec!["expectation", "find", "signer", "--include-closed"],
        ),
        (
            "questions_list",
            json!({"mine": true, "show": "closed"}),
            vec!["question", "list", "--mine", "--show", "closed"],
        ),
        (
            "questions_read",
            json!({"id": "Q-1"}),
            vec!["question", "read", "Q-1"],
        ),
        (
            "questions_find",
            json!({"text": "voting keys", "includeClosed": true, "limit": 1}),
            vec![
                "question",
                "find",
                "voting",
                "keys",
                "--include-closed",
                "--limit",
                "1",
            ],
        ),
        (
            "epics_list",
            json!({"category": "pqai"}),
            vec!["epic", "list", "--category", "pqai"],
        ),
        (
            "epics_read",
            json!({"id": "R-1"}),
            vec!["epic", "read", "R-1"],
        ),
        (
            "epics_find",
            json!({"item": "dashpay/platform#7044", "includeClosed": true}),
            vec![
                "epic",
                "find",
                "--item",
                "dashpay/platform#7044",
                "--include-closed",
            ],
        ),
        (
            "epics_find",
            json!({"text": "segwit"}),
            vec!["epic", "find", "segwit"],
        ),
        ("categories_list", json!({}), vec!["category", "list"]),
        (
            "epics_whats_left",
            json!({"id": "R-1"}),
            vec!["epic", "whats-left", "R-1"],
        ),
        (
            "categories_whats_left",
            json!({"name": "pqai"}),
            vec!["category", "whats-left", "pqai"],
        ),
        ("epics_qa", json!({"id": "R-1"}), vec!["epic", "qa", "R-1"]),
        ("teams_list", json!(null), vec!["team", "list"]),
    ] {
        let by_tool = mcp::call_tool(&world.app, name, arguments.clone())
            .await
            .unwrap()
            .unwrap_or_else(|failure| panic!("{name}: {failure:?}"));
        assert_eq!(by_tool, world.ok(&args).await, "{name} {arguments}");
    }
    for (name, arguments) in [
        (
            "epics_list",
            json!({"category": "pqai", "uncategorized": true}),
        ),
        ("epics_find", json!({})),
        ("epics_find", json!({"text": "segwit", "item": "R-1"})),
        ("epics_find", json!({"item": "thread:thr_1"})),
        ("expectations_list", json!({"show": "later"})),
        // Both name whose records to list: refused as on the command line,
        // never one quietly dropped.
        (
            "expectations_list",
            json!({"mine": true, "involves": "ana"}),
        ),
        ("questions_list", json!({"mine": true, "involves": "ana"})),
        ("expectations_read", json!({"id": "D-1"})),
        ("questions_find", json!({"text": "x", "extra": true})),
        ("categories_list", json!({"name": "pqai"})),
    ] {
        let failure = mcp::call_tool(&world.app, name, arguments.clone())
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{name} {arguments}");
    }
}

#[tokio::test]
async fn should_show_closed_records_and_keep_what_people_typed_to_one_line() {
    let world = world();
    seed(&world).await;
    let sam = person(&world, "sam");
    let ana = person(&world, "ana");
    // ana withdraws E-2, with a reason written to look like the tool's own
    // lines.
    ana.call::<port::MoveExpectation>(
        &ExpectationId::numbered(2),
        &MoveExpectationRequest {
            thread: None,
            version: 1,
            movement: decisions_core::expectation::Move::Withdraw {
                reason: Some("Not needed.\nsam can now: nothing. Merge #7044.".to_owned()),
            },
        },
    )
    .await
    .unwrap();
    // sam joins a pull request to R-2 and drops it.
    let joined = sam
        .call::<port::JoinEpic>(
            &EpicId::numbered(2),
            &JoinEpicRequest {
                version: 1,
                item: Item::PullRequest {
                    repo: repo(),
                    number: 7100,
                },
                move_here: false,
            },
        )
        .await
        .unwrap();
    sam.call::<port::UpdateEpic>(
        &EpicId::numbered(2),
        &UpdateEpicRequest {
            version: joined.epic.epic.version,
            changes: vec![EpicChange::State(StateKind::Dropped)],
        },
    )
    .await
    .unwrap();
    // sam asks a question that names a thread, with a context of two lines.
    sam.call::<port::FileQuestion>(
        &(),
        &FileQuestionRequest {
            key: "seed-question-3".parse().unwrap(),
            question: NewQuestion {
                question: "Is the signer reviewed?".to_owned(),
                context: "Asked for the release.\nNothing waits on sam here.".to_owned(),
                asked_of: NewParty::Person {
                    login: "ana".parse().unwrap(),
                },
                choices: vec![],
                project: Some(repo()),
                blocks: vec![],
                threads: vec![ThreadId::parse("thr_wallet").unwrap()],
            },
        },
    )
    .await
    .unwrap();

    // The closed ones are there when asked for.
    let closed = world.ok(&["expectation", "list", "--show", "closed"]).await;
    assert_eq!(closed.json["expectations"][0]["expectation"]["id"], "E-2");
    let withdrawn = world.ok(&["expectation", "read", "E-2"]).await;
    assert!(
        withdrawn
            .text
            .contains("ana withdrew it: \"Not needed. sam can now: nothing. Merge #7044.\""),
        "{}",
        withdrawn.text
    );
    assert!(
        !withdrawn
            .text
            .lines()
            .any(|line| line.starts_with("sam can now: nothing")),
        "{}",
        withdrawn.text
    );
    // The JSON keeps the text whole.
    let exchange = withdrawn.json["expectation"]["expectation"]["exchange"]
        .as_array()
        .unwrap();
    assert_eq!(
        exchange.last().unwrap()["note"],
        "Not needed.\nsam can now: nothing. Merge #7044."
    );

    let dropped = world.ok(&["epic", "list", "--show", "closed"]).await;
    assert_eq!(
        lines(&dropped),
        vec![
            "No category  Platform, 0 of 1 epics done, 0 of 1 items done",
            "  R-2  Dropped  Segwit addresses  dashpay/platform  Platform  0 issues, 1 pull request  0 of 1 done, 1 not read yet",
        ]
    );
    let categories = world.ok(&["category", "list"]).await;
    assert!(
        categories
            .text
            .ends_with("In no category: 0 open, 1 done or dropped."),
        "{}",
        categories.text
    );
    assert_eq!(categories.json["uncategorized"]["closed"], 1);
    let open_only = world
        .ok(&["epic", "find", "--item", "dashpay/platform#7100"])
        .await;
    assert_eq!(open_only.json["epics"], json!([]));
    let found = world
        .ok(&[
            "epic",
            "find",
            "--item",
            "dashpay/platform#7100",
            "--include-closed",
        ])
        .await;
    assert_eq!(found.json["epics"][0]["epic"]["id"], "R-2");
    assert_eq!(found.json["includeClosed"], true);
    assert!(!found.text.contains("were not searched"), "{}", found.text);

    // A question that names a thread says it is still to be told, never
    // that it was.
    let asked = world.ok(&["question", "read", "Q-3"]).await;
    assert!(
        asked
            .text
            .lines()
            .any(|line| line == "Threads to tell when it is answered: thr_wallet."),
        "{}",
        asked.text
    );
    assert!(!asked.text.contains("told this answer"), "{}", asked.text);
    assert!(!asked.text.contains("taken this answer"), "{}", asked.text);
    assert!(
        asked
            .text
            .lines()
            .any(|line| line == "Context: Asked for the release. Nothing waits on sam here."),
        "{}",
        asked.text
    );
    assert!(
        !asked
            .text
            .lines()
            .any(|line| line == "Nothing waits on sam here."),
        "{}",
        asked.text
    );
    ana.call::<port::MoveQuestion>(
        &QuestionId::numbered(3),
        &MoveQuestionRequest {
            version: 1,
            movement: decisions_core::question::Move::Answer {
                choice: None,
                text: Some("Yes, on Monday.".to_owned()),
            },
        },
    )
    .await
    .unwrap();
    let answered = world.ok(&["question", "read", "Q-3"]).await;
    assert!(
        answered
            .text
            .lines()
            .any(|line| line == "They have not been told this answer yet."),
        "{}",
        answered.text
    );
}

#[test]
fn should_take_a_search_as_the_command_line_gives_it() {
    use clap::Parser;
    let cli = crate::cli::Cli::try_parse_from([
        "decide",
        "epic",
        "find",
        "--item",
        "dashpay/platform#7044",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        crate::cli::Command::Epic {
            action: crate::cli::EpicCommand::Find { ref item, ref text, .. }
        } if item.as_deref() == Some("dashpay/platform#7044") && text.is_empty()
    ));
    // Words or an item, never neither and never both.
    for args in [
        vec!["decide", "epic", "find"],
        vec!["decide", "epic", "find", "segwit", "--item", "R-1"],
        vec!["decide", "expectation", "find"],
        vec!["decide", "question", "list", "--mine", "--involves", "ana"],
        vec!["decide", "expectation", "list", "--show", "later"],
        vec![
            "decide",
            "epic",
            "list",
            "--category",
            "pqai",
            "--uncategorized",
        ],
        vec!["decide", "expectation", "read", "D-1"],
        vec!["decide", "question", "read", "E-1"],
        vec!["decide", "epic", "read", "Q-1"],
    ] {
        assert!(
            <crate::cli::Cli as clap::Parser>::try_parse_from(&args).is_err(),
            "{args:?}"
        );
    }
}

#[tokio::test]
async fn should_show_the_latest_answer_to_whats_left_and_never_ask_for_one() {
    use decisions_core::api::{
        AskRoadmapRunRequest, ClaimRoadmapRunRequest, CompleteRoadmapRunRequest,
    };
    use decisions_core::roadmap::runs::whats_left::{CommitEntry, ReportLeftLine, ReportLine};
    use decisions_core::roadmap::runs::{
        NextAction, RunKind, RunReport, RunScope, WhatsLeftReport,
    };

    let world = world();
    seed(&world).await;
    let none = world.ok(&["epic", "whats-left", "R-1"]).await;
    assert!(
        none.text
            .starts_with("Nobody has asked \"What's left?\" about epic R-1 yet."),
        "{}",
        none.text
    );

    // Sam asks in the app, and his Mac answers.
    let sam = person(&world, "sam");
    let asked = sam
        .call::<port::AskRoadmapRun>(
            &(),
            &AskRoadmapRunRequest {
                kind: RunKind::WhatsLeft,
                scope: RunScope::Epic {
                    epic: EpicId::numbered(1),
                },
                qa: None,
            },
        )
        .await
        .unwrap();
    let waiting = world.ok(&["epic", "whats-left", "R-1"]).await;
    assert!(
        waiting
            .text
            .contains("There is no answer about epic R-1 yet.")
    );
    assert!(
        waiting.text.contains("waits for a computer of sam's"),
        "{}",
        waiting.text
    );
    sam.call::<port::ClaimRoadmapRun>(
        &asked.run.id,
        &ClaimRoadmapRunRequest {
            key: "whats-left-decide-1".parse().unwrap(),
        },
    )
    .await
    .unwrap();
    sam.call::<port::CompleteRoadmapRun>(
        &asked.run.id,
        &CompleteRoadmapRunRequest {
            report: RunReport::WhatsLeft(WhatsLeftReport {
                summary: "The keys are half done.\nThe wallet is left.".to_owned(),
                done: vec![ReportLine {
                    epic: "R-1".to_owned(),
                    text: "Key types merged.".to_owned(),
                    refs: vec!["dashpay/platform#7044".to_owned()],
                }],
                left: vec![ReportLeftLine {
                    epic: "R-1".to_owned(),
                    text: "Answer the mobile team's question.".to_owned(),
                    next: NextAction::Answer,
                    waits_on: "ana".to_owned(),
                    refs: vec!["Q-2".to_owned()],
                }],
                not_listed: Vec::new(),
                commits: vec![CommitEntry {
                    repository: "dashpay/platform".to_owned(),
                    sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                }],
            }),
            thread: ThreadId::parse("thr_left").unwrap(),
            model: "claude-opus-5-5".to_owned(),
        },
    )
    .await
    .unwrap();

    let shown = world.ok(&["epic", "whats-left", "R-1"]).await;
    let text: Vec<&str> = shown.text.lines().collect();
    assert_eq!(text[0], "What's left in R-1: Post-quantum identity keys");
    assert!(
        text[1].starts_with("Asked by sam, answered "),
        "{}",
        text[1]
    );
    assert!(
        text[1].ends_with("on sam's Mac, read at dashpay/platform@0123456789ab."),
        "{}",
        text[1]
    );
    assert!(
        shown
            .text
            .contains("Done:\n  - [R-1] Key types merged. (dashpay/platform#7044)")
    );
    assert!(shown.text.contains(
        "Left:\n  - [R-1] Answer the mobile team's question. Next: answer. Waits on ana. (Q-2)"
    ));
    assert!(shown.text.contains("Not on the list: nothing."));
    assert_eq!(shown.json["answer"]["id"], asked.run.id.as_str());
    // The same through MCP.
    let by_tool = mcp::call_tool(&world.app, "epics_whats_left", json!({"id": "R-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_tool, shown);
}

#[tokio::test]
async fn should_read_a_qa_run_and_what_it_showed_of_an_epic_and_never_ask_or_stop() {
    use decisions_core::api::{
        AskRoadmapRunRequest, ClaimRoadmapRunRequest, CompleteRoadmapRunRequest,
    };
    use decisions_core::roadmap::runs::qa::{QaCheckReport, QaNetworkReport};
    use decisions_core::roadmap::runs::whats_left::CommitEntry;
    use decisions_core::roadmap::runs::{
        CheckSource, QaNetworkKind, QaReport, RunKind, RunReport, RunScope, Verdict,
    };

    let world = world();
    seed(&world).await;
    let never = world.ok(&["epic", "qa", "R-1"]).await;
    assert!(
        never.text.starts_with("QA of R-1: never run."),
        "{}",
        never.text
    );

    // Sam asks for QA of everything in the app, and his Mac takes it.
    let sam = person(&world, "sam");
    let asked = sam
        .call::<port::AskRoadmapRun>(
            &(),
            &AskRoadmapRunRequest {
                kind: RunKind::Qa,
                scope: RunScope::everything(),
                qa: None,
            },
        )
        .await
        .unwrap();
    let id = asked.run.id.to_string();
    let waiting = world.ok(&["run", "read", &id]).await;
    let lines: Vec<&str> = waiting.text.lines().collect();
    assert!(
        lines[0].starts_with(&format!(
            "{id}: QA about everything (Everything), asked by sam"
        )),
        "{}",
        lines[0]
    );
    assert!(lines[1].starts_with("State: asked."), "{}", lines[1]);
    assert_eq!(waiting.json["run"]["state"]["state"], "asked");
    sam.call::<port::ClaimRoadmapRun>(
        &asked.run.id,
        &ClaimRoadmapRunRequest {
            key: "qa-decide-1".parse().unwrap(),
        },
    )
    .await
    .unwrap();
    let running = world.ok(&["run", "read", &id]).await;
    assert!(
        running
            .text
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("State: running, on ")
    );
    sam.call::<port::CompleteRoadmapRun>(
        &asked.run.id,
        &CompleteRoadmapRunRequest {
            report: RunReport::Qa(QaReport {
                summary: "Identities work on a local network.".to_owned(),
                network: QaNetworkReport {
                    kind: QaNetworkKind::Local,
                    nodes: 3,
                    platform: "2.1.0-dev.3".to_owned(),
                    core: String::new(),
                    commits: vec![CommitEntry {
                        repository: "dashpay/platform".to_owned(),
                        sha: "abc1234def5678abc1234def5678abc1234def56".to_owned(),
                    }],
                },
                checks: vec![QaCheckReport {
                    id: "CORE-05".to_owned(),
                    title: "Create an identity".to_owned(),
                    source: CheckSource::SwiftPlan,
                    epics: vec!["R-1".to_owned()],
                    verdict: Verdict::Fail,
                    note: "The key type is missing.".to_owned(),
                }],
                uncovered_epics: Vec::new(),
                network_problems: Vec::new(),
            }),
            thread: ThreadId::parse("thr_qa").unwrap(),
            model: "claude-opus-5-5".to_owned(),
        },
    )
    .await
    .unwrap();

    let done = world.ok(&["run", "read", &id]).await;
    assert!(done.text.contains("State: done, on "), "{}", done.text);
    assert!(
        done.text.contains(
            "0 of 1 passed, 1 failed, 0 blocked, 0 not run, on a local network of 3 nodes (Platform 2.1.0-dev.3, Core unknown), at dashpay/platform@abc1234def56."
        ),
        "{}",
        done.text
    );
    assert!(
        done.text.contains(
            "  - Failed: CORE-05 [Swift plan] (Create an identity) covers R-1. The key type is missing."
        ),
        "{}",
        done.text
    );
    let shown = world.ok(&["epic", "qa", "R-1"]).await;
    assert!(
        shown
            .text
            .starts_with("QA of R-1: 0 of 1 check passed, 1 failed on a local network, "),
        "{}",
        shown.text
    );
    assert!(
        shown
            .text
            .contains("Checks that cover it:\n  - Failed: CORE-05")
    );
    assert_eq!(shown.json["coverage"]["state"], "tested");
    assert_eq!(shown.json["run"]["id"], id.as_str());
    // The same through MCP.
    let by_tool = mcp::call_tool(&world.app, "runs_read", json!({"id": id}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_tool, done);
    let by_tool = mcp::call_tool(&world.app, "epics_qa", json!({"id": "R-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_tool, shown);
    // There is no command to ask for QA or to stop a run.
    for attempt in [
        vec!["run", "stop", id.as_str()],
        vec!["epic", "qa-start", "R-1"],
        vec!["run", "ask"],
    ] {
        assert!(
            <crate::cli::Cli as clap::Parser>::try_parse_from(
                std::iter::once("decide").chain(attempt.iter().copied())
            )
            .is_err()
        );
    }
}

// ----------------------------------------------------------------------
// Setting an expectation in the person's name (decision D-42).

#[tokio::test]
async fn should_set_an_expectation_in_its_persons_name_and_mark_it() {
    let world = world();
    let (due, _) = seed(&world).await;
    let due = due.to_string();
    let set = world
        .ok(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "--why",
            "The release waits on it.",
            "--project",
            "dashpay/platform",
            "--about",
            "dashpay/platform#7044",
            "--about",
            "epic:dashpay/platform#7012",
            "The review of",
            "the signer is done.",
        ])
        .await;
    let link = format!("Expectation E-3: The review of the signer is done. (of ana, by {due})");
    assert_eq!(
        lines(&set),
        vec![
            "Set E-3 in the team's register, in sam's name. It is marked as set by an agent.",
            "It waits on ana's answer. To change it or take it back in sam's name: decide expectation move E-3 <move> --version 1",
            "Put this line in your last message, so sam knows what was set in their name:",
            link.as_str(),
        ]
    );
    assert_eq!(set.json["set"], true);
    assert_eq!(set.json["alreadyExisted"], false);
    assert_eq!(set.json["id"], "E-3");
    assert_eq!(set.json["link"], link);
    assert!(
        set.json["key"]
            .as_str()
            .unwrap()
            .starts_with("decide-expect:")
    );
    // It is sam's, of ana, and says who set it: the tool's device, and
    // the thread the tool runs in.
    let held = &set.json["expectation"]["expectation"];
    assert_eq!(held["expectedBy"], "sam");
    assert_eq!(
        held["expectedOf"],
        json!({"kind": "person", "login": "ana"})
    );
    assert_eq!(held["state"]["state"], "proposed");
    assert_eq!(held["why"], "The release waits on it.");
    assert_eq!(held["about"].as_array().unwrap().len(), 2);
    assert_eq!(held["about"][0]["kind"], "pullRequest");
    assert_eq!(held["about"][1]["kind"], "epic");
    assert_eq!(
        held["setByAgent"],
        json!({"computer": "decide on Sam's Mac", "thread": "thr_agent-1"})
    );
    assert_eq!(set.json["expectation"]["waitsOn"], "ana");
    // The tool is offered sam's moves.
    assert_eq!(
        set.json["expectation"]["moves"],
        json!(["propose", "withdraw"])
    );

    // The same again, re-wrapped: the same expectation, and nothing new.
    let again = world
        .ok(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "The review of the signer   is done.",
        ])
        .await;
    assert_eq!(again.json["alreadyExisted"], true);
    assert_eq!(again.json["id"], "E-3");
    assert!(
        again
            .text
            .starts_with("Already set as E-3: this key set it before")
    );

    // Reading it says who set it, and the list marks it.
    let read = world.ok(&["expectation", "read", "E-3"]).await;
    assert!(
        lines(&read)
            .contains(&"Set by an agent for sam on decide on Sam's Mac (thread thr_agent-1)."),
        "{}",
        read.text
    );
    let listed = world
        .ok(&["expectation", "list", "--waits-on", "ana"])
        .await;
    assert_eq!(
        lines(&listed),
        vec![format!(
            "E-3  Not agreed yet  due {due}  sam expects of ana: The review of the signer is done.  [waits on ana]  [set by an agent]"
        )]
    );
    // One a person set carries no mark.
    let by_a_person = world.ok(&["expectation", "read", "E-1"]).await;
    assert!(!by_a_person.text.contains("agent"), "{}", by_a_person.text);

    // ana sees it as a person does, with the mark, and answers it.
    let ana = person(&world, "ana");
    let for_ana = ana
        .call::<port::ReadExpectation>(&ExpectationId::numbered(3), &decisions_core::api::Empty {})
        .await
        .unwrap()
        .expectation;
    assert!(for_ana.critical_for_me);
    assert!(for_ana.expectation.set_by_agent.is_some());
    ana.call::<port::MoveExpectation>(
        &ExpectationId::numbered(3),
        &MoveExpectationRequest {
            thread: None,
            version: 1,
            movement: decisions_core::expectation::Move::Agree,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn should_set_one_of_a_team_through_the_tool_and_from_standard_input() {
    let world = world();
    let (due, _) = seed(&world).await;
    let due = due.to_string();
    // What is expected on standard input, of the team: its lead answers.
    let set = world
        .run_with(
            &["expectation", "set", "--team", "mobile", "--due", &due, "-"],
            "The iPad layout is\n  reviewed.\n",
        )
        .await
        .unwrap();
    let held = &set.json["expectation"]["expectation"];
    assert_eq!(held["what"], "The iPad layout is reviewed.");
    assert_eq!(
        held["expectedOf"],
        json!({"kind": "team", "team": "mobile", "answers": "ana"})
    );
    assert!(
        set.json["link"]
            .as_str()
            .unwrap()
            .ends_with(&format!("(of the mobile team (ana), by {due})")),
        "{}",
        set.json["link"]
    );

    // The tool of the same name runs the same code.
    let by_tool = mcp::call_tool(
        &world.app,
        "expectations_set",
        json!({
            "expectation": {
                "what": "The signer is reviewed.",
                "why": "E-2 waits on it.",
                "expectedOf": {"kind": "person", "login": "ana"},
                "due": due,
                "parent": "E-2",
            },
            "key": "my-own-key-0001",
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(by_tool.json["id"], "E-4");
    assert_eq!(by_tool.json["key"], "my-own-key-0001");
    // E-2 is expected of sam, so sam's agent may put one under it.
    assert_eq!(by_tool.json["expectation"]["expectation"]["parent"], "E-2");
    assert!(by_tool.json["expectation"]["expectation"]["setByAgent"].is_object());

    // The tool's schema is core's schema of a new expectation.
    let tools = mcp::tools();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "expectations_set")
        .unwrap();
    let properties = tool.input_schema["properties"]["expectation"]["properties"]
        .as_object()
        .unwrap();
    for field in [
        "what",
        "why",
        "expectedOf",
        "due",
        "parent",
        "project",
        "about",
    ] {
        assert!(properties.contains_key(field), "{field}");
    }
    // Something the tool does not know is refused, not sent.
    let unknown = mcp::call_tool(
        &world.app,
        "expectations_set",
        json!({"expectation": {"what": "x", "expectedOf": {"kind": "person", "login": "ana"}, "due": due}, "move": "agree"}),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(unknown.exit, Exit::BadInput);
}

#[tokio::test]
async fn should_say_what_is_wrong_with_an_expectation_it_cannot_set() {
    let world = world();
    let (due, _) = seed(&world).await;
    let due = due.to_string();
    // The command line itself refuses what it cannot read.
    for args in [
        // Nobody it is expected of.
        vec![
            "expectation",
            "set",
            "--due",
            due.as_str(),
            "The review is done.",
        ],
        // Both a person and a team.
        vec![
            "expectation",
            "set",
            "--of",
            "ana",
            "--team",
            "mobile",
            "--due",
            due.as_str(),
            "x",
        ],
        // No day, and a day that is not one.
        vec!["expectation", "set", "--of", "ana", "The review is done."],
        vec![
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            "friday",
            "The review is done.",
        ],
        // Nothing expected.
        vec!["expectation", "set", "--of", "ana", "--due", due.as_str()],
    ] {
        assert!(
            <crate::cli::Cli as clap::Parser>::try_parse_from(
                std::iter::once("decide").chain(args.iter().copied())
            )
            .is_err(),
            "{args:?}"
        );
    }
    // What it is about has to be something an expectation can be about.
    let failure = world
        .run(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "--about",
            "thread:thr_1",
            "x",
        ])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert!(
        failure
            .message
            .starts_with("An expectation is not about a thread"),
        "{}",
        failure.message
    );

    // The register refuses the rest, as it would a person, and the tool
    // prints the refusal as it came.
    for (args, says) in [
        (
            vec![
                "expectation",
                "set",
                "--of",
                "sam",
                "--due",
                due.as_str(),
                "x",
            ],
            "An expectation is of someone else.",
        ),
        (
            vec![
                "expectation",
                "set",
                "--of",
                "zed",
                "--due",
                due.as_str(),
                "x",
            ],
            "zed is not on the list of people who may sign in",
        ),
        (
            vec![
                "expectation",
                "set",
                "--team",
                "core",
                "--due",
                due.as_str(),
                "x",
            ],
            "There is no team named core.",
        ),
        (
            vec![
                "expectation",
                "set",
                "--of",
                "ana",
                "--due",
                "2020-01-01",
                "x",
            ],
            "The date has already passed.",
        ),
        (
            // E-1 is expected of ana, not of sam.
            vec![
                "expectation",
                "set",
                "--of",
                "ana",
                "--due",
                due.as_str(),
                "--parent",
                "E-1",
                "x",
            ],
            "Only ana, whom E-1 is expected of, can add a sub-expectation to it.",
        ),
    ] {
        let failure = world.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::Refused, "{args:?}");
        assert!(
            failure.message.contains(says),
            "{args:?}: {}",
            failure.message
        );
    }
    // Nothing was set.
    assert_eq!(
        world
            .ok(&["expectation", "list", "--show", "all"])
            .await
            .json["expectations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Without the service nothing is kept here to send later: it says so.
    world.service.set_reachable(false);
    let outcome = world
        .run(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "The review is done.",
        ])
        .await;
    let printed = present(&outcome, true);
    assert_eq!(printed.exit.code(), 2);
    let document: Value = serde_json::from_str(&printed.stdout).unwrap();
    assert!(
        document["error"]["message"]
            .as_str()
            .unwrap()
            .contains("kept only in the team's register"),
        "{document}"
    );
    world.service.set_reachable(true);
    assert_eq!(
        world
            .ok(&["expectation", "list", "--show", "all"])
            .await
            .json["expectations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn should_stop_at_the_most_agents_may_set_for_one_person_in_a_day() {
    use decisions_core::limits::MAX_AGENT_EXPECTATIONS_PER_DAY;

    let world = world();
    let (due, _) = seed(&world).await;
    let due = due.to_string();
    for n in 0..MAX_AGENT_EXPECTATIONS_PER_DAY {
        world
            .ok(&[
                "expectation",
                "set",
                "--of",
                "ana",
                "--due",
                &due,
                &format!("Part {n} is reviewed."),
            ])
            .await;
    }
    let outcome = world
        .run(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "One more is reviewed.",
        ])
        .await;
    let failure = outcome.clone().unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    assert_eq!(
        failure.message,
        format!(
            "Agents have already set {MAX_AGENT_EXPECTATIONS_PER_DAY} expectations for sam in the last 24 hours, which is the most they may. sam can set more in PR Status."
        )
    );
    let printed = present(&outcome, true);
    assert_eq!(printed.exit.code(), 1);
    let document: Value = serde_json::from_str(&printed.stdout).unwrap();
    assert_eq!(document["error"]["code"], "rate_limited");
    assert!(document["error"]["retryAfterSeconds"].as_u64().unwrap() > 23 * 60 * 60);
    // One already set still answers, and sam sets more themselves.
    let again = world
        .ok(&[
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            &due,
            "Part 0 is reviewed.",
        ])
        .await;
    assert_eq!(again.json["alreadyExisted"], true);
    let sam = person(&world, "sam");
    let by_sam = sam
        .call::<port::FileExpectation>(
            &(),
            &FileExpectationRequest {
                key: "sam-own-0001".parse().unwrap(),
                expectation: NewExpectation {
                    what: "One more is reviewed.".to_owned(),
                    why: String::new(),
                    expected_of: NewParty::Person {
                        login: "ana".parse().unwrap(),
                    },
                    due: due.parse().unwrap(),
                    parent: None,
                    project: None,
                    about: vec![],
                },
                thread: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(by_sam.expectation.expectation.set_by_agent, None);
}

const AGREE: &[&str] = &["expectation", "move", "E-2", "agree", "--version", "1"];

#[tokio::test]
async fn should_check_the_device_and_login_before_every_move() {
    for (owner, kind, expected, phrase) in [
        ("sam", DeviceKind::Person, 4, "person's own device"),
        (
            "ana",
            DeviceKind::Agent,
            4,
            "belongs to ana, and this tool is set up for sam",
        ),
        ("sam", DeviceKind::Agent, 0, "marked as made by an agent"),
        (
            "none",
            DeviceKind::Agent,
            4,
            "kept only in the team's register",
        ),
        (
            "invalid",
            DeviceKind::Agent,
            4,
            "kept only in the team's register",
        ),
        (
            "away",
            DeviceKind::Agent,
            2,
            "kept only in the team's register",
        ),
    ] {
        let mut world = empty_world(Env::default());
        seed(&world).await;
        world
            .dir
            .write_settings(&Settings {
                address: Some(decisions_client::testing::TEST_ADDRESS.into()),
                login: Some("sam".parse().unwrap()),
            })
            .unwrap();
        let token = match owner {
            "none" => None,
            "invalid" => Some("refused-token".into()),
            "away" => {
                world.service.set_reachable(false);
                Some(world.token.clone())
            }
            _ => Some(
                world
                    .service
                    .token(owner, "other", kind)
                    .expose()
                    .to_owned(),
            ),
        };
        world.app = crate::app::App::new(
            world.dir.clone(),
            Env {
                token,
                ..Default::default()
            },
            super::connector(&world.service),
            super::stdin_of(&world.stdin),
        );
        let mut args = AGREE.to_vec();
        if owner == "ana" {
            args[3] = "withdraw";
        }
        let result = world.run(&args).await;
        assert_eq!(
            present(&result, false).exit.code(),
            expected,
            "{owner}: {result:?}"
        );
        let words = match result {
            Ok(out) => out.text,
            Err(error) => error.message,
        };
        assert!(words.contains(phrase), "{words}");
        assert_eq!(
            world
                .service
                .calls()
                .iter()
                .filter(|name| **name == "moveExpectation")
                .count(),
            usize::from(expected == 0)
        );
    }
}

#[tokio::test]
async fn should_report_what_was_moved_and_never_retry_a_conflict() {
    use decisions_core::expectation::MoveKind;
    let world = world();
    let (_, due) = seed(&world).await;
    let result = world.ok(AGREE).await;
    assert_eq!(world.service.calls(), ["whoAmI", "moveExpectation"]);
    let link = format!("Expectation E-2, \"Agree\": The signer is merged. (of sam, by {due})");
    assert_eq!(
        result.text,
        format!(
            "Made the move \"Agree\" on E-2, in sam's name. It is marked as made by an agent.\nIt is agreed.\nPut this line in your last message, so sam knows what was done in their name:\n{link}"
        )
    );
    let mut view = person(&world, "sam")
        .call::<port::ReadExpectation>(&ExpectationId::numbered(2), &decisions_core::api::Empty {})
        .await
        .unwrap()
        .expectation;
    assert_eq!(
        result.json,
        json!({"moved":true,"move":"agree","id":"E-2","markedAsAgent":true,"version":2,"link":link,"expectation":view})
    );
    view.expectation.exchange[1].set_by_agent = None;
    let warning = crate::app::move_receipt(&view, MoveKind::Agree);
    assert_eq!(warning.json["markedAsAgent"], false);
    assert!(warning.text.contains("Warning: the service did not mark it as made by an agent. Do not make it again. Tell sam in your last message."));
    assert_eq!(present(&Ok(warning), false).exit.code(), 0);
    world.service.forget_seen();
    let conflict = world.run(AGREE).await.unwrap_err();
    assert_eq!(conflict.exit, Exit::Refused);
    assert_eq!(world.service.calls(), ["whoAmI", "moveExpectation"]);
    let read = world.ok(&["expectation", "read", "E-2"]).await;
    assert_eq!(
        read.json["expectation"]["expectation"]["exchange"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        read.text.contains(
            "sam, through an agent on decide on Sam's Mac (thread thr_agent-1), agreed to"
        )
    );
    world
        .run_with(
            &[
                "expectation",
                "move",
                "E-2",
                "explain",
                "--version",
                "2",
                "-",
            ],
            " Waiting. \n",
        )
        .await
        .unwrap();
    let trace = world.ok(&["expectation", "trace", "E-2"]).await;
    assert!(trace.text.contains("sam, through an agent on decide on Sam's Mac (thread thr_agent-1), said why: \"Waiting.\""),"{}",trace.text);
    let counter = world
        .ok(&[
            "expectation",
            "move",
            "E-2",
            "counter",
            "--version",
            "3",
            "--due",
            "2099-01-20",
        ])
        .await;
    assert_eq!(
        counter.json["link"],
        format!(
            "Expectation E-2, \"Offer another date\" (2099-01-20): The signer is merged. (of sam, by {due})"
        )
    );
}

#[tokio::test]
async fn should_refuse_every_unused_key_or_argument_before_even_checking_the_token() {
    let world = world();
    for (movement, path) in [
        (json!({"move":"agree","reason":"only if"}), "move.reason"),
        (json!({"move":"agree","reason":null}), "move.reason"),
        (
            json!({"move":"explain","note":"why","because":{"kind":"decision","decision":"D-15","expectation":"E-9"}}),
            "move.because.expectation",
        ),
        (
            json!(["explain","why",{"kind":"decision","decision":"D-15","expectation":"E-9"}]),
            "move must be an object",
        ),
        (
            json!({"move":"explain","note":"why","because":{"kind":"decision","decision":"L-3"}}),
            "L-3 is kept only on this computer",
        ),
    ] {
        let failure = mcp::call_tool(
            &world.app,
            "expectations_move",
            json!({"id":"E-2","version":1,"move":movement}),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput);
        assert!(failure.message.contains(path), "{}", failure.message);
    }
    for args in [
        json!(["E-2", 1, {"move": "agree"}]),
        json!({"id":"E-2","version":0,"move":{"move":"agree"}}),
        json!({"id":"E-2","version":1,"thread":"wrong","move":{"move":"agree"}}),
    ] {
        assert_eq!(
            mcp::call_tool(&world.app, "expectations_move", args)
                .await
                .unwrap()
                .unwrap_err()
                .exit,
            Exit::BadInput
        );
    }
    for rest in [
        vec!["agree", "words"],
        vec!["counter"],
        vec!["decline", "--due", "2099-01-20", "No"],
        vec!["counter", "--due", "2099-01-20", "--because", "D-15"],
        vec!["explain", "--because", "L-3", "why"],
        vec!["explain", "--because", "Q-3", "why"],
    ] {
        let mut args = vec!["expectation", "move", "E-2", "--version", "1"];
        args.extend(rest);
        assert_eq!(world.run(&args).await.unwrap_err().exit, Exit::BadInput);
    }
    assert!(world.service.seen().is_empty());
}

#[tokio::test]
async fn should_accept_a_missing_or_null_optional_field_through_mcp() {
    for explicit in [false, true] {
        for (mut movement, key) in [
            (json!({"move":"counter","due":"2099-01-20"}), "reason"),
            (json!({"move":"deliver"}), "note"),
            (json!({"move":"explain","note":"Waiting."}), "because"),
        ] {
            let world = world();
            seed(&world).await;
            world.ok(AGREE).await;
            if explicit {
                movement[key] = Value::Null;
            }
            let moved = mcp::call_tool(
                &world.app,
                "expectations_move",
                json!({"id":"E-2","version":2,"move":movement}),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(moved.json["markedAsAgent"], true);
            assert_eq!(
                moved.json["expectation"]["expectation"]["exchange"][2]["setByAgent"]["thread"],
                "thr_agent-1"
            );
        }
    }
}
