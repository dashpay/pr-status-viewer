//! Moving decisions from this computer to the team's register: what the
//! preview shows, what is sent and printed, and everything that is refused.

use clap::Parser;
use decisions_client::MovedToTeam;
use decisions_client::fixtures::{asking, filing_for};
use decisions_core::api::{DeviceKind, ErrorCode};
use decisions_core::filing::NewDecision;
use decisions_core::ids::DecisionId;
use decisions_core::link::{
    Direction, Effect, LinkTarget, NewLink, OnChoice, ThreadEffort, WorkBrief,
};
use decisions_core::moving::texts;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{THREAD, World, empty_world, team_filing, world};
use crate::app::{App, Env};
use crate::cli::Cli;
use crate::output::Exit;
use crate::{mcp, present};

/// Files these on this computer, for sam to answer: `L-1` and on.
async fn with(filings: &[NewDecision]) -> World {
    let world = world();
    for filing in filings {
        world.file(&["--local"], filing).await;
    }
    world.service.forget_seen();
    world
}

/// One that holds a finding.
fn finding() -> NewDecision {
    NewDecision {
        why_it_matters: "The vulnerability is not public yet.".to_owned(),
        ..team_filing("Which finding is fixed first?")
    }
}

async fn status_of(world: &World, id: &str) -> Status {
    let hub = world.app.hub().await.unwrap();
    hub.read(&id.parse().unwrap())
        .await
        .unwrap()
        .decision
        .decision
        .status
}

fn results(document: &Value) -> Vec<(&str, &str, &Value)> {
    document["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["from"].as_str().unwrap(),
                row["result"].as_str().unwrap(),
                &row["id"],
            )
        })
        .collect()
}

#[tokio::test]
async fn should_move_one_and_say_what_to_report() {
    let world = with(&[team_filing("Which host?")]).await;
    let moved = world.ok(&["move", "L-1@1", "--to", "team"]).await;
    assert_eq!(
        moved.text,
        "Moved L-1 to the team's register: it is D-1 now. Everyone on the team can read it. No grading was asked for.\n  It is marked as moved by an agent.\n  Stays on this computer: Its history and its comments.\nIt cannot be taken back. Put this line in your last message, so sam knows what others can read now:\nDecision D-1, moved from L-1: Which host?"
    );
    let row = &moved.json["decisions"][0];
    assert_eq!(moved.json["moved"], 1);
    assert_eq!(row["result"], "moved");
    assert_eq!(row["id"], "D-1");
    assert_eq!(row["markedAsAgent"], true);
    assert_eq!(row["error"], Value::Null);
    assert_eq!(row["link"], "Decision D-1, moved from L-1: Which host?");
    assert_eq!(
        row["decision"]["decision"]["movedByAgent"],
        json!({"from": "L-1", "computer": "decide on Sam's Mac", "thread": THREAD})
    );

    // Both say so when they are read.
    let read = world.ok(&["read", "D-1"]).await;
    let line = format!(
        "Moved here by an agent for sam on decide on Sam's Mac (thread {THREAD}). It was L-1 on sam's computer."
    );
    assert!(read.text.lines().any(|held| held == line), "{}", read.text);
    let read = world.ok(&["read", "L-1"]).await;
    let line = format!(
        "Closed by an agent for sam on This computer (thread {THREAD}). Why: Moved to the team's register as D-1."
    );
    assert!(read.text.lines().any(|held| held == line), "{}", read.text);

    // No grading waits anywhere.
    let gradings = world.ok(&["gradings"]).await;
    assert_eq!(gradings.json["jobs"], json!([]));

    // Asked for again, it sends nothing and is no failure.
    world.service.forget_seen();
    let again = world.ok(&["move", "L-1@1", "--to", "team"]).await;
    assert_eq!(
        again.text,
        "L-1 was already replaced by D-1. Nothing was sent."
    );
    assert_eq!(again.json["alreadyMoved"], 1);
    assert_eq!(
        world.service.calls(),
        ["whoAmI", "readDecision"],
        "the text is not sent a second time"
    );
    assert_eq!(world.service.decisions().len(), 1);
}

