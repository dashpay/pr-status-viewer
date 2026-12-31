//! Tests of the tool: every command against a hub with the real service
//! run in process and a local register in a temporary folder.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use clap::Parser;
use decisions_client::fixtures::{asking, filing_for, kept_local};
use decisions_client::testing::{TEST_ADDRESS, TestService};
use decisions_client::{DataDir, HubError, ServiceClient, Settings};
use decisions_core::agent::{AgentAccess, agent_access};
use decisions_core::api::{ApiError, DeviceKind, ErrorCode};
use decisions_core::decision::Visibility;
use decisions_core::filing::NewDecision;
use decisions_core::ids::DecisionId;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::app::{App, Connector, Env, Outcome, Stdin};
use crate::cli::Cli;
use crate::mcp;
use crate::output::{Exit, Output};
use crate::reach::{ANSWERING_WORDS, REACHES};
use crate::{present, usage_failure};

mod answering;
mod closing;
mod moving;
mod records;

const THREAD: &str = "thr_agent-1";

/// The tool for `sam`, set up or not, with the service in process.
struct World {
    service: TestService,
    _folder: tempfile::TempDir,
    dir: DataDir,
    app: App,
    stdin: Arc<Mutex<String>>,
    token: String,
}

fn connector(service: &TestService) -> Connector {
    let transport = service.transport();
    Arc::new(move |address, token| ServiceClient::with_transport(address, token, transport.clone()))
}

fn stdin_of(held: &Arc<Mutex<String>>) -> Stdin {
    let held = held.clone();
    Arc::new(move || Ok(held.lock().unwrap().clone()))
}

/// A folder with nothing in it, and a service that knows `sam` and `ana`.
fn empty_world(env: Env) -> World {
    let service = TestService::new(&["sam", "ana"]);
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::in_config(folder.path());
    let stdin = Arc::new(Mutex::new(String::new()));
    let token = service
        .token("sam", "decide on Sam's Mac", DeviceKind::Agent)
        .expose()
        .to_owned();
    let app = App::new(dir.clone(), env, connector(&service), stdin_of(&stdin));
    World {
        service,
        _folder: folder,
        dir,
        app,
        stdin,
        token,
    }
}

/// The tool as `decide setup` leaves it, running in a T3 Code thread.
fn world() -> World {
    let world = empty_world(Env {
        url: None,
        token: None,
        thread: Some(THREAD.to_owned()),
    });
    world
        .dir
        .write_settings(&Settings {
            address: Some(TEST_ADDRESS.to_owned()),
            login: Some("sam".parse().unwrap()),
        })
        .unwrap();
    world
        .dir
        .write_token(&decisions_core::api::DeviceToken::new(world.token.clone()))
        .unwrap();
    world
}

impl World {
    fn say(&self, text: &str) {
        *self.stdin.lock().unwrap() = text.to_owned();
    }

    /// Runs one command line, with `input` on standard input.
    async fn run_with(&self, args: &[&str], input: &str) -> Outcome {
        self.say(input);
        let cli = Cli::try_parse_from(std::iter::once("decide").chain(args.iter().copied()))
            .unwrap_or_else(|error| panic!("{args:?}: {error}"));
        self.app.run(cli).await
    }

    async fn run(&self, args: &[&str]) -> Outcome {
        self.run_with(args, "").await
    }

    async fn ok(&self, args: &[&str]) -> Output {
        self.run(args)
            .await
            .unwrap_or_else(|failure| panic!("{args:?}: {failure:?}"))
    }

    /// Files `filing` with these flags, read from standard input.
    async fn file(&self, flags: &[&str], filing: &NewDecision) -> Output {
        let mut args = vec!["file"];
        args.extend(flags);
        self.run_with(&args, &serde_json::to_string(filing).unwrap())
            .await
            .unwrap_or_else(|failure| panic!("{flags:?}: {failure:?}"))
    }

    /// Writes `content` to a file in the folder and answers with its path.
    fn write(&self, name: &str, content: &str) -> String {
        let path = self.dir.dir().join(name);
        std::fs::create_dir_all(self.dir.dir()).unwrap();
        std::fs::write(&path, content).unwrap();
        path.display().to_string()
    }
}

fn team_filing(question: &str) -> NewDecision {
    asking(filing_for("sam"), question)
}

/// A filing as JSON with nothing said about who may see it.
fn silent(question: &str) -> String {
    let mut value = serde_json::to_value(team_filing(question)).unwrap();
    value.as_object_mut().unwrap().remove("visibility");
    value.to_string()
}

// ----------------------------------------------------------------------
// Filing.

#[tokio::test]
async fn should_file_a_restricted_one_when_nobody_says_otherwise() {
    let world = world();
    // The JSON does not say, and no flag was given: restricted.
    let filed = world
        .run_with(&["file"], &silent("Should the finding be fixed first?"))
        .await
        .unwrap();
    assert_eq!(filed.json["id"], "S-1");
    assert_eq!(filed.json["visibility"], "restricted");
    assert!(
        filed.text.starts_with(
            "Filed S-1 in the team's register, restricted: only DCG team members, its decider and you can read it."
        ),
        "{}",
        filed.text
    );
    assert!(
        world
            .ok(&["read", "S-1"])
            .await
            .text
            .contains("Kept in the team's register, restricted:")
    );
    // It is in the lists too, marked as what it is.
    let listed = world.ok(&["list", "--mine"]).await;
    assert!(listed.text.contains("[restricted]"), "{}", listed.text);

    // The flag says it as well, whatever the JSON says.
    let said = world
        .file(&["--restricted"], &team_filing("Which signer?"))
        .await;
    assert_eq!(said.json["id"], "S-2");

    // The JSON's own word is used when no flag is given.
    let team = world.file(&[], &team_filing("Which host?")).await;
    assert_eq!(team.json["id"], "D-3");
    assert_eq!(team.json["visibility"], "team");
    assert!(
        team.text.starts_with("Filed D-3 in the team's register."),
        "{}",
        team.text
    );
    let kept = world
        .file(&[], &kept_local(team_filing("Which region?")))
        .await;
    assert_eq!(kept.json["id"], "L-1");

    // A flag wins over the JSON, either way.
    let forced_home = world.file(&["--local"], &team_filing("Which cache?")).await;
    assert_eq!(forced_home.json["id"], "L-2");
    assert!(
        forced_home
            .text
            .starts_with("Filed L-2 on this computer only (local)."),
        "{}",
        forced_home.text
    );
    let forced_out = world
        .file(&["--team"], &kept_local(team_filing("Which queue?")))
        .await;
    assert_eq!(forced_out.json["id"], "D-4");
    // Not a word of a local one reached the service.
    let held = world.service.decisions();
    assert_eq!(held.len(), 4);
    assert!(held.iter().all(|d| d.visibility != Visibility::Local));
    assert!(
        !serde_json::to_string(&held)
            .unwrap()
            .contains("Which cache?")
    );
}

#[tokio::test]
async fn should_say_what_to_put_in_the_last_message() {
    let world = world();
    let filed = world.file(&["--team"], &team_filing("Which host?")).await;
    let lines: Vec<&str> = filed.text.lines().collect();
    assert_eq!(
        lines,
        vec![
            "Filed D-1 in the team's register. Status: Needs you.",
            "Decider: sam.",
            "Put this line in your last message, then end your turn:",
            "Decision D-1: Which host?",
        ]
    );
    assert_eq!(filed.json["link"], "Decision D-1: Which host?");
    assert_eq!(filed.json["filed"], true);
    assert_eq!(filed.json["queued"], false);
    assert_eq!(filed.json["status"], "needsYou");
    assert_eq!(filed.json["alreadyExisted"], false);
    assert_eq!(filed.json["decision"]["decision"]["id"], "D-1");

    // The filer is the person, and the thread the tool runs in.
    let held = &world.service.decisions()[0];
    assert_eq!(held.filed_by.login.as_str(), "sam");
    assert_eq!(held.filed_by.thread.as_ref().unwrap().as_str(), THREAD);
}

#[tokio::test]
async fn should_file_once_however_often_the_same_question_is_filed() {
    let world = world();
    let first = world.file(&["--team"], &team_filing("Which host?")).await;
    let key = first.json["key"].as_str().unwrap().to_owned();
    assert!(key.starts_with("decide:"), "{key}");
    // The agent tries again, with the question wrapped differently.
    let again = world
        .file(&["--team"], &team_filing("  Which   host? "))
        .await;
    assert_eq!(again.json["id"], "D-1");
    assert_eq!(again.json["alreadyExisted"], true);
    assert_eq!(again.json["key"], key.as_str());
    assert!(
        again.text.starts_with("Already filed as D-1"),
        "{}",
        again.text
    );
    assert_eq!(world.service.decisions().len(), 1);
    // The same holds on this computer.
    let local = world.file(&["--local"], &team_filing("Which host?")).await;
    let local_again = world.file(&["--local"], &team_filing("Which host?")).await;
    assert_eq!(local.json["id"], "L-1");
    assert_eq!(local_again.json["id"], "L-1");
    assert_eq!(local_again.json["alreadyExisted"], true);

    // Another question is another decision, and so is a key of one's own.
    let other = world.file(&["--team"], &team_filing("Which region?")).await;
    assert_eq!(other.json["id"], "D-2");
    let own = world
        .file(
            &["--team", "--key", "my-own-key-1"],
            &team_filing("Which host?"),
        )
        .await;
    assert_eq!(own.json["id"], "D-3");
    assert_eq!(own.json["key"], "my-own-key-1");
}

