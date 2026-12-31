//! The built program, run as an agent would run it, against the real
//! decisions service on a loopback port of this computer. Nothing leaves
//! the machine.

use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use chrono::Utc;
use decisions_core::StoreKind;
use decisions_core::api::DeviceKind;
use decisions_register::{Register, SqliteStore};
use decisions_service::app::{self, AppState, Options};
use serde_json::{Value, json};

const FILING: &str = r#"{
    "question": "Which host should the service run on?",
    "whyItMatters": "It sets who can reach the register and who keeps it running.",
    "options": [
        {"id": "A", "title": "A plain server", "whatItMeans": "One machine we run.",
         "pros": ["Cheap."], "cons": ["We operate it."],
         "whatHappensNext": "The deploy folder is written.", "effort": "small", "canBeUndone": true},
        {"id": "B", "title": "Decide later", "whatItMeans": "It stays on one Mac.",
         "pros": ["No work now."], "cons": ["Nobody else can use it."],
         "whatHappensNext": "Nothing.", "effort": "none", "canBeUndone": true}
    ]
}"#;

/// The decisions service on a free loopback port, with `sam` on its list.
struct Service {
    runtime: Option<tokio::runtime::Runtime>,
    state: Arc<AppState>,
    address: String,
}

impl Service {
    fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let register =
            Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Service).unwrap();
        register
            .operator_add_person(
                &"sam".parse().unwrap(),
                false,
                decisions_register::Marks::default(),
                Utc::now(),
            )
            .unwrap();
        let state = Arc::new(AppState::new(register, Options::default()));
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let router = app::router(state.clone());
        runtime.spawn(async move {
            axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        Self {
            runtime: Some(runtime),
            state,
            address,
        }
    }

    fn token(&self, kind: DeviceKind) -> String {
        self.state
            .register()
            .operator_create_device(
                &"sam".parse().unwrap(),
                "decide on a test",
                kind,
                Utc::now(),
            )
            .unwrap()
            .token
            .expose()
            .to_owned()
    }

    /// Stops the service: its port answers nobody from here on.
    fn stop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", self.stdout))
    }
}

/// Runs `decide` with its files in `home`, `input` on standard input, and
/// nothing of the real environment that it reads.
fn decide(home: &Path, args: &[&str], input: &str, env: &[(&str, &str)]) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_decide"));
    command
        .arg("--home")
        .arg(home)
        .args(args)
        .env_remove("DECISIONS_URL")
        .env_remove("DECISIONS_TOKEN")
        .env_remove("DECISIONS_HOME")
        .env_remove("T3CODE_THREAD_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let Output {
        status,
        stdout,
        stderr,
    } = child.wait_with_output().unwrap();
    Ran {
        code: status.code().unwrap(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
    }
}