#[tokio::test]
async fn should_say_what_came_of_each_when_several_are_moved() {
    let world = with(&[
        team_filing("Which host?"),
        asking(filing_for("ana"), "Which runner?"),
        finding(),
        team_filing("Which region?"),
        team_filing("Which cache?"),
    ])
    .await;
    world
        .ok(&["withdraw", "L-5", "--version", "1", "--reason", "Old."])
        .await;
    let args = [
        "move", "L-1@1", "L-2@1", "L-3@1", "L-4@9", "L-5@2", "--to", "team",
    ];
    let failure = world.run(&args).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    let result = Err(failure);
    let printed = present(&result, true);
    assert_eq!(printed.stderr, "");
    let document: Value = serde_json::from_str(&printed.stdout).unwrap();
    assert_eq!(
        results(&document),
        vec![
            ("L-1", "moved", &json!("D-1")),
            ("L-2", "notMoved", &Value::Null),
            ("L-3", "notMoved", &Value::Null),
            ("L-4", "notMoved", &Value::Null),
            ("L-5", "notMoved", &Value::Null),
        ]
    );
    assert_eq!(
        (&document["asked"], &document["moved"]),
        (&json!(5), &json!(1))
    );
    let codes: Vec<&Value> = document["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["error"]["code"])
        .collect();
    assert_eq!(
        codes,
        vec![
            &Value::Null,
            &json!("not_the_decider"),
            &json!("invalid_input"),
            &json!("version_conflict"),
            &json!("invalid_transition")
        ]
    );
    assert_eq!(document["error"]["exit"], 1);

    // In words: each by itself on standard output, and that not all were
    // done on standard error.
    let printed = present(&result, false);
    assert_eq!(printed.exit, Exit::Refused);
    let lines: Vec<&str> = printed.stdout.lines().collect();
    assert_eq!(lines[0], "Moved 1 of 5 decisions to the team's register.");
    for start in [
        "Moved L-1 to the team's register: it is D-1 now.",
        "L-2 was not moved. This try filed nothing. Why: An agent can move only a decision that is its own person's",
        "L-3 was not moved. This try filed nothing. Why: L-3 may hold something that is not public.",
        "L-4 was not moved. This try filed nothing. Why: The decision has changed since it was read",
        "L-5 was not moved. This try filed nothing. Why: L-5 is closed (\"Withdrawn\")",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(start)),
            "{start}\n{}",
            printed.stdout
        );
    }
    assert!(
        printed
            .stdout
            .contains("--person-said (personSaid over MCP)")
    );
    assert!(
        printed.stderr.starts_with(
            "error: 4 of 5 decisions are not in the team's register, or not finished."
        ),
        "{}",
        printed.stderr
    );
    // Only the first ever left this computer.
    assert_eq!(world.service.decisions().len(), 1);
    for id in ["L-2", "L-3", "L-4"] {
        assert_eq!(status_of(&world, id).await, Status::NeedsYou, "{id}");
    }

    // The one that may not be public: with sam's words that name it. One
    // answer does not cover another decision.
    let said = |words: &'static str| ["move", "L-3@1", "--to", "team", "--person-said", words];
    let failure = world.run(&said("L-3=Yes, all of them.")).await.unwrap_err();
    assert!(
        failure.message.contains("have to name L-3"),
        "{}",
        failure.message
    );
    let moved = world.ok(&said("L-3=L-3 can go, it is fixed")).await;
    assert_eq!(moved.json["decisions"][0]["id"], "D-2");
    let read = world.ok(&["read", "L-3"]).await;
    assert!(
        read.text
            .contains("The agent says sam confirmed it: \"L-3 can go, it is fixed\""),
        "{}",
        read.text
    );
}