#[tokio::test]
async fn should_name_the_person_as_decider_when_the_filing_names_nobody() {
    let world = world();
    let mut value = serde_json::to_value(team_filing("Which host?")).unwrap();
    value.as_object_mut().unwrap().remove("decider");
    let filed = world
        .run_with(&["file", "--team"], &value.to_string())
        .await
        .unwrap();
    assert!(filed.text.contains("Decider: sam."), "{}", filed.text);
    // A decider the filing names is kept.
    let anas = world
        .file(&["--team"], &asking(filing_for("ana"), "Which runner?"))
        .await;
    assert!(anas.text.contains("Decider: ana."), "{}", anas.text);
}

#[tokio::test]
async fn should_queue_a_restricted_filing_and_send_it_as_one() {
    let world = world();
    world.service.set_reachable(false);
    let queued = world
        .run_with(&["file"], &silent("Should the finding be fixed first?"))
        .await
        .unwrap();
    assert_eq!(queued.json["queued"], true);
    assert_eq!(queued.json["visibility"], "restricted");
    world.service.set_reachable(true);
    world.ok(&["flush"]).await;
    let held = world.service.decisions();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].id.as_str(), "S-1");
    assert_eq!(held[0].visibility, Visibility::Restricted);
}

#[tokio::test]
async fn should_queue_a_team_filing_when_the_service_cannot_be_reached() {
    let world = world();
    world.service.set_reachable(false);
    let queued = world.file(&["--team"], &team_filing("Which host?")).await;
    assert_eq!(queued.json["filed"], false);
    assert_eq!(queued.json["queued"], true);
    assert_eq!(queued.json["id"], Value::Null);
    let key = queued.json["key"].as_str().unwrap();
    assert!(
        queued
            .text
            .starts_with("Queued. The decisions service could not be reached")
    );
    assert!(
        queued.text.contains(&format!("Key: {key}")),
        "{}",
        queued.text
    );
    assert!(
        queued
            .text
            .ends_with(&format!("Decision (queued, key {key}): Which host?")),
        "{}",
        queued.text
    );
    // A draft waits the same way.
    let draft = world
        .run_with(
            &[
                "draft",
                "--thread",
                "thr_swept",
                "--quote",
                "Which host, then?",
                "--team",
            ],
            &serde_json::to_string(&team_filing("Which host for the draft?")).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(draft.json["queued"], true);

    let status = world.ok(&["status"]).await;
    assert_eq!(status.json["outboxWaiting"], 2);
    assert_eq!(status.json["state"], "unreachable");
    // A flush while it is still away sends nothing and loses nothing.
    let stuck = world.ok(&["flush"]).await;
    assert_eq!(stuck.json["waiting"], 2);
    assert!(stuck.text.contains("2 still waiting."), "{}", stuck.text);
    assert!(stuck.text.contains("Stopped:"), "{}", stuck.text);

    world.service.set_reachable(true);
    let flushed = world.ok(&["flush"]).await;
    assert_eq!(flushed.json["waiting"], 0);
    assert_eq!(flushed.json["sent"].as_array().unwrap().len(), 2);
    assert!(
        flushed
            .text
            .contains(&format!("Sent the decision filed under {key}: it is D-1.")),
        "{}",
        flushed.text
    );
    assert_eq!(world.service.decisions().len(), 1);
    // Filing it again now gives the decision the outbox filed.
    let again = world.file(&["--team"], &team_filing("Which host?")).await;
    assert_eq!(again.json["id"], "D-1");
    assert_eq!(again.json["alreadyExisted"], true);
}

#[tokio::test]
async fn should_show_what_the_service_refused_from_the_outbox() {
    let world = world();
    world.service.set_reachable(false);
    world
        .file(
            &["--team"],
            &asking(filing_for("nobody-here"), "Who decides this?"),
        )
        .await;
    world.service.set_reachable(true);
    let flushed = world.ok(&["flush"]).await;
    assert_eq!(flushed.json["refused"].as_array().unwrap().len(), 1);
    assert_eq!(flushed.json["kept"].as_array().unwrap().len(), 1);
    assert!(
        flushed
            .text
            .contains("Refused by the service: \"Who decides this?\""),
        "{}",
        flushed.text
    );
    assert!(flushed.text.contains("nobody-here"), "{}", flushed.text);
    // It stays on show until someone has dealt with it.
    let later = world.ok(&["flush"]).await;
    assert_eq!(later.json["kept"].as_array().unwrap().len(), 1);
    assert!(
        later.text.contains("1 refused filing(s) are kept."),
        "{}",
        later.text
    );
    assert_eq!(world.ok(&["status"]).await.json["outboxRefused"], 1);
}

// ----------------------------------------------------------------------
// Finding, reading, listing.

#[tokio::test]
async fn should_find_in_both_stores_before_filing() {
    let world = world();
    world
        .file(&["--team"], &team_filing("Which cache should the SDK use?"))
        .await;
    world
        .file(
            &["--local"],
            &team_filing("Should the cache finding be disclosed?"),
        )
        .await;
    world.file(&["--team"], &team_filing("Which region?")).await;

    let found = world.ok(&["find", "cache"]).await;
    let ids: Vec<&str> = found.json["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|view| view["decision"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["D-1", "L-1"]);
    assert_eq!(found.json["teamMissing"], Value::Null);
    let lines: Vec<&str> = found.text.lines().collect();
    assert_eq!(
        lines[0],
        "D-1  Needs you  Low  Which cache should the SDK use?  (decider sam)"
    );
    assert_eq!(
        lines[1],
        "L-1  Needs you  Low  Should the cache finding be disclosed?  (decider sam)  [only on this computer]"
    );
    assert!(lines[2].contains("--include-closed"), "{}", found.text);

    let project = world
        .ok(&[
            "find",
            "cache",
            "--project",
            "dashpay/other",
            "--include-closed",
        ])
        .await;
    assert_eq!(project.text, "No decision like this was found.");

    // With the service away the search says what it could not look at.
    world.service.set_reachable(false);
    let partial = world.ok(&["find", "cache"]).await;
    assert_eq!(partial.json["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(partial.json["teamMissing"]["state"], "unreachable");
    assert!(
        partial
            .text
            .contains("Note: only decisions on this computer are shown."),
        "{}",
        partial.text
    );
}

#[tokio::test]
async fn should_read_and_list_decisions() {
    let world = world();
    let mut filing = team_filing("Which host?");
    filing.links = vec![decisions_core::link::NewLink::blocks(
        decisions_core::link::LinkTarget::pull_request("dashpay/platform".parse().unwrap(), 7044),
    )];
    world.file(&["--team"], &filing).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    world
        .file(&["--team"], &asking(filing_for("ana"), "Which runner?"))
        .await;

    let read = world.ok(&["read", "D-1"]).await;
    assert_eq!(read.json["decision"]["decision"]["question"], "Which host?");
    let text = &read.text;
    for expected in [
        "Decision D-1: Which host?",
        "Status: Needs you. Importance: Medium. Decider: sam. Filed by sam (thread thr_agent-1).",
        "Kept in the team's register.",
        "About: dashpay/platform.",
        "Frees: 1 pull request",
        "Options:",
        "  A. Option A (small effort, can be undone)",
        "     For: Pro of A.",
        "     Against: Con of A.",
        "The author's pick: A. A is the least to operate.",
        "  1. blocks pull request dashpay/platform#7044",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    let local = world.ok(&["read", "L-1"]).await;
    assert!(
        local.text.contains("Kept on this computer only (local)."),
        "{}",
        local.text
    );

    let all = world.ok(&["list"]).await;
    let ids = |output: &Output| -> Vec<String> {
        output.json["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|view| view["decision"]["id"].as_str().unwrap().to_owned())
            .collect()
    };
    // The team's first, the one that holds up a pull request before the
    // other; the local one last.
    assert_eq!(ids(&all), vec!["D-1", "D-2", "L-1"]);
    assert_eq!(
        ids(&world.ok(&["list", "--mine"]).await),
        vec!["D-1", "L-1"]
    );
    assert_eq!(
        ids(&world.ok(&["list", "--decider", "ana"]).await),
        vec!["D-2"]
    );
    assert_eq!(
        world.ok(&["list", "--status", "done"]).await.text,
        "No decisions match."
    );
    let paged = world.ok(&["list", "--limit", "2"]).await;
    assert_eq!(ids(&paged), vec!["D-1", "D-2"]);
    let cursor = paged.json["nextCursor"].as_str().unwrap().to_owned();
    assert!(
        paged
            .text
            .contains("There are more. Next page: --cursor m1.")
    );
    assert_eq!(
        ids(&world
            .ok(&["list", "--limit", "2", "--cursor", &cursor])
            .await),
        vec!["L-1"]
    );

    // Both of sam's wait for sam as filed, graded or not.
    let mine = world.ok(&["list", "--needs-me"]).await;
    assert_eq!(ids(&mine), vec!["D-1", "L-1"]);
    assert!(
        mine.text.starts_with("D-1  Needs you  Medium  Which host?"),
        "{}",
        mine.text
    );
    world
        .service
        .grade(&DecisionId::service(1), "sam", chrono::Utc::now());
    let graded = world.ok(&["list", "--needs-me"]).await;
    assert_eq!(ids(&graded), vec!["D-1", "L-1"]);
}

// ----------------------------------------------------------------------
// Describing.

#[tokio::test]
async fn should_update_fields_and_pass_a_refusal_through() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    for id in ["D-1", "L-1"] {
        let changes = world.write(
            "changes.json",
            r#"[{"field": "question", "value": "Which host should it run on?"}, {"field": "area", "value": "deploy"}]"#,
        );
        let updated = world.ok(&["update", id, "--file", &changes]).await;
        assert_eq!(
            updated.json["decision"]["decision"]["question"],
            "Which host should it run on?"
        );
        assert!(
            updated.text.starts_with("Changed the question, the area."),
            "{}",
            updated.text
        );

        // The decider and the importance are a person's: the register
        // refuses, and the refusal comes back as it was given.
        for refused in [
            r#"[{"field": "decider", "value": "ana"}]"#,
            r#"[{"field": "level", "value": "critical"}]"#,
        ] {
            let failure = world.run_with(&["update", id], refused).await.unwrap_err();
            assert_eq!(failure.exit, Exit::Refused, "{id}");
            let api = failure.api.as_ref().unwrap();
            assert_eq!(api.code, ErrorCode::NotAllowed);
            assert!(api.message.starts_with("An agent's token cannot change"));
            assert_eq!(failure.json()["error"]["code"], "not_allowed");
        }
    }
    // What is not a list of changes is bad input, not a refusal.
    for bad in ["", "{}", "[{\"field\": \"colour\", \"value\": 1}]", "[]"] {
        let failure = world.run_with(&["update", "D-1"], bad).await.unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{bad:?}");
    }
}

#[tokio::test]
async fn should_take_and_show_how_much_thought_grading_needs() {
    let world = world();
    // Nothing said: `full`, and the text says nothing about it.
    world.file(&["--team"], &team_filing("Which host?")).await;
    let plain = world.ok(&["read", "D-1"]).await;
    assert_eq!(plain.json["decision"]["decision"]["gradingDepth"], "full");
    assert!(!plain.text.contains("Grading:"), "{}", plain.text);

    // As an agent writes it in a filing.
    let mut filing = serde_json::to_value(team_filing("Which region?")).unwrap();
    filing["gradingDepth"] = serde_json::json!("simple");
    world
        .run_with(&["file", "--team"], &filing.to_string())
        .await
        .unwrap();
    let read = world.ok(&["read", "D-2"]).await;
    assert_eq!(read.json["decision"]["decision"]["gradingDepth"], "simple");
    assert!(read.text.contains("Grading: simple."), "{}", read.text);

    // It is a plain field: the tool may change it afterwards.
    let updated = world
        .run_with(
            &["update", "D-2"],
            r#"[{"field": "gradingDepth", "value": "trivial"}]"#,
        )
        .await
        .unwrap();
    assert_eq!(
        updated.json["decision"]["decision"]["gradingDepth"],
        "trivial"
    );
    assert!(
        updated
            .text
            .starts_with("Changed how much thought grading needs."),
        "{}",
        updated.text
    );
    // A word that is not one of the three is bad input.
    let failure = world
        .run_with(
            &["update", "D-2"],
            r#"[{"field": "gradingDepth", "value": "none"}]"#,
        )
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
}

#[tokio::test]
async fn should_try_an_edit_once_more_when_the_decision_changed_meanwhile() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    let hub = world.app.hub().await.unwrap();
    let id = DecisionId::service(1);
    let version = hub.read(&id).await.unwrap().decision.decision.version;
    let tried = Mutex::new(Vec::new());
    let conflict = |current: u64| {
        HubError::Api(ApiError {
            current_version: Some(current),
            ..ApiError::new(ErrorCode::VersionConflict, "The decision has changed.")
        })
    };
    // Somebody else changed it first: the second try uses the version the
    // refusal names.
    let done = world
        .app
        .edit(&hub, &id, |expected| {
            tried.lock().unwrap().push(expected);
            let first = tried.lock().unwrap().len() == 1;
            async move {
                if first {
                    Err(conflict(expected + 4))
                } else {
                    Ok(expected)
                }
            }
        })
        .await
        .unwrap();
    assert_eq!(done, version + 4);
    assert_eq!(*tried.lock().unwrap(), vec![version, version + 4]);
    // A second conflict is given up on: once more, not for ever.
    tried.lock().unwrap().clear();
    let error = world
        .app
        .edit(&hub, &id, |expected| {
            tried.lock().unwrap().push(expected);
            async move { Err::<u64, _>(conflict(expected + 1)) }
        })
        .await
        .unwrap_err();
    assert!(matches!(error, HubError::Api(error) if error.code == ErrorCode::VersionConflict));
    assert_eq!(tried.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn should_add_edit_and_remove_options() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    for id in ["D-1", "L-1"] {
        let added = world
            .ok(&[
                "option",
                "add",
                id,
                "C",
                "--title",
                "Decide later",
                "--means",
                "Nothing changes for now.",
                "--next",
                "It comes back after the release.",
                "--effort",
                "none",
                "--pro",
                "No risk now.",
                "--con",
                "The pull request waits.",
                "--can-be-undone",
            ])
            .await;
        assert!(added.text.starts_with("Added option C."), "{}", added.text);
        let options = added.json["decision"]["decision"]["options"]
            .as_array()
            .unwrap();
        assert_eq!(options.len(), 3);
        assert_eq!(options[2]["title"], "Decide later");
        assert_eq!(options[2]["effort"], "none");

        // The flags change what they name and keep the rest.
        let edited = world
            .ok(&[
                "option",
                "edit",
                id,
                "C",
                "--title",
                "Wait for the release",
                "--con",
                "It holds a slot.",
                "--cannot-be-undone",
            ])
            .await;
        let option = &edited.json["decision"]["decision"]["options"][2];
        assert_eq!(option["title"], "Wait for the release");
        assert_eq!(option["whatItMeans"], "Nothing changes for now.");
        assert_eq!(option["cons"].as_array().unwrap().len(), 2);
        assert_eq!(option["canBeUndone"], false);

        // A whole option from a file replaces it.
        let whole = world.write(
            "option.json",
            &serde_json::to_string(&decisions_client::fixtures::option("C")).unwrap(),
        );
        let replaced = world
            .ok(&["option", "edit", id, "C", "--file", &whole])
            .await;
        assert_eq!(
            replaced.json["decision"]["decision"]["options"][2]["title"],
            "Option C"
        );
        let fresh = world.write(
            "option.json",
            &serde_json::to_string(&decisions_client::fixtures::option("D")).unwrap(),
        );
        world.ok(&["option", "add", id, "--file", &fresh]).await;

        let removed = world.ok(&["option", "remove", id, "D"]).await;
        assert_eq!(
            removed.json["decision"]["decision"]["options"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }
    // A new option says everything, or it is not added.
    let failure = world
        .run(&["option", "add", "D-1", "E", "--title", "Half an option"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert!(
        failure
            .message
            .contains("--can-be-undone or --cannot-be-undone")
    );
    let failure = world
        .run(&["option", "edit", "D-1", "A"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    let failure = world
        .run(&["option", "edit", "D-1", "Z", "--title", "No such option"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    // What the register refuses comes back as its refusal.
    let failure = world
        .run(&["option", "remove", "D-1", "Z"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
}

#[tokio::test]
async fn should_add_and_remove_links_of_every_kind() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world.file(&["--team"], &team_filing("Which region?")).await;
    let brief = world.write(
        "brief.json",
        &json!({
            "title": "Move the service to the plain server",
            "t3Project": "platform",
            "baseBranch": "v5.2-dev",
            "provider": "claudeAgent_cliproxy",
            "model": "claude-fable-5-2",
            "effort": "high",
            "prompt": "Move the service as decision D-1 says."
        })
        .to_string(),
    );
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["dashpay/platform#7044"],
            "D-1 blocks pull request dashpay/platform#7044",
        ),
        (
            vec!["https://github.com/dashpay/platform/issues/6617"],
            "D-1 blocks issue dashpay/platform#6617",
        ),
        (
            vec!["epic:dashpay/platform#7016", "--release", "--next-step"],
            "D-1 blocks epic dashpay/platform#7016",
        ),
        (
            vec![
                "thread:thr_waiting",
                "--on",
                "A=run:Go ahead.",
                "--on",
                "B=skip",
            ],
            "D-1 blocks thread thr_waiting",
        ),
        (
            vec!["decision:D-2", "--blocked-by"],
            "D-1 is blocked by decision D-2",
        ),
        (
            vec!["--work", &brief, "--on", "A=run"],
            "D-1 blocks work not started, \"Move the service to the plain server\"",
        ),
    ];
    for (index, (flags, said)) in cases.iter().enumerate() {
        let mut args = vec!["link", "add", "D-1"];
        args.extend(flags.iter().copied());
        let added = world.ok(&args).await;
        let link = (index + 1).to_string();
        assert_eq!(added.json["link"], link.as_str());
        assert!(
            added
                .text
                .starts_with(&format!("Added link {link}: {said}.")),
            "{}",
            added.text
        );
    }
    let held = &world.service.decisions()[0];
    assert_eq!(held.links.len(), 6);
    assert!(matches!(
        held.links[2].target,
        decisions_core::link::LinkTarget::Epic {
            release: true,
            next_step: true,
            ..
        }
    ));
    assert_eq!(held.links[3].on_choice.len(), 2);
    assert_eq!(
        held.links[4].direction,
        decisions_core::link::Direction::BlockedBy
    );

    let removed = world.ok(&["link", "remove", "D-1", "2"]).await;
    assert!(
        removed.text.starts_with("Removed link 2."),
        "{}",
        removed.text
    );
    assert_eq!(world.service.decisions()[0].links.len(), 5);

    // A link the tool cannot read is bad input; one the register refuses
    // is a refusal.
    let failure = world
        .run(&["link", "add", "D-1", "widget:x"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    let failure = world
        .run(&[
            "link",
            "add",
            "D-1",
            "dashpay/platform#7",
            "--on",
            "A=maybe",
        ])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    let failure = world
        .run(&["link", "add", "D-1", "dashpay/platform#7", "--on", "Z=run"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    let failure = world
        .run(&["link", "remove", "D-1", "99"])
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::Refused);
    // A local decision takes links too.
    world.file(&["--local"], &team_filing("Which cache?")).await;
    world
        .ok(&["link", "add", "L-1", "thread:thr_waiting"])
        .await;
}

#[tokio::test]
async fn should_comment_draft_and_ask_for_a_regrade() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    for id in ["D-1", "L-1"] {
        let comment = world.ok(&["comment", id, "Measured:", "40", "ms."]).await;
        assert_eq!(comment.text, format!("Commented on {id}."));
        assert_eq!(comment.json["event"]["detail"]["text"], "Measured: 40 ms.");
        assert_eq!(comment.json["event"]["kind"], "commented");
        assert!(comment.json["event"]["detail"].get("kind").is_none());
        // A reply to the decider's question, read from standard input so
        // that quotes, backticks and new lines arrive as written.
        let written = "Two callers:\n`wallet::send` and \"sdk::broadcast\".";
        let reply = world
            .run_with(&["comment", id, "--reply", "-"], written)
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
        assert_eq!(reply.text, format!("Replied on {id}."));
        assert_eq!(reply.json["event"]["detail"]["text"], written);
        assert_eq!(reply.json["event"]["detail"]["kind"], "reply");
    }
    // The first grading of a decision is asked for like any other.
    let first = world.ok(&["regrade", "L-1"]).await;
    assert_eq!(
        first.text,
        "Asked for a grading of L-1. It runs on a computer of sam that carries out decisions. It stays with its decider meanwhile. Status: Needs you."
    );
    world
        .service
        .grade(&DecisionId::service(1), "sam", chrono::Utc::now());
    let regrade = world
        .ok(&[
            "regrade",
            "D-1",
            "--reason",
            "The pull request has new commits.",
        ])
        .await;
    assert_eq!(
        regrade.text,
        "Asked for D-1 to be graded again. It runs on a computer of sam that carries out decisions. It stays with its decider meanwhile. Status: Needs you."
    );
    assert_eq!(
        regrade.json["decision"]["decision"]["status"]["state"],
        "needsYou"
    );
    assert!(regrade.json["job"]["id"].is_string());
    // The job is for the computers of whoever asked: this tool's person.
    assert_eq!(regrade.json["job"]["runBy"], "sam");

    // Both wait for a computer of sam's, and the list says so, oldest
    // first, with how to cancel one.
    let waiting = world.ok(&["gradings"]).await;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    assert_eq!(
        waiting.text,
        format!(
            "D-1  waiting since {today} (standard grader, xhigh effort)\nL-1  waiting since {today} (standard grader, xhigh effort)\nA waiting one runs on a computer of yours with \"Run the gradings asked for on this computer\" on. Cancel one with: decide cancel-grading <id>"
        )
    );
    assert_eq!(waiting.json["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(waiting.json["jobs"][0]["decision"], "D-1");
    assert_eq!(waiting.json["jobs"][0]["state"]["state"], "queued");

    // A grading that waits can be cancelled, in either register, and then
    // there is none left to cancel.
    for id in ["D-1", "L-1"] {
        let cancelled = world
            .ok(&["cancel-grading", id, "--reason", "Asked by mistake."])
            .await;
        assert_eq!(
            cancelled.text,
            format!(
                "Cancelled the grading of {id} that was waiting. No computer will take it. Status: Needs you."
            )
        );
        assert_eq!(
            cancelled.json["decision"]["decision"]["status"]["state"],
            "needsYou"
        );
        let again = world.run(&["cancel-grading", id]).await.unwrap_err();
        assert_eq!(again.exit, Exit::Refused, "{id}");
        let api = again.api.as_ref().unwrap();
        assert_eq!(api.code, ErrorCode::InvalidTransition);
        assert_eq!(
            api.message,
            format!("No grading of {id} is waiting, so there is none to cancel.")
        );
    }
    let none = world.ok(&["gradings"]).await;
    assert_eq!(none.text, "No grading waits for a computer of sam.");
    assert_eq!(none.json["jobs"], serde_json::json!([]));

    // A draft may be incomplete: a person completes it before confirming.
    let draft = world
        .run_with(
            &[
                "draft",
                "--thread",
                "thr_swept",
                "--quote",
                "Should we ship it as it is?",
            ],
            r#"{"question": "Should the SDK ship without the retry?"}"#,
        )
        .await
        .unwrap();
    // Nothing said about who may see it: restricted. An inbox is its
    // owner's alone, so nobody else sees the draft at all.
    assert_eq!(draft.json["id"], "i_1");
    assert_eq!(draft.json["visibility"], "restricted");
    assert!(
        draft
            .text
            .starts_with("Draft i_1 is in the inbox of the team's register, for sam"),
        "{}",
        draft.text
    );
    let team = world
        .run_with(
            &[
                "draft",
                "--thread",
                "thr_swept",
                "--quote",
                "Should we ship it as it is?",
                "--team",
            ],
            r#"{"question": "Should the SDK ship without the retry?"}"#,
        )
        .await
        .unwrap();
    assert_eq!(team.json["id"], "i_1");
    // The sweep runs again over the same message: the same draft.
    let again = world
        .run_with(
            &[
                "draft",
                "--thread",
                "thr_swept",
                "--quote",
                "Should we ship it as it is?",
                "--team",
            ],
            r#"{"question": "Should the SDK ship without the retry?"}"#,
        )
        .await
        .unwrap();
    assert_eq!(again.json["id"], "i_1");
    assert_eq!(again.json["alreadyExisted"], true);
}

// ----------------------------------------------------------------------
// Exit codes, and what is printed.

#[tokio::test]
async fn should_exit_with_the_code_each_kind_of_failure_has() {
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;

    // 0: done.
    let done = present(&world.run(&["read", "D-1"]).await, false);
    assert_eq!(done.exit.code(), 0);
    assert!(done.stdout.starts_with("Decision D-1: Which host?\n"));
    assert_eq!(done.stderr, "");

    // 1: a register refused it, and the refusal is the register's own.
    for args in [
        vec!["read", "D-99"],
        vec!["read", "L-99"],
        vec!["comment", "D-99", "x"],
    ] {
        let outcome = world.run(&args).await;
        let printed = present(&outcome, false);
        assert_eq!(printed.exit.code(), 1, "{args:?}");
        assert_eq!(printed.stdout, "");
        assert!(
            printed.stderr.starts_with("error: There is no decision "),
            "{}",
            printed.stderr
        );
        assert_eq!(outcome.unwrap_err().api.unwrap().code, ErrorCode::NotFound);
    }
    let invalid = world
        .run_with(
            &["file", "--team"],
            r#"{"question": "No question mark", "whyItMatters": "x", "options": []}"#,
        )
        .await;
    let printed = present(&invalid, true);
    assert_eq!(printed.exit.code(), 1);
    let document: Value = serde_json::from_str(&printed.stdout).unwrap();
    assert_eq!(document["error"]["code"], "invalid_input");
    assert_eq!(document["error"]["exit"], 1);
    assert!(document["error"]["problems"].as_array().unwrap().len() >= 2);

    // 3: what was given is not usable.
    for (args, input) in [
        (vec!["file"], "not json"),
        (vec!["file"], "[]"),
        (vec!["file"], r#"{"question": "Only a question?"}"#),
        (vec!["file", "--file", "/nonexistent/filing.json"], ""),
        (vec!["link", "add", "D-1", "not a link"], ""),
    ] {
        let printed = present(&world.run_with(&args, input).await, false);
        assert_eq!(printed.exit.code(), 3, "{args:?} {input:?}");
        assert!(printed.stderr.starts_with("error: "), "{}", printed.stderr);
    }

    // 2: the service could not be reached, and nothing was queued.
    world.service.set_reachable(false);
    for args in [vec!["read", "D-1"], vec!["comment", "D-1", "x"]] {
        let outcome = world.run(&args).await;
        let printed = present(&outcome, true);
        assert_eq!(printed.exit.code(), 2, "{args:?}");
        let document: Value = serde_json::from_str(&printed.stdout).unwrap();
        assert_eq!(document["error"]["kind"], "unreachable");
        assert_eq!(document["error"]["exit"], 2);
    }
    // This computer's register still answers.
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    assert_eq!(
        present(&world.run(&["read", "L-1"]).await, false)
            .exit
            .code(),
        0
    );
}

#[tokio::test]
async fn should_exit_four_when_the_tool_is_not_set_up() {
    // Nothing at all: the tool does not know who it files for.
    let fresh = empty_world(Env::default());
    for args in [vec!["list"], vec!["read", "L-1"], vec!["find", "host"]] {
        let failure = fresh.run(&args).await.unwrap_err();
        assert_eq!(failure.exit, Exit::NotSetUp, "{args:?}");
        assert_eq!(failure.exit.code(), 4);
        assert!(
            failure.message.contains("decide setup"),
            "{}",
            failure.message
        );
    }
    let filing = serde_json::to_string(&team_filing("Which host?")).unwrap();
    assert_eq!(
        fresh
            .run_with(&["file", "--local"], &filing)
            .await
            .unwrap_err()
            .exit,
        Exit::NotSetUp
    );

    // A login and no service: local decisions work, the others say what is
    // missing. One that does not say who may read it is not kept here
    // quietly instead.
    let local_only = empty_world(Env::default());
    let set = local_only.ok(&["setup", "--login", "sam"]).await;
    assert!(
        set.text.starts_with("The tool files for sam."),
        "{}",
        set.text
    );
    assert_eq!(set.json["tokenStored"], false);
    let failure = local_only
        .run_with(&["file"], &silent("Which host?"))
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert!(
        failure.message.contains("file it with `--local`"),
        "{}",
        failure.message
    );
    let kept = local_only
        .run_with(&["file", "--local"], &silent("Which host?"))
        .await
        .unwrap();
    assert_eq!(kept.json["id"], "L-1");
    let failure = local_only
        .run_with(&["file", "--team"], &filing)
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert_eq!(failure.kind, "notSetUp");
    let failure = local_only.run(&["read", "D-1"]).await.unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    let failure = local_only.run(&["flush"]).await.unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    // Lists show this computer's part and say why the rest is missing.
    let listed = local_only.ok(&["list"]).await;
    assert_eq!(listed.json["teamMissing"]["state"], "notSetUp");

    // An address and no token: signed out.
    let signed_out = empty_world(Env {
        url: Some(TEST_ADDRESS.to_owned()),
        ..Env::default()
    });
    signed_out.ok(&["setup", "--login", "sam"]).await;
    let failure = signed_out.run(&["read", "D-1"]).await.unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert_eq!(failure.kind, "signedOut");
    assert_eq!(present(&Err(failure), true).exit.code(), 4);

    // A token the service does not know: signed out too, and no queueing
    // of a filing for it.
    let revoked = empty_world(Env {
        url: Some(TEST_ADDRESS.to_owned()),
        token: Some("dcs_a-token-the-service-never-made-0000000000".to_owned()),
        thread: None,
    });
    revoked.ok(&["setup", "--login", "sam"]).await;
    let failure = revoked
        .run_with(&["file", "--team"], &filing)
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert_eq!(failure.kind, "signedOut");
}

#[tokio::test]
async fn should_print_exactly_one_json_document_with_json() {
    let world = world();
    let filing = serde_json::to_string(&team_filing("Which host?")).unwrap();
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["file", "--team"], filing.as_str()),
        (vec!["read", "D-1"], ""),
        (vec!["read", "D-99"], ""),
        (vec!["list"], ""),
        (vec!["find", "host"], ""),
        (vec!["status"], ""),
        (vec!["flush"], ""),
        (vec!["guide"], ""),
        (vec!["schema", "filing"], ""),
        (vec!["schema", "decision"], ""),
        (vec!["schema", "grading"], ""),
        (vec!["example", "filing"], ""),
        (vec!["file"], "not json"),
    ];
    for (args, input) in cases {
        let printed = present(&world.run_with(&args, input).await, true);
        assert_eq!(printed.stderr, "", "{args:?}");
        // One document, and nothing after it.
        let mut documents =
            serde_json::Deserializer::from_str(&printed.stdout).into_iter::<Value>();
        let document = documents
            .next()
            .unwrap_or_else(|| panic!("{args:?}"))
            .unwrap();
        assert!(documents.next().is_none(), "{args:?}");
        assert!(document.is_object(), "{args:?}");
        assert_eq!(
            document.get("error").is_some(),
            printed.exit != Exit::Ok,
            "{args:?}"
        );
    }
}

#[test]
fn should_treat_a_command_line_it_cannot_read_as_bad_input() {
    let parse = |args: &[&str]| {
        Cli::try_parse_from(std::iter::once("decide").chain(args.iter().copied())).unwrap_err()
    };
    for args in [
        vec!["nonsense"],
        vec!["read"],
        vec!["read", "12"],
        vec!["file", "--team", "--local"],
        vec!["outcome", "D-1"],
        vec![],
    ] {
        let failure = usage_failure(&parse(&args)).unwrap_or_else(|| panic!("{args:?}"));
        assert_eq!(failure.exit, Exit::BadInput, "{args:?}");
        let printed = present(&Err(failure), true);
        assert_eq!(printed.exit.code(), 3);
        let document: Value = serde_json::from_str(&printed.stdout).unwrap();
        assert_eq!(document["error"]["kind"], "badInput");
        let message = document["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("error:") || message.starts_with("No command was given."),
            "{message}"
        );
    }
    // Asking for the help or the version is not a failure.
    assert!(usage_failure(&parse(&["--help"])).is_none());
    assert!(usage_failure(&parse(&["file", "--help"])).is_none());
    assert!(usage_failure(&parse(&["--version"])).is_none());
}

#[tokio::test]
async fn should_print_schemas_an_example_and_the_guide() {
    let world = empty_world(Env::default());
    // None of these needs the tool to be set up.
    let filing = world.ok(&["schema", "filing"]).await;
    assert_eq!(filing.json, decisions_core::schema::filing_schema());
    assert_eq!(
        serde_json::from_str::<Value>(&filing.text).unwrap(),
        filing.json
    );
    assert!(
        filing.json["properties"]["visibility"]["description"]
            .as_str()
            .unwrap()
            .contains("Restricted when the filing does not say")
    );
    assert_eq!(
        world.ok(&["schema", "decision"]).await.json,
        decisions_core::schema::decision_schema()
    );
    assert_eq!(
        world.ok(&["schema", "grading"]).await.json,
        decisions_core::schema::grading_schema()
    );
    let example = world.ok(&["example", "filing"]).await;
    let parsed = crate::app::parse_filing(&example.text, false).unwrap();
    assert_eq!(
        decisions_core::validate::validate_filing(&parsed),
        Vec::new()
    );
    let guide = world.ok(&["guide"]).await;
    assert!(guide.text.starts_with("Filing a decision\n"));
    assert_eq!(guide.json["guide"], crate::guide::GUIDE);
}

// ----------------------------------------------------------------------
// Setting up.

#[cfg(unix)]
fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn should_set_up_with_an_agent_token_read_from_standard_input() {
    let world = empty_world(Env {
        thread: Some(THREAD.to_owned()),
        ..Env::default()
    });
    let token = world.token.clone();
    let set = world
        .run_with(
            &[
                "setup",
                "--url",
                &format!("{TEST_ADDRESS}/"),
                "--login",
                "SAM",
            ],
            &format!("{token}\n"),
        )
        .await
        .unwrap();
    assert_eq!(
        set.text.lines().next().unwrap(),
        "Set up. The tool files for sam, as the device \"decide on Sam's Mac\" (kind: agent)."
    );
    assert_eq!(set.json["device"]["kind"], "agent");
    assert_eq!(set.json["login"], "sam");
    assert_eq!(set.json["address"], TEST_ADDRESS);
    assert_eq!(set.json["tokenStored"], true);
    // The token is in its file, and nowhere in what was printed.
    assert!(!set.text.contains(&token));
    assert!(!set.json.to_string().contains(&token));
    assert_eq!(
        std::fs::read_to_string(world.dir.token_file()).unwrap(),
        format!("{token}\n")
    );
    assert_eq!(
        world.dir.read_settings().unwrap(),
        Settings {
            address: Some(TEST_ADDRESS.to_owned()),
            login: Some("sam".parse().unwrap()),
        }
    );
    #[cfg(unix)]
    {
        assert_eq!(mode(world.dir.dir()), 0o700);
        assert_eq!(mode(&world.dir.token_file()), 0o600);
        assert_eq!(mode(&world.dir.settings_file()), 0o600);
    }

    // It works from here on.
    let filed = world.file(&["--team"], &team_filing("Which host?")).await;
    assert_eq!(filed.json["id"], "D-1");
    #[cfg(unix)]
    {
        assert_eq!(mode(&world.dir.local_register()), 0o600);
        assert_eq!(mode(&world.dir.outbox()), 0o600);
    }
    let status = world.ok(&["status"]).await;
    let lines: Vec<&str> = status.text.lines().collect();
    assert_eq!(lines[0], format!("Service: {TEST_ADDRESS}"));
    assert_eq!(lines[1], "Login: sam");
    assert_eq!(lines[2], "Connection: the service answers.");
    assert_eq!(lines[3], "Device: decide on Sam's Mac (kind: agent)");
    assert_eq!(
        lines[4],
        "Outbox: 0 waiting to be sent, 0 refused by the service."
    );
    assert_eq!(lines[5], "Token: read from the file agent-token.");
    assert!(
        lines[6].starts_with("Register on this computer: "),
        "{}",
        lines[6]
    );
    assert!(lines[6].ends_with("local.sqlite3"), "{}", lines[6]);
    assert_eq!(status.json["state"], "connected");
    assert_eq!(status.json["device"]["kind"], "agent");
    assert!(!status.text.contains(&token));
    assert!(!status.json.to_string().contains(&token));
}

#[tokio::test]
async fn should_refuse_to_store_a_token_that_is_not_an_agents_own() {
    let world = empty_world(Env::default());
    let nothing_stored = |world: &World| {
        assert!(!world.dir.token_file().exists());
        assert!(!world.dir.settings_file().exists());
    };

    // A person's own device: it could answer decisions.
    let person = world
        .service
        .token("sam", "Sam's Mac Studio", DeviceKind::Person)
        .expose()
        .to_owned();
    let failure = world
        .run_with(&["setup", "--url", TEST_ADDRESS, "--login", "sam"], &person)
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert!(
        failure.message.starts_with(
            "This token belongs to \"Sam's Mac Studio\", a person's own device, which can answer decisions."
        ),
        "{}",
        failure.message
    );
    assert!(failure.message.contains("--agent"));
    assert!(failure.message.ends_with("Nothing was stored."));
    assert!(!failure.message.contains(&person));
    nothing_stored(&world);

    // An agent token of somebody else.
    let anas = world
        .service
        .token("ana", "decide on Ana's Mac", DeviceKind::Agent)
        .expose()
        .to_owned();
    let failure = world
        .run_with(&["setup", "--url", TEST_ADDRESS, "--login", "sam"], &anas)
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert_eq!(
        failure.message,
        "This token belongs to ana, not to sam. Nothing was stored."
    );
    nothing_stored(&world);

    // A token the service does not know.
    let failure = world
        .run_with(
            &["setup", "--url", TEST_ADDRESS, "--login", "sam"],
            "dcs_a-token-the-service-never-made-0000000000",
        )
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert!(failure.message.ends_with("Nothing was stored."));
    nothing_stored(&world);

    // No token, or more than a token.
    for input in ["", "  \n", "two words"] {
        let failure = world
            .run_with(&["setup", "--url", TEST_ADDRESS, "--login", "sam"], input)
            .await
            .unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{input:?}");
    }
    nothing_stored(&world);

    // The service cannot be reached: the kind cannot be checked.
    world.service.set_reachable(false);
    let token = world.token.clone();
    let failure = world
        .run_with(&["setup", "--url", TEST_ADDRESS, "--login", "sam"], &token)
        .await
        .unwrap_err();
    assert_eq!(failure.exit, Exit::Unreachable);
    assert!(failure.message.ends_with("Nothing was stored."));
    nothing_stored(&world);
    world.service.set_reachable(true);

    // An address that would send the token in the clear is refused before
    // any request is made.
    world.service.forget_seen();
    for address in [
        "http://decisions.example.org",
        "decisions.example.org",
        "https://x/api",
    ] {
        let failure = world
            .run_with(&["setup", "--url", address, "--login", "sam"], &token)
            .await
            .unwrap_err();
        assert_eq!(failure.exit, Exit::BadInput, "{address}");
    }
    assert!(world.service.seen().is_empty());
    nothing_stored(&world);
}

#[tokio::test]
async fn should_take_the_address_and_the_token_from_the_environment_first() {
    let world = empty_world(Env::default());
    // The files point somewhere else and hold a token that is no good.
    world
        .dir
        .write_settings(&Settings {
            address: Some("https://elsewhere.example.org".to_owned()),
            login: Some("sam".parse().unwrap()),
        })
        .unwrap();
    world
        .dir
        .write_token(&decisions_core::api::DeviceToken::new(
            "dcs_a-token-the-service-never-made-0000000000".to_owned(),
        ))
        .unwrap();
    let app = App::new(
        world.dir.clone(),
        Env {
            url: Some(TEST_ADDRESS.to_owned()),
            token: Some(world.token.clone()),
            thread: None,
        },
        connector(&world.service),
        stdin_of(&world.stdin),
    );
    let cli = Cli::try_parse_from(["decide", "status"]).unwrap();
    let status = app.run(cli).await.unwrap();
    assert_eq!(status.json["address"], TEST_ADDRESS);
    assert_eq!(status.json["state"], "connected");
    assert_eq!(
        status.json["tokenFrom"],
        "the environment variable DECISIONS_TOKEN"
    );
    assert!(!status.text.contains(&world.token));

    // An address in the environment that would send the token in the
    // clear is refused before anything is sent.
    world.service.forget_seen();
    let app = App::new(
        world.dir.clone(),
        Env {
            url: Some("http://decisions.example.org".to_owned()),
            token: Some(world.token.clone()),
            thread: None,
        },
        connector(&world.service),
        stdin_of(&world.stdin),
    );
    let cli = Cli::try_parse_from(["decide", "list"]).unwrap();
    let failure = app.run(cli).await.unwrap_err();
    assert_eq!(failure.exit, Exit::BadInput);
    assert!(
        failure.message.contains("DECISIONS_URL"),
        "{}",
        failure.message
    );
    assert!(world.service.seen().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn should_refuse_a_token_file_that_others_can_read() {
    use std::os::unix::fs::PermissionsExt;
    let world = world();
    std::fs::set_permissions(
        world.dir.token_file(),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let failure = world.run(&["list"]).await.unwrap_err();
    assert_eq!(failure.exit, Exit::NotSetUp);
    assert!(failure.message.contains("chmod 600"), "{}", failure.message);
    assert!(!failure.message.contains(&world.token));
    assert!(world.service.seen().is_empty());
}

#[tokio::test]
async fn should_warn_when_the_token_in_use_is_a_persons() {
    let world = empty_world(Env::default());
    let person = world
        .service
        .token("sam", "Sam's Mac Studio", DeviceKind::Person)
        .expose()
        .to_owned();
    world.ok(&["setup", "--login", "sam"]).await;
    let app = App::new(
        world.dir.clone(),
        Env {
            url: Some(TEST_ADDRESS.to_owned()),
            token: Some(person),
            thread: None,
        },
        connector(&world.service),
        stdin_of(&world.stdin),
    );
    let status = app
        .run(Cli::try_parse_from(["decide", "status"]).unwrap())
        .await
        .unwrap();
    assert!(
        status
            .text
            .contains("Warning: this token belongs to a person's own device."),
        "{}",
        status.text
    );
    assert_eq!(status.json["device"]["kind"], "person");
}

// ----------------------------------------------------------------------
// What the tool can reach.

/// Runs every command and every MCP tool once, on decisions in both
/// stores.
async fn use_everything(world: &World) {
    world.ok(&["status"]).await;
    world.ok(&["find", "host", "--include-closed"]).await;
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    for id in ["D-1", "L-1"] {
        world.ok(&["read", id]).await;
        world
            .run_with(&["update", id], r#"[{"field": "area", "value": "deploy"}]"#)
            .await
            .unwrap();
        let option = world.write(
            "option.json",
            &serde_json::to_string(&decisions_client::fixtures::option("C")).unwrap(),
        );
        world.ok(&["option", "add", id, "--file", &option]).await;
        world
            .ok(&["option", "edit", id, "C", "--pro", "One more reason."])
            .await;
        world.ok(&["option", "remove", id, "C"]).await;
        world.ok(&["link", "add", id, "dashpay/platform#7"]).await;
        world.ok(&["link", "remove", id, "1"]).await;
        world.ok(&["comment", id, "Seen."]).await;
        world.ok(&["regrade", id]).await;
        world.ok(&["gradings"]).await;
        world.ok(&["cancel-grading", id]).await;
    }
    world.ok(&["list"]).await;
    world.ok(&["list", "--needs-me"]).await;
    for place in ["--team", "--local"] {
        world
            .run_with(
                &[
                    "draft",
                    "--thread",
                    "thr_swept",
                    "--quote",
                    "Which, then?",
                    place,
                ],
                r#"{"question": "Which of the two?"}"#,
            )
            .await
            .unwrap();
    }
    world.ok(&["flush"]).await;
    world.ok(&["guide"]).await;
    world.ok(&["schema", "filing"]).await;
    world.ok(&["example", "filing"]).await;

    let call = |name: &'static str, arguments: Value| async move {
        mcp::call_tool(&world.app, name, arguments)
            .await
            .unwrap_or_else(|| panic!("{name} is not a tool"))
            .unwrap_or_else(|failure| panic!("{name}: {failure:?}"))
    };
    call("decisions_guide", json!({})).await;
    call(
        "decisions_find",
        json!({"text": "host", "includeClosed": true}),
    )
    .await;
    for (visibility, id) in [("team", "D-2"), ("local", "L-2")] {
        let filed = call(
            "decisions_file",
            json!({
                "filing": serde_json::to_value(team_filing("Which queue?")).unwrap(),
                "visibility": visibility,
            }),
        )
        .await;
        assert_eq!(filed.json["id"], id);
        call("decisions_read", json!({"id": id})).await;
        call(
            "decisions_update",
            json!({"id": id, "changes": [{"field": "area", "value": "sdk"}]}),
        )
        .await;
        call(
            "decisions_add_option",
            json!({
                "id": id,
                "option": serde_json::to_value(decisions_client::fixtures::option("C")).unwrap(),
            }),
        )
        .await;
        call(
            "decisions_add_link",
            json!({"id": id, "target": "thread:thr_waiting", "on": ["A=run:Go ahead."]}),
        )
        .await;
        call("decisions_comment", json!({"id": id, "text": "Seen."})).await;
        call(
            "decisions_draft",
            json!({
                "thread": "thr_swept",
                "quote": "Another one, then?",
                "filing": {"question": "Another one of the two?"},
                "visibility": visibility,
            }),
        )
        .await;
    }
    call("decisions_list", json!({})).await;
    call("decisions_list", json!({"needsMe": true})).await;
    records::read_everything(world).await;

    // Last, the three ways to close one, in both stores.
    for (kind, closed) in [("--team", "D"), ("--local", "L")] {
        for (number, command) in [(3, "withdraw"), (4, "not-a-decision"), (5, "replace")] {
            let question = format!("Is number {number} still needed?");
            let filed = world.file(&[kind], &team_filing(&question)).await;
            let id = format!("{closed}-{number}");
            assert_eq!(filed.json["id"], id.as_str());
            let by = format!("{closed}-1");
            let mut args = vec![command, &id, "--version", "1", "--reason", "It is not."];
            if command == "replace" {
                args.extend(["--by", &by]);
            }
            world.ok(&args).await;
        }
    }

    // Recording the answer its person gave, on one kept here only.
    let filed = world
        .file(&["--local"], &team_filing("Which answer was given?"))
        .await;
    assert_eq!(filed.json["id"], "L-6");
    world
        .ok(&[
            "answer",
            "L-6",
            "--version",
            "1",
            "--option",
            "A",
            "--person-said",
            "L-6 A",
        ])
        .await;

    // And moving one to the team, by either way in.
    for (id, question) in [("L-7", "Which cache?"), ("L-8", "Which log?")] {
        let filed = world.file(&["--local"], &team_filing(question)).await;
        assert_eq!(filed.json["id"], id);
    }
    world
        .ok(&["move", "L-7", "--to", "team", "--preview"])
        .await;
    world.ok(&["move", "L-7@1", "--to", "team"]).await;
    let one = json!({"to": "team", "decisions": [{"id": "L-8", "version": 1}]});
    call("decisions_move_preview", one.clone()).await;
    call("decisions_move", one).await;
}

#[tokio::test]
async fn should_reach_only_the_calls_it_lists_and_none_an_agent_is_denied() {
    let world = world();
    // People's expectations, questions and epics for it to read. The
    // service forgets their own calls, so only the tool's are counted.
    records::seed(&world).await;
    use_everything(&world).await;
    let hub = world.app.hub().await.unwrap();
    let reached: BTreeSet<&str> = hub.calls_made().into_iter().collect();
    let listed: BTreeSet<&str> = REACHES.iter().copied().collect();
    // Everything it reached is on the list, and the list holds nothing it
    // does not reach: it is the tool's whole reach, not a guess at it.
    assert_eq!(reached, listed);
    for call in &reached {
        assert_ne!(
            agent_access(call),
            Some(AgentAccess::Denied),
            "the tool reached {call}"
        );
    }
    // The same seen from the service's side: every request it got.
    let at_the_service: BTreeSet<&str> = world.service.calls().into_iter().collect();
    assert!(!at_the_service.is_empty());
    for call in &at_the_service {
        assert!(listed.contains(call), "the service was asked for {call}");
    }
    // Every request was one of the contract's calls.
    assert_eq!(world.service.calls().len(), world.service.seen().len());
    for call in [
        "confirmPlan",
        "defer",
        "resume",
        "confirmDraft",
        "dismissDraft",
    ] {
        assert!(!reached.contains(call), "{call}");
        assert!(!at_the_service.contains(call), "{call}");
    }
    // An answer is recorded on this computer only: the service is never
    // asked for one.
    assert!(reached.contains("recordOutcome"));
    assert!(!at_the_service.contains("recordOutcome"));
    // After all that, no decision has an answer but the local one it was
    // given its person's answer to, which says who recorded it. Only those
    // it was told to close or to move are closed, and each of them says who
    // did it.
    let mut held = world.service.decisions();
    let moved = held.split_off(5);
    assert_eq!(moved.len(), 2);
    for decision in &moved {
        assert!(decision.is_open() && decision.outcome.is_none());
        assert!(decision.moved_by_agent.is_some(), "{}", decision.id);
    }
    let answered = hub
        .read(&DecisionId::local(6))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(answered.status, Status::Decided);
    assert!(
        answered
            .outcome
            .is_some_and(|outcome| outcome.recorded_by_agent.is_some())
    );
    for number in [1, 2, 3, 4, 5, 7, 8] {
        let id = DecisionId::local(number);
        held.push(hub.read(&id).await.unwrap().decision.decision);
    }
    assert_eq!(held.len(), 12);
    for decision in held {
        let id = &decision.id;
        assert_eq!(decision.outcome, None, "{id}");
        let told_to = id.number() > 2;
        assert_eq!(decision.is_open(), !told_to, "{id}");
        assert_eq!(decision.closed_by_agent.is_some(), told_to, "{id}");
    }
}

#[tokio::test]
async fn should_be_refused_by_the_register_if_it_ever_tried_to_answer_without_its_limits() {
    // The command asks only for a local decision, with its person's words.
    // If it ever asked for more, the registers would still refuse: its hub
    // is an agent's device in both stores.
    let world = world();
    world.file(&["--team"], &team_filing("Which host?")).await;
    world
        .file(&["--local"], &team_filing("Which region?"))
        .await;
    world
        .service
        .grade(&DecisionId::service(1), "sam", chrono::Utc::now());
    let hub = world.app.hub().await.unwrap();
    for (id, said, code) in [
        // A team decision, even with words.
        (DecisionId::service(1), Some("A"), ErrorCode::NotAllowed),
        // A local one, without.
        (DecisionId::local(1), None, ErrorCode::InvalidInput),
    ] {
        let held = hub.read(&id).await.unwrap().decision.decision;
        let error = hub
            .record_outcome(
                &id,
                decisions_core::api::RecordOutcomeRequest {
                    expected_version: held.version,
                    answer: decisions_core::outcome::Answer::option("A".parse().unwrap()),
                    note: None,
                    person_said: said.map(str::to_owned),
                    thread: None,
                    trusted_grading: false,
                },
            )
            .await
            .unwrap_err();
        let HubError::Api(error) = error else {
            panic!("{error:?}");
        };
        assert_eq!(error.code, code, "{id}");
        let after = hub.read(&id).await.unwrap().decision.decision;
        assert_eq!(after.outcome, None);
        assert_ne!(after.status, Status::Decided);
    }
}

// ----------------------------------------------------------------------
// The MCP server.

#[test]
fn should_offer_its_tools_and_none_that_answers_a_decision() {
    let tools = mcp::tools();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name).collect();
    assert_eq!(
        names,
        vec![
            "decisions_find",
            "decisions_file",
            "decisions_read",
            "decisions_list",
            "decisions_update",
            "decisions_add_option",
            "decisions_add_link",
            "decisions_comment",
            "decisions_withdraw",
            "decisions_not_a_decision",
            "decisions_replace",
            "decisions_move_preview",
            "decisions_move",
            "decisions_draft",
            "decisions_guide",
            "expectations_list",
            "expectations_read",
            "expectations_trace",
            "expectations_find",
            "expectations_set",
            "expectations_move",
            "questions_list",
            "questions_read",
            "questions_find",
            "epics_list",
            "epics_read",
            "epics_find",
            "epics_whats_left",
            "epics_qa",
            "runs_read",
            "categories_list",
            "categories_whats_left",
            "teams_list",
        ]
    );
    // The three that close one say whose call it is, before anything else
    // they say.
    for name in [
        "decisions_withdraw",
        "decisions_not_a_decision",
        "decisions_replace",
    ] {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        for phrase in [
            "in the name of the person you work for",
            "nly when",
            "asked for it",
            "never",
            "to answer",
            "still open",
            "cannot be opened again",
            "last message",
        ] {
            assert!(tool.description.contains(phrase), "{name}: {phrase}");
        }
        let required = tool.input_schema["required"].as_array().unwrap();
        for key in ["id", "version", "reason"] {
            assert!(required.contains(&json!(key)), "{name}: {key}");
        }
        assert_eq!(tool.input_schema["properties"]["version"]["minimum"], 1);
    }
    // The one that shows a decision to others says whose call it is,
    // and what to do before it.
    let tool = tools
        .iter()
        .find(|tool| tool.name == "decisions_move")
        .unwrap();
    for phrase in [
        "in the name of the person you work for",
        "for everyone on the team (`to: team`, D-7)",
        "or as restricted ones (`to: restricted`, S-7)",
        "cannot be taken back",
        "Only when your person asked for those decisions to be moved",
        "never on your own judgment",
        "Read the full text first",
        "security finding that is not public",
        "confirm that one by name",
        "no grading is asked for",
        "last message",
    ] {
        assert!(tool.description.contains(phrase), "{phrase}");
    }
    assert_eq!(tool.input_schema["required"], json!(["to", "decisions"]));
    let item = &tool.input_schema["properties"]["decisions"]["items"];
    assert_eq!(item["required"], json!(["id", "version"]));
    assert_eq!(item["additionalProperties"], false);
    let moving = tools
        .iter()
        .find(|tool| tool.name == "expectations_move")
        .unwrap();
    for phrase in [
        "in the name of the person",
        "marked as made by an agent",
        "standing instruction",
        "expectations_read",
        "expectation.moves",
        "expectation.expectation.version",
        "version_conflict",
        "200 steps",
        "last message",
    ] {
        assert!(moving.description.contains(phrase), "{phrase}");
    }
    assert!(!moving.description.contains("Read only"));
    assert_eq!(moving.input_schema["properties"]["version"]["minimum"], 1);
    assert_eq!(
        moving.input_schema["required"],
        json!(["id", "version", "move"])
    );
    assert!(moving.input_schema.get("oneOf").is_none());
    let set = tools
        .iter()
        .find(|tool| tool.name == "expectations_set")
        .unwrap();
    assert!(!set.description.contains("Read only"));
    for needed in [
        "in the name of the person you work for",
        "marked as set by an agent",
        "expectations_move",
    ] {
        assert!(set.description.contains(needed), "{needed}");
    }
    for tool in &tools {
        if tool.name.starts_with("decisions_")
            || matches!(tool.name, "expectations_set" | "expectations_move")
        {
            continue;
        }
        assert!(
            // `_whats_left` reads the latest answer a person asked for.
            ["_list", "_read", "_trace", "_find", "_whats_left", "_qa"]
                .iter()
                .any(|verb| tool.name.ends_with(verb)),
            "{} is not a read",
            tool.name
        );
        assert!(tool.description.contains("Read only"), "{}", tool.name);
    }
    for tool in &tools {
        for word in ANSWERING_WORDS {
            assert!(
                !tool.name.contains(word),
                "{} sounds like {word}",
                tool.name
            );
        }
        assert!(tool.description.len() > 40, "{}", tool.name);
        assert!(!tool.description.contains('\u{2014}'), "{}", tool.name);
        // Its arguments are described: a closed object, a description on
        // every property, and every reference pointing inside the schema.
        let schema = &tool.input_schema;
        assert_eq!(schema["type"], "object", "{}", tool.name);
        assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
        for (name, property) in schema["properties"].as_object().unwrap() {
            assert!(
                property["description"]
                    .as_str()
                    .is_some_and(|text| text.len() > 10),
                "{}.{name} has no description",
                tool.name
            );
        }
        for required in schema["required"].as_array().unwrap() {
            assert!(
                schema["properties"]
                    .get(required.as_str().unwrap())
                    .is_some(),
                "{}: {required} is required and not described",
                tool.name
            );
        }
        let text = schema.to_string();
        for piece in text.split("\"$ref\":\"").skip(1) {
            let target = piece.split('"').next().unwrap();
            let name = target
                .strip_prefix("#/$defs/")
                .unwrap_or_else(|| panic!("{}: {target} points outside", tool.name));
            assert!(
                schema["$defs"].get(name).is_some(),
                "{}: {target} is not defined",
                tool.name
            );
        }
    }
    // The filing tool's schema is core's own filing schema.
    let filing = &tools[1].input_schema["properties"]["filing"];
    assert_eq!(
        filing["properties"],
        decisions_core::schema::filing_schema()["properties"]
    );
    assert_eq!(
        filing["required"],
        json!(["options", "question", "whyItMatters"])
    );
}

/// Sends `lines` to the server through its message loop and answers with
/// what it wrote, one message per line.
async fn serve(world: &World, lines: &[Value]) -> Vec<Value> {
    let mut input = String::new();
    for line in lines {
        input.push_str(&line.to_string());
        input.push('\n');
    }
    serve_text(world, &input).await
}

async fn serve_text(world: &World, input: &str) -> Vec<Value> {
    let mut output: Vec<u8> = Vec::new();
    mcp::serve(&world.app, input.as_bytes(), &mut output)
        .await
        .unwrap();
    let text = String::from_utf8(output).unwrap();
    assert!(text.is_empty() || text.ends_with('\n'));
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .collect()
}

#[tokio::test]
async fn should_serve_mcp_through_its_message_loop() {
    let world = world();
    let answers = serve(
        &world,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"}
            }}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": "three", "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
                "name": "decisions_guide", "arguments": {}
            }}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {
                "name": "decisions_file",
                "arguments": {"filing": serde_json::from_str::<Value>(&silent("Should the finding be fixed first?")).unwrap()}
            }}),
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {
                "name": "decisions_find", "arguments": {"text": "finding"}
            }}),
            json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {
                "name": "decisions_read", "arguments": {"id": "S-1"}
            }}),
        ],
    )
    .await;
    // One answer per request, in order; the notification got none.
    let ids: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
    assert_eq!(
        ids,
        vec![
            &json!(1),
            &json!(2),
            &json!("three"),
            &json!(4),
            &json!(5),
            &json!(6),
            &json!(7)
        ]
    );
    for answer in &answers {
        assert_eq!(answer["jsonrpc"], "2.0");
        assert!(answer.get("error").is_none(), "{answer}");
    }

    let initialized = &answers[0]["result"];
    assert_eq!(initialized["protocolVersion"], "2025-06-18");
    assert_eq!(initialized["serverInfo"]["name"], "decide");
    assert!(initialized["capabilities"]["tools"].is_object());
    assert!(
        initialized["instructions"]
            .as_str()
            .unwrap()
            .contains("No tool here answers")
    );
    assert_eq!(answers[1]["result"], json!({}));

    let listed = answers[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(listed.len(), mcp::tools().len());
    assert_eq!(listed[1]["name"], "decisions_file");
    assert!(listed[1]["inputSchema"]["properties"]["filing"].is_object());
    assert!(listed.iter().all(|tool| tool["description"].is_string()));

    let guide = &answers[3]["result"];
    assert_eq!(guide["isError"], false);
    assert_eq!(guide["content"][0]["type"], "text");
    assert!(
        guide["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Filing a decision")
    );

    // Filed with nothing said about who may see it: restricted, exactly
    // as the command does.
    let filed = &answers[4]["result"];
    assert_eq!(filed["isError"], false);
    assert_eq!(filed["structuredContent"]["id"], "S-1");
    assert_eq!(filed["structuredContent"]["visibility"], "restricted");
    assert_eq!(
        filed["structuredContent"]["link"],
        "Decision S-1: Should the finding be fixed first?"
    );
    assert!(
        filed["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Decision S-1:")
    );
    let held = world.service.decisions();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].visibility, Visibility::Restricted);

    assert_eq!(
        answers[5]["result"]["structuredContent"]["decisions"][0]["decision"]["id"],
        "S-1"
    );
    assert_eq!(
        answers[6]["result"]["structuredContent"]["decision"]["decision"]["filedBy"]["thread"],
        THREAD
    );
}

#[tokio::test]
async fn should_answer_what_it_cannot_do_as_the_protocol_says() {
    let world = world();
    // A tool that fails answers with a result that says so, not with a
    // protocol error: the agent can read why.
    let answers = serve(
        &world,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "decisions_read", "arguments": {"id": "D-99"}
            }}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "decisions_read", "arguments": {"id": "not-an-id"}
            }}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
                "name": "decisions_file", "arguments": {"filing": {"question": "Only a question?"}}
            }}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
                "name": "decisions_find", "arguments": {"text": "x", "surprise": true}
            }}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {
                "name": "decisions_add_link", "arguments": {"id": "D-1"}
            }}),
        ],
    )
    .await;
    assert_eq!(answers.len(), 5);
    let exits: Vec<&Value> = answers
        .iter()
        .map(|answer| {
            assert_eq!(answer["result"]["isError"], true, "{answer}");
            assert!(
                answer["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .starts_with("error: ")
            );
            &answer["result"]["structuredContent"]["error"]["exit"]
        })
        .collect();
    assert_eq!(
        exits,
        vec![&json!(1), &json!(3), &json!(3), &json!(3), &json!(3)]
    );
    assert_eq!(
        answers[0]["result"]["structuredContent"]["error"]["code"],
        "not_found"
    );

    // What is not a call it knows is a protocol error.
    let answers = serve(
        &world,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "decisions_record_outcome", "arguments": {"id": "D-1"}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}),
            json!({"jsonrpc": "1.0", "id": 4, "method": "ping"}),
            json!({"id": 5}),
            json!([{"jsonrpc": "2.0", "id": 6, "method": "ping"}]),
            // Notifications and a stray response: no answer.
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
            json!({"jsonrpc": "2.0", "method": "something/unknown"}),
            json!({"jsonrpc": "2.0", "id": 9, "result": {}}),
        ],
    )
    .await;
    let codes: Vec<(Value, i64)> = answers
        .iter()
        .map(|answer| {
            assert!(answer.get("result").is_none(), "{answer}");
            (
                answer["id"].clone(),
                answer["error"]["code"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        vec![
            (json!(1), -32602),
            (json!(2), -32602),
            (json!(3), -32601),
            (json!(4), -32600),
            (json!(5), -32600),
            (Value::Null, -32600),
        ]
    );
    assert_eq!(
        answers[0]["error"]["message"],
        "Unknown tool: decisions_record_outcome"
    );

    // Lines that are not JSON, and empty lines between messages.
    let answers = serve_text(
        &world,
        "this is not json\n\n   \n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
    )
    .await;
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0]["error"]["code"], -32700);
    assert_eq!(answers[0]["id"], Value::Null);
    assert_eq!(answers[1]["result"], json!({}));

    // An older client is answered in the version it asked for; an unknown
    // one in this server's own.
    let answers = serve(
        &world,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        ],
    )
    .await;
    assert_eq!(answers[0]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(answers[1]["result"]["protocolVersion"], "2025-06-18");
}