#[test]
fn should_work_as_an_agent_uses_it_against_the_real_service() {
    let mut service = Service::start();
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("decisions");
    let token = service.token(DeviceKind::Agent);
    let thread = [("T3CODE_THREAD_ID", "thr_e2e")];

    // Before it is set up it says so, with the code for it.
    let unset = decide(&home, &["list"], "", &[]);
    assert_eq!(unset.code, 4, "{}", unset.stderr);
    assert!(unset.stderr.contains("decide setup"), "{}", unset.stderr);

    // A person's token is refused, and nothing is stored.
    let person = service.token(DeviceKind::Person);
    let refused = decide(
        &home,
        &["setup", "--url", &service.address, "--login", "sam"],
        &person,
        &[],
    );
    assert_eq!(refused.code, 3, "{}", refused.stderr);
    assert!(
        refused.stderr.contains("a person's own device"),
        "{}",
        refused.stderr
    );
    assert!(!home.join("agent-token").exists());

    // Set up, with the agent token on standard input.
    let set = decide(
        &home,
        &["setup", "--url", &service.address, "--login", "sam"],
        &format!("{token}\n"),
        &[],
    );
    assert_eq!(set.code, 0, "{}", set.stderr);
    assert!(set.stdout.contains("(kind: agent)"), "{}", set.stdout);
    assert!(!set.stdout.contains(&token) && !set.stderr.contains(&token));
    assert!(home.join("agent-token").exists());

    // Kept here when asked to, and the service hears nothing of it.
    let kept = decide(&home, &["file", "--local"], FILING, &thread);
    assert_eq!(kept.code, 0, "{}", kept.stderr);
    assert!(
        kept.stdout
            .contains("Decision L-1: Which host should the service run on?")
    );
    let held = || {
        service
            .state
            .register()
            .operator_export(Utc::now())
            .unwrap()
            .decisions
    };
    assert!(held().is_empty());

    // Filed for the team, it is in the service, by sam and the thread.
    let filed = decide(&home, &["--json", "file", "--team"], FILING, &thread);
    assert_eq!(filed.code, 0, "{}", filed.stdout);
    let document = filed.json();
    assert_eq!(document["id"], "D-1");
    assert_eq!(
        document["link"],
        "Decision D-1: Which host should the service run on?"
    );
    assert_eq!(filed.stderr, "");
    let held = service
        .state
        .register()
        .operator_export(Utc::now())
        .unwrap()
        .decisions;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].filed_by.login.as_str(), "sam");
    assert_eq!(
        held[0].filed_by.thread.as_ref().unwrap().as_str(),
        "thr_e2e"
    );
    assert_eq!(held[0].decider.as_str(), "sam");

    // Tried again, it is the same decision.
    let again = decide(&home, &["--json", "file", "--team"], FILING, &thread);
    assert_eq!(again.json()["id"], "D-1");
    assert_eq!(again.json()["alreadyExisted"], true);

    let found = decide(&home, &["find", "host", "--include-closed"], "", &[]);
    assert_eq!(found.code, 0, "{}", found.stderr);
    assert!(found.stdout.contains("D-1  Needs you"), "{}", found.stdout);
    assert!(found.stdout.contains("L-1  Needs you"), "{}", found.stdout);

    let read = decide(&home, &["read", "D-1", "--json"], "", &[]);
    assert_eq!(read.code, 0);
    assert_eq!(
        read.json()["decision"]["decision"]["filedBy"]["thread"],
        "thr_e2e"
    );
    let comment = decide(&home, &["comment", "D-1", "Measured:", "40 ms."], "", &[]);
    assert_eq!(comment.code, 0, "{}", comment.stderr);
    let linked = decide(
        &home,
        &["link", "add", "D-1", "dashpay/platform#7044"],
        "",
        &[],
    );
    assert_eq!(linked.code, 0, "{}", linked.stderr);
    assert!(
        linked
            .stdout
            .contains("D-1 blocks pull request dashpay/platform#7044")
    );

    // A refusal by the register: code 1, and its own words.
    let missing = decide(&home, &["read", "D-99"], "", &[]);
    assert_eq!(missing.code, 1);
    assert_eq!(missing.stderr, "error: There is no decision D-99.\n");
    assert_eq!(missing.stdout, "");
    let handed = decide(
        &home,
        &["--json", "update", "D-1"],
        r#"[{"field": "decider", "value": "sam"}]"#,
        &[],
    );
    assert_eq!(handed.code, 1);
    assert_eq!(handed.json()["error"]["code"], "not_allowed");

    // Bad input: code 3.
    assert_eq!(decide(&home, &["file"], "not json", &[]).code, 3);
    assert_eq!(decide(&home, &["outcome", "D-1"], "", &[]).code, 3);

    // Expectations, questions and the roadmap: read from the service.
    let questions = decide(&home, &["--json", "question", "list"], "", &[]);
    assert_eq!(questions.code, 0, "{}", questions.stdout);
    assert_eq!(
        questions.json(),
        json!({"questions": [], "nextCursor": null})
    );
    let epics = decide(&home, &["epic", "list"], "", &[]);
    assert_eq!(epics.code, 0, "{}", epics.stderr);
    assert_eq!(epics.stdout, "No epics match.\n");
    let unknown = decide(&home, &["expectation", "read", "E-1"], "", &[]);
    assert_eq!(unknown.code, 1, "{}", unknown.stderr);

    // An expectation set in sam's name, over HTTP,
    // marked by the service as set by an agent, with the tool's device
    // and the thread. Nobody else is on this list, so first someone is.
    service
        .state
        .register()
        .operator_add_person(
            &"ana".parse().unwrap(),
            false,
            decisions_register::Marks::default(),
            Utc::now(),
        )
        .unwrap();
    let set = decide(
        &home,
        &[
            "--json",
            "expectation",
            "set",
            "--of",
            "ana",
            "--due",
            "2099-01-15",
            "The review is done.",
        ],
        "",
        &thread,
    );
    assert_eq!(set.code, 0, "{}", set.stdout);
    assert_eq!(set.stderr, "");
    let document = set.json();
    assert_eq!(document["id"], "E-1");
    assert_eq!(
        document["link"],
        "Expectation E-1: The review is done. (of ana, by 2099-01-15)"
    );
    let held = service
        .state
        .register()
        .operator_export(Utc::now())
        .unwrap()
        .expectations;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].expected_by.as_str(), "sam");
    let mark = held[0].set_by_agent.as_ref().unwrap();
    assert_eq!(mark.computer.as_deref(), Some("decide on a test"));
    assert_eq!(mark.thread.as_ref().unwrap().as_str(), "thr_e2e");
    let moved = decide(
        &home,
        &["expectation", "move", "E-1", "withdraw", "--version", "1"],
        "",
        &thread,
    );
    assert_eq!(moved.code, 0, "{}", moved.stderr);
    let after = service
        .state
        .register()
        .operator_export(Utc::now())
        .unwrap()
        .expectations;
    assert_eq!(after[0].exchange[1].set_by_agent.as_ref(), Some(mark));
    // These are moves, never commands of their own.
    for verb in ["withdraw", "agree", "move"] {
        let refused = decide(&home, &["expectation", verb, "E-1"], "", &[]);
        assert_eq!(refused.code, 3, "{verb}: {}", refused.stderr);
    }

    // It closes a decision for the person who asked, in both registers,
    // and only with a version and a reason.
    let closing = FILING.replace("Which host should the service run on?", "Still needed?");
    for (flag, name) in [("--team", "D-2"), ("--local", "L-2")] {
        let filed = decide(&home, &["--json", "file", flag], &closing, &thread).json();
        let id = filed["id"].as_str().unwrap();
        assert_eq!(id, name);
        let bare = decide(&home, &["withdraw", id, "--version", "1"], "", &thread);
        assert_eq!(bare.code, 3, "{}", bare.stderr);
        let args = ["withdraw", id, "--version", "9", "--reason", "It shipped."];
        assert_eq!(decide(&home, &args, "", &thread).code, 1);
        let args = ["withdraw", id, "--version", "1", "--reason", "It shipped."];
        let closed = decide(&home, &args, "", &thread);
        assert_eq!(closed.code, 0, "{}", closed.stderr);
        let line = format!("Decision {id}, withdrawn: Still needed? (why: It shipped.)");
        assert!(closed.stdout.contains(&line), "{}", closed.stdout);
        let read = decide(&home, &["read", id], "", &[]);
        assert!(
            read.stdout.contains("Closed by an agent for sam on"),
            "{}",
            read.stdout
        );
        assert!(read.stdout.contains("(thread thr_e2e). Why: It shipped."));
    }

    // It moves one from this computer to the team for the person who named
    // it. The preview and a refusal send nothing.
    let held = |service: &Service| {
        service
            .state
            .register()
            .operator_export(Utc::now())
            .unwrap()
            .decisions
    };
    let before = held(&service).len();
    let asked = FILING.replace("Which host should the service run on?", "Which log?");
    let private = asked
        .replace("Which log?", "Which fix first?")
        .replace("It sets who", "The finding is not public. It sets who");
    for (filing, id) in [(&asked, "L-3"), (&private, "L-4")] {
        let args = ["--json", "file", "--local"];
        let filed = decide(&home, &args, filing, &thread).json();
        assert_eq!(filed["id"], id);
    }
    let args = ["move", "L-3", "L-4", "--to", "team", "--preview"];
    let preview = decide(&home, &args, "", &thread);
    assert_eq!(preview.code, 0, "{}", preview.stderr);
    assert!(preview.stdout.contains("  | Which log?"));
    assert!(preview.stdout.contains("says \"not public\"."));
    let bare = decide(&home, &["move", "L-3", "--to", "team"], "", &thread);
    assert_eq!(bare.code, 3, "{}", bare.stderr);
    assert_eq!(held(&service).len(), before);
    // One of the two goes. The result of each is on standard output, and
    // that not both went is on standard error, with the code for it.
    let args = ["move", "L-3@1", "L-4@1", "--to", "team"];
    let moved = decide(&home, &args, "", &thread);
    assert_eq!(moved.code, 1, "{}", moved.stdout);
    assert!(
        moved
            .stdout
            .contains("Decision D-3, moved from L-3: Which log?"),
        "{}",
        moved.stdout
    );
    assert!(
        moved.stdout.contains("L-4 was not moved."),
        "{}",
        moved.stdout
    );
    assert!(
        moved.stderr.starts_with("error: 1 of 2"),
        "{}",
        moved.stderr
    );
    let now = held(&service);
    assert_eq!(now.len(), before + 1);
    let mark = now.last().unwrap().moved_by_agent.as_ref().unwrap();
    assert_eq!(mark.from.as_str(), "L-3");
    assert_eq!(mark.computer.as_deref(), Some("decide on a test"));
    assert_eq!(mark.thread.as_ref().unwrap().as_str(), "thr_e2e");
    assert!(now.iter().all(|one| one.question != "Which fix first?"));
    let again = decide(
        &home,
        &["--json", "move", "L-3@1", "--to", "team"],
        "",
        &thread,
    );
    assert_eq!(again.code, 0, "{}", again.stdout);
    assert_eq!(again.json()["alreadyMoved"], 1);
    assert_eq!(held(&service).len(), before + 1);

    let status = decide(&home, &["status", "--json"], "", &[]).json();
    assert_eq!(status["state"], "connected");
    assert_eq!(status["device"]["kind"], "agent");
    assert_eq!(status["tokenFrom"], "the file agent-token");
    assert!(!status.to_string().contains(&token));

    // The service goes away. Reading the team's decisions fails with
    // code 2; this computer's still answer; a team filing is queued.
    service.stop();
    let away = decide(&home, &["read", "D-1"], "", &[]);
    assert_eq!(away.code, 2, "{}", away.stderr);
    let away = decide(&home, &["epic", "find", "--item", "D-1"], "", &[]);
    assert_eq!(away.code, 2, "{}", away.stderr);
    assert!(
        away.stderr.contains("kept only in the team's register"),
        "{}",
        away.stderr
    );
    assert_eq!(decide(&home, &["read", "L-1"], "", &[]).code, 0);
    let other = FILING.replace("Which host should the service run on?", "Which region?");
    let queued = decide(&home, &["--json", "file", "--team"], &other, &thread);
    assert_eq!(queued.code, 0, "{}", queued.stdout);
    assert_eq!(queued.json()["queued"], true);
    assert_eq!(queued.json()["filed"], false);
    let status = decide(&home, &["status", "--json"], "", &[]).json();
    assert_eq!(status["state"], "unreachable");
    assert_eq!(status["outboxWaiting"], 1);
    let flush = decide(&home, &["flush", "--json"], "", &[]);
    assert_eq!(flush.code, 0);
    assert_eq!(flush.json()["waiting"], 1);
    // The outbox is a file: another run of the program still has it.
    assert_eq!(
        decide(&home, &["status", "--json"], "", &[]).json()["outboxWaiting"],
        1
    );
}