#[tokio::test]
async fn should_stop_when_the_service_cannot_answer_and_finish_when_asked_again() {
    let world = with(&[
        team_filing("Which host?"),
        team_filing("Which region?"),
        team_filing("Which cache?"),
    ])
    .await;
    let args = ["move", "L-1@1", "L-2@1", "L-3@1", "--to", "team"];

    // Away from the start: nothing is sent, queued or changed.
    world.service.set_reachable(false);
    let failure = world.run(&args).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Unreachable);
    world.service.set_reachable(true);
    let status = world.ok(&["status"]).await;
    assert_eq!(status.json["outboxWaiting"], 0);
    assert!(world.service.decisions().is_empty());

    // The first arrives and its answer is lost: that one may be readable,
    // the others were never tried.
    world.service.lose_answers_of(&["fileDecision"]);
    let failure = world.run(&args).await.unwrap_err();
    assert_eq!(failure.exit, Exit::Unreachable);
    let report = failure.report.clone().unwrap();
    assert_eq!(
        results(&report.json),
        vec![
            ("L-1", "noAnswer", &Value::Null),
            ("L-2", "notTried", &Value::Null),
            ("L-3", "notTried", &Value::Null),
        ]
    );
    assert!(
        report.text.contains(
            "L-1: the service gave no clear answer, so others may be able to read it already."
        ),
        "{}",
        report.text
    );
    assert!(
        report
            .text
            .contains("L-2 was not tried. This run sent nothing of it."),
        "{}",
        report.text
    );
    world.service.lose_answers_of(&[]);
    assert_eq!(world.service.decisions().len(), 1);

    // The same command finishes all three, and files nothing twice.
    let moved = world.ok(&args).await;
    assert_eq!(
        results(&moved.json),
        vec![
            ("L-1", "moved", &json!("D-1")),
            ("L-2", "moved", &json!("D-2")),
            ("L-3", "moved", &json!("D-3")),
        ]
    );
    assert!(
        moved.text.ends_with(
            "Put these lines in your last message, so sam knows what others can read now:\nDecision D-1, moved from L-1: Which host?\nDecision D-2, moved from L-2: Which region?\nDecision D-3, moved from L-3: Which cache?"
        ),
        "{}",
        moved.text
    );
    assert_eq!(world.service.decisions().len(), 3);
}

/// A filing with something to warn about in every way.
fn full() -> NewDecision {
    let mut filing = finding();
    filing.area = Some("sdk".to_owned());
    filing.cannot_be_undone = true;
    filing.options[1].cons = vec!["It undoes L-9.\nOn two lines.".to_owned()];
    filing.links = vec![
        NewLink {
            target: LinkTarget::Work {
                brief: WorkBrief {
                    title: "Fix it".to_owned(),
                    t3_project: "/Users/sam/platform".to_owned(),
                    base_branch: "v5.2-dev".to_owned(),
                    provider: "claude".to_owned(),
                    model: "a-model".to_owned(),
                    effort: ThreadEffort::High,
                    prompt: "Read this.\n\nThen fix it.".to_owned(),
                },
                started: None,
            },
            direction: Direction::Blocks,
            on_choice: vec![OnChoice {
                option: "A".parse().unwrap(),
                effect: Effect::Run {
                    text: Some("Go ahead.".to_owned()),
                },
            }],
        },
        NewLink::blocked_by(LinkTarget::Decision {
            decision: DecisionId::local(1),
        }),
    ];
    filing.linked_decisions = vec![DecisionId::local(1)];
    filing
}