#[tokio::test]
async fn should_behave_through_mcp_as_through_the_command_line() {
    let world = world();
    let filing = team_filing("Which host?");
    let by_command = world.file(&["--team"], &filing).await;
    // The same filing through the tool: the same key, so the same decision.
    let by_tool = mcp::call_tool(
        &world.app,
        "decisions_file",
        json!({"filing": serde_json::to_value(&filing).unwrap(), "visibility": "team"}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(by_tool.json["id"], by_command.json["id"]);
    assert_eq!(by_tool.json["key"], by_command.json["key"]);
    assert_eq!(by_tool.json["alreadyExisted"], true);

    let read_by_command = world.ok(&["read", "D-1"]).await;
    let read_by_tool = mcp::call_tool(&world.app, "decisions_read", json!({"id": "D-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read_by_tool, read_by_command);

    // The decider is a person's to change, through the tool too.
    let refused = mcp::call_tool(
        &world.app,
        "decisions_update",
        json!({"id": "D-1", "changes": [{"field": "decider", "value": "ana"}]}),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(refused.exit, Exit::Refused);
    assert_eq!(refused.api.unwrap().code, ErrorCode::NotAllowed);
    assert!(
        mcp::call_tool(&world.app, "decisions_answer", json!({}))
            .await
            .is_none()
    );
}