#[test]
fn should_serve_mcp_on_standard_input_and_output() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("decisions");
    assert_eq!(decide(&home, &["setup", "--login", "sam"], "", &[]).code, 0);
    let messages = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "decisions_file",
            "arguments": {
                "filing": serde_json::from_str::<Value>(FILING).unwrap(),
                "visibility": "local"
            }
        }}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "decisions_read", "arguments": {"id": "L-1"}
        }}),
    ];
    let input: String = messages
        .iter()
        .map(|message| format!("{message}\n"))
        .collect();
    let ran = decide(&home, &["mcp"], &input, &[("T3CODE_THREAD_ID", "thr_mcp")]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    // Standard output holds only protocol messages, one per line.
    let answers: Vec<Value> = ran
        .stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(answers.len(), 4);
    assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(answers[1]["result"]["tools"].as_array().unwrap().len(), 33);
    assert_eq!(answers[2]["result"]["structuredContent"]["id"], "L-1");
    assert_eq!(answers[2]["result"]["isError"], false);
    assert_eq!(
        answers[3]["result"]["structuredContent"]["decision"]["decision"]["filedBy"]["thread"],
        "thr_mcp"
    );
    assert_eq!(ran.stderr, "");
}

#[test]
fn should_print_help_a_guide_and_schemas_without_being_set_up() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("nothing-here");
    let help = decide(&home, &["--help"], "", &[]);
    assert_eq!(help.code, 0);
    assert!(help.stdout.contains("Exit codes:"), "{}", help.stdout);
    for command in [
        "setup",
        "find",
        "file",
        "read",
        "list",
        "update",
        "comment",
        "draft",
        "expectation",
        "question",
        "epic",
        "category",
        "team",
        "mcp",
    ] {
        assert!(
            help.stdout.contains(&format!("\n  {command} ")),
            "{command}"
        );
    }
    let guide = decide(&home, &["guide"], "", &[]);
    assert_eq!(guide.code, 0);
    assert!(guide.stdout.starts_with("Filing a decision\n"));
    let schema = decide(&home, &["schema", "filing"], "", &[]);
    assert_eq!(schema.code, 0);
    assert_eq!(schema.json()["title"], "Filing (version 1)");
    let example = decide(&home, &["example", "filing"], "", &[]);
    assert_eq!(example.code, 0);
    assert!(example.json()["options"].as_array().unwrap().len() >= 3);
    // Nothing was created by any of that.
    assert!(!home.exists());
    // A command line that cannot be read: code 3, as JSON when asked.
    let bad = decide(&home, &["--json", "nonsense"], "", &[]);
    assert_eq!(bad.code, 3);
    assert_eq!(bad.json()["error"]["kind"], "badInput");
    let bad = decide(&home, &["nonsense"], "", &[]);
    assert_eq!(bad.code, 3);
    assert!(bad.stderr.starts_with("error: "), "{}", bad.stderr);
}