#[tokio::test]
async fn should_preview_the_exact_text_and_send_nothing() {
    let world = with(&[team_filing("Which host?"), full()]).await;
    let preview = world
        .ok(&["move", "L-1", "L-2@1", "--to", "team", "--preview"])
        .await;
    assert!(
        world.service.seen().is_empty(),
        "{:?}",
        world.service.seen()
    );
    assert!(
        preview
            .text
            .starts_with("Preview. Nothing was sent and nothing changed.\n\nL-1, version 1."),
        "{}",
        preview.text
    );

    // Every line of every text is there, word for word.
    let rows = preview.json["decisions"].as_array().unwrap();
    let filing: NewDecision = serde_json::from_value(rows[1]["filing"].clone()).unwrap();
    let written = texts(&filing);
    assert!(written.len() > 15);
    for held in &written {
        for line in held.text.split('\n') {
            assert!(
                preview
                    .text
                    .lines()
                    .any(|shown| shown == format!("  | {line}")),
                "{}: {line}",
                held.place
            );
        }
    }
    for line in [
        "Decider: sam.",
        "Project: dashpay/platform.",
        "Marked \"cannot be undone\".",
        "Option B: small effort, can be undone.",
        "The author's pick: A.",
        "Link 1: it blocks work not started, \"Fix it\", with a-model on claude at high effort; if A is chosen, run.",
        "- The link that it is blocked by L-1.",
        "- That its answer must agree with L-1's.",
        "- Its history and its comments.",
        "- Option B, con 1 names L-9.",
        "- Why it matters says \"vulnerability\".",
        "- Why it matters says \"not public\".",
        "To move it, when sam asked for this one to be moved: decide move L-1@1 --to team",
    ] {
        assert!(
            preview.text.lines().any(|shown| shown == line),
            "{line}\n{}",
            preview.text
        );
    }
    assert!(
        preview.text.contains(&format!("your thread ({THREAD})")),
        "{}",
        preview.text
    );
    assert!(preview.text.contains(
        "Tell sam what in it may not be public, and move it only after they confirm L-2 by name."
    ));
    // Either way it says that this is no proof.
    assert_eq!(
        preview
            .text
            .matches("This looks for words only: read the text yourself.")
            .count(),
        2
    );
    assert!(
        preview.text.ends_with(
            "To move it, once sam confirmed it: decide move L-2@1 --to team --person-said L-2=\"<what they wrote>\""
        ),
        "{}",
        preview.text
    );
    assert_eq!(rows[0]["refused"], Value::Null);
    assert_eq!(rows[1]["refused"]["code"], "invalid_input");
    assert_eq!(rows[1]["mentions"][0]["decision"], "L-9");
    assert_eq!(preview.json["sent"], false);

    // What was filed is what was shown.
    world
        .ok(&[
            "move",
            "L-2@1",
            "--to",
            "team",
            "--person-said",
            "L-2=Move L-2.",
        ])
        .await;
    let filed = decisions_core::moving::team_filing(&world.service.decisions()[0]);
    assert_eq!(filed, filing);

    // One that would be refused says why, and one that went says where to.
    let preview = world
        .ok(&["move", "L-1@7", "L-2", "--to", "team", "--preview"])
        .await;
    assert!(
        preview
            .text
            .contains("It would be refused now: The decision has changed since it was read"),
        "{}",
        preview.text
    );
    assert!(
        preview
            .text
            .contains("It was already replaced by D-1: moving it again would send nothing."),
        "{}",
        preview.text
    );
    assert_eq!(preview.json["decisions"][1]["alreadyMoved"], "D-1");
}

#[test]
fn should_see_nothing_private_in_an_ordinary_filing() {
    // A check that stops the example everyone copies would be waved through.
    let example = crate::guide::example_as_filing().unwrap();
    assert_eq!(decisions_core::moving::security_signs(&example), Vec::new());
}

#[tokio::test]
async fn should_refuse_a_list_that_cannot_be_meant_before_anything_is_sent() {
    let world = with(&[team_filing("Which host?")]).await;
    for (args, phrase) in [
        (
            vec!["L-1", "--to", "team"],
            "Give the version you read of L-1",
        ),
        (
            vec!["D-1@1", "--to", "team"],
            "is already in the team's register",
        ),
        (vec!["L-1@1", "D-1@1", "--to", "team"], "Nothing was sent"),
        (vec!["L-1@1", "L-1@1", "--to", "team"], "is named twice"),
        (
            vec!["L-1@1", "--to", "team", "--person-said", "L-2=Move L-2."],
            "is not among the decisions to move",
        ),
        (
            vec![
                "L-1@1",
                "--to",
                "team",
                "--person-said",
                "L-1=a",
                "--person-said",
                "L-1=b",
            ],
            "given twice for L-1",
        ),
    ] {
        let args: Vec<&str> = std::iter::once("move").chain(args).collect();
        let failure = world.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{args:?}");
        assert!(failure.message.contains(phrase), "{}", failure.message);
    }
    // There is no way to say "all", no filter, no default place to move to
    // and none but the team's register.
    for args in [
        vec!["--to", "team"],
        vec!["all", "--to", "team"],
        vec!["--all", "--to", "team"],
        vec!["--mine", "--to", "team"],
        vec!["L-1@1"],
        vec!["L-1@0", "--to", "team"],
        vec!["L-1@x", "--to", "team"],
        vec!["L-1@1", "--to", "local"],
        vec!["L-1@1", "--to", "team", "--person-said", "Move L-1."],
    ] {
        let line = ["decide", "move"].into_iter().chain(args.iter().copied());
        assert!(Cli::try_parse_from(line).is_err(), "{args:?}");
    }
    // One that is not there.
    for preview in [false, true] {
        let mut args = vec!["move", "L-99@1", "--to", "team"];
        if preview {
            args.push("--preview");
        }
        let failure = world.run(&args).await.unwrap_err();
        assert_eq!(failure.api.unwrap().code, ErrorCode::NotFound);
    }
    assert!(world.service.decisions().is_empty());
    assert_eq!(status_of(&world, "L-1").await, Status::NeedsYou);
}

#[tokio::test]
async fn should_move_one_as_restricted_when_the_person_said_so() {
    let world = with(&[finding(), team_filing("Which host?")]).await;
    let preview = world
        .ok(&["move", "L-1", "--to", "restricted", "--preview"])
        .await;
    for said in [
        "L-1, version 1. DCG team members, its decider and whoever filed it could read all of this",
        "A restricted decision may hold such a thing.",
        "decide move L-1@1 --to restricted",
    ] {
        assert!(preview.text.contains(said), "{said}: {}", preview.text);
    }
    assert_eq!(preview.json["to"], "restricted");
    assert_eq!(preview.json["decisions"][0]["refused"], Value::Null);
    assert_eq!(
        preview.json["decisions"][0]["filing"]["visibility"],
        "restricted"
    );
    assert!(world.service.seen().is_empty());

    // It needs none of the person's own words, as it would for the team.
    let moved = world.ok(&["move", "L-1@1", "--to", "restricted"]).await;
    let row = &moved.json["decisions"][0];
    assert_eq!(row["id"], "S-1");
    assert_eq!(row["markedAsAgent"], true);
    assert_eq!(row["otherReaders"], false);
    assert!(
        moved.text.contains(
            "it is S-1 now. Only DCG team members, its decider and whoever filed it can read it."
        ),
        "{}",
        moved.text
    );
    assert!(!moved.text.contains("Warning"), "{}", moved.text);

    // Asked for the whole team after that, it stays as it is and says so.
    world.service.forget_seen();
    let again = world
        .ok(&[
            "move",
            "L-1@1",
            "--to",
            "team",
            "--person-said",
            "L-1=Move L-1.",
        ])
        .await;
    let row = &again.json["decisions"][0];
    assert_eq!(row["result"], "alreadyMoved");
    assert_eq!(row["otherReaders"], true);
    assert!(
        again
            .text
            .contains("Warning: you asked for --to team, and it is there as S-1"),
        "{}",
        again.text
    );
    let read = world.ok(&["read", "S-1"]).await;
    assert_eq!(
        read.json["decision"]["decision"]["visibility"],
        "restricted"
    );

    // Over MCP too.
    let by_tool = mcp::call_tool(
        &world.app,
        "decisions_move",
        json!({"to": "restricted", "decisions": [{"id": "L-2", "version": 1}]}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(by_tool.json["decisions"][0]["id"], "S-2");
}

#[tokio::test]
async fn should_do_the_same_through_mcp() {
    let world = with(&[team_filing("Which host?"), finding()]).await;
    let call = |name: &'static str, arguments: Value| {
        let app = &world.app;
        async move { mcp::call_tool(app, name, arguments).await.unwrap() }
    };
    for tool in ["decisions_move", "decisions_move_preview"] {
        for arguments in [
            json!({}),
            json!({"to": "team"}),
            json!({"to": "team", "decisions": []}),
            json!({"decisions": [{"id": "L-1", "version": 1}]}),
            json!({"to": "local", "decisions": [{"id": "L-1", "version": 1}]}),
            json!({"to": "team", "decisions": [["L-1", 1, null]]}),
            json!({"to": "team", "decisions": [{"id": "L-1", "version": 1, "force": true}]}),
            json!({"to": "team", "decisions": "all"}),
            json!(["team", [{"id": "L-1", "version": 1}]]),
        ] {
            let failure = call(tool, arguments.clone()).await.unwrap_err();
            assert_eq!(failure.exit, Exit::BadInput, "{tool}: {arguments}");
        }
    }
    let unread = json!({"to": "team", "decisions": [{"id": "L-1"}]});
    let failure = call("decisions_move", unread.clone()).await.unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    let preview = call("decisions_move_preview", unread).await.unwrap();
    assert_eq!(preview.json["decisions"][0]["version"], 1);
    assert!(
        world.service.seen().is_empty(),
        "{:?}",
        world.service.seen()
    );
    let by_command = world
        .ok(&["move", "L-1", "--to", "team", "--preview"])
        .await;
    assert_eq!(preview, by_command);

    // One of two: the tool's answer says which, beside the failure.
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "decisions_move", "arguments": {
            "to": "team",
            "decisions": [{"id": "L-1", "version": 1}, {"id": "L-2", "version": 1}],
        }},
    });
    let answer = mcp::handle(&world.app, &request.to_string()).await.unwrap();
    let result = &answer["result"];
    assert_eq!(result["isError"], true);
    let said = result["content"][0]["text"].as_str().unwrap();
    assert!(said.starts_with("Moved 1 of 2 decisions"), "{said}");
    assert!(said.contains("\nerror: 1 of 2 decisions are not"), "{said}");
    assert_eq!(result["structuredContent"]["moved"], 1);
    assert_eq!(
        result["structuredContent"]["error"]["code"],
        "invalid_input"
    );

    let moved = call(
        "decisions_move",
        json!({"to": "team", "decisions": [
            {"id": "L-2", "version": 1, "personSaid": "Go ahead with L-2."},
        ]}),
    )
    .await
    .unwrap();
    assert_eq!(moved.json["decisions"][0]["id"], "D-2");
}

#[tokio::test]
async fn should_check_whose_token_it_is_before_moving() {
    for (owner, kind, phrase) in [
        (
            "sam",
            DeviceKind::Person,
            "moving it would not be marked as an agent's",
        ),
        (
            "ana",
            DeviceKind::Agent,
            "belongs to ana, and this tool is set up for sam",
        ),
    ] {
        let mut world = with(&[team_filing("Which host?")]).await;
        let token = world.service.token(owner, "other", kind);
        world.app = App::new(
            world.dir.clone(),
            Env {
                token: Some(token.expose().to_owned()),
                ..Env::default()
            },
            super::connector(&world.service),
            super::stdin_of(&world.stdin),
        );
        let failure = world
            .run(&["move", "L-1@1", "--to", "team"])
            .await
            .unwrap_err();
        assert_eq!(failure.exit, Exit::NotSetUp);
        assert!(failure.message.contains(phrase), "{}", failure.message);
        assert_eq!(world.service.calls(), ["whoAmI"]);
        assert!(world.service.decisions().is_empty());
    }
    // Set up for this computer only, it can still show a preview.
    let alone = empty_world(Env::default());
    alone.ok(&["setup", "--login", "sam"]).await;
    alone.file(&["--local"], &team_filing("Which host?")).await;
    alone
        .ok(&["move", "L-1", "--to", "team", "--preview"])
        .await;
    let failure = alone
        .run(&["move", "L-1@1", "--to", "team"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
}

#[tokio::test]
async fn should_warn_when_the_register_left_no_mark_or_the_two_differ() {
    let world = with(&[team_filing("Which host?")]).await;
    world.ok(&["move", "L-1@1", "--to", "team"]).await;
    let hub = world.app.hub().await.unwrap();
    let mut view = hub.read(&DecisionId::service(1)).await.unwrap().decision;
    // As a service from before agents could move one answers.
    view.decision.moved_by_agent = None;
    let output = crate::moving::receipt(
        "sam",
        &DecisionId::local(1),
        &MovedToTeam {
            id: view.decision.id.clone(),
            decision: Some(view),
            already_moved: false,
            text_differs: true,
            stays_behind: Vec::new(),
        },
    );
    assert_eq!(output.json["decisions"][0]["markedAsAgent"], false);
    for warning in [
        "Warning: the team's register did not mark it as moved by an agent.",
        "Warning: an earlier try filed D-1, and L-1 or D-1 was edited since.",
    ] {
        assert!(output.text.contains(warning), "{}", output.text);
    }
}
