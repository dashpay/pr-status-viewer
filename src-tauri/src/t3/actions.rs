//! Acting in T3 Code, for the decisions runner: start a thread, send a
//! message to one, ask one to hand in data, and read how a thread it
//! started is doing.
//!
//! Everything goes through T3 Code's own `t3` command and through the one
//! gate in [`super::cli`]. The three acting calls take an [`ActPermit`],
//! which only the runner can make and only while "This computer carries out
//! decisions" is on. Behind [`T3Actions`] so the runner is tested on a
//! fake: a real `t3 thread start` or `t3 thread send` is never run from
//! tests, examples or scripts.
//!
//! What the command prints is not ours. This was measured on one small real
//! thread (T3 Code 0.1.12 nightly, 16 December 2026):
//!
//! - `thread start <project> - --output-schema <file> --wait --json` prints
//!   one document and exits 0: `{"threadId", "runId", "status":
//!   "completed", "reply", "error": null, "output": {...}}`. With `--wait
//!   --json` the data the thread handed in against the schema is `output`.
//!   `reply`, its final message, is prose ABOUT the submission
//!   (`Submitted: ...`), not the data: the model hands the data in through
//!   a tool, and a large one may not be repeated in the reply at all.
//! - `thread send <thread> - --json` (without `--wait`) prints
//!   `{"threadId", "link", "messageId", "runId", "status": "starting",
//!   "delivery"}` and returns at once.
//! - `thread show <thread> --json --messages N` prints `{"thread": {...},
//!   "messages": [{"role", "runId", "text"}], "error": null}`, and no
//!   `output` anywhere. `thread` has, among others, `threadId`, `status`
//!   (`completed` once the run has finished), `latestRunId`, `activeRunId`
//!   (null when nothing runs) and `pendingRequestCount`.
//! - A thread id has a colon in it (`mcp:<uuid>`), and a run id several.
//!
//! This was read, not measured:
//!
//! - From the help of `thread send`: it takes `--output-schema <file>` and
//!   `--wait` too ("The agent must return data matching it; --wait --json
//!   prints it as `output`"), and with `--wait` it "Exits 1 if the run
//!   fails and 2 if it waits for an answer".
//! - From the command's code (November 2026): `thread start --json` without
//!   `--wait` prints the launch as `{"threadId", "projectId", "runId"}`,
//!   and a thread's `status` is `idle` or a run status (`preparing`,
//!   `queued`, `starting`, `running`, `waiting`, `completed`,
//!   `interrupted`, `failed`, `cancelled`, `rolled_back`).
//!
//! The parsers below are tolerant all the same: any surprise means "could
//! not tell", never a crash.

use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::cli::ActPermit;

/// What a new thread is started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRequest {
    /// The T3 project: its folder, a path inside it, or its id.
    pub project: String,
    pub title: String,
    /// The T3 Code provider instance, such as `claudeAgent`.
    pub provider: String,
    pub model: String,
    /// The model's `effort` option: `low`, `medium`, `high` or `xhigh`.
    pub effort: String,
    /// The branch, tag or commit the thread's new worktree is based on.
    pub worktree: String,
    /// A file holding the JSON Schema the thread's answer must match.
    pub output_schema: Option<PathBuf>,
    /// The thread's first message. Sent on standard input.
    pub message: String,
}

/// How a thread the runner started is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadState {
    /// A run is in flight, or about to be, or the thread waits on work it
    /// started itself.
    Running,
    /// Its latest run completed and nothing runs. `output` is the JSON
    /// object found in its final message, when there is one. That is only a
    /// candidate for the data the thread was asked for: `thread show` never
    /// prints that data itself, and the final message need not repeat it.
    Finished { output: Option<Value> },
    /// Its latest run failed, was cancelled or was interrupted.
    Failed { reason: Option<String> },
    /// It stopped to ask the user something.
    WaitingForUser,
}

/// Why an acting call did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActFailure {
    /// One plain sentence. Never the message that was to be sent.
    pub message: String,
    /// True when T3 Code may have carried the call out all the same: it
    /// gave no answer in time, or an answer that could not be read, or the
    /// message went out and what it was sent for did not come of it. Such a
    /// call must not be tried again by itself: it could start a second
    /// thread or send a message twice.
    pub may_have_happened: bool,
}

impl ActFailure {
    pub fn not_done(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            may_have_happened: false,
        }
    }

    pub fn unclear(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            may_have_happened: true,
        }
    }
}

/// T3 Code as the decisions runner uses it.
pub trait T3Actions: Send + Sync + 'static {
    /// Starts a thread and answers with its id. Costs money: only the
    /// runner calls it, for a grading job it claimed, a start the person
    /// confirmed, or a question the person asked to have prepared as a
    /// decision.
    fn start_thread(
        &self,
        permit: &ActPermit,
        request: StartRequest,
    ) -> impl Future<Output = Result<String, ActFailure>> + Send;
    /// Sends `text` to `thread`. A busy thread gets it as its next turn.
    fn send_message(
        &self,
        permit: &ActPermit,
        thread: &str,
        text: &str,
    ) -> impl Future<Output = Result<(), ActFailure>> + Send;
    /// Sends `text` to `thread`, waits for the run it starts, and answers
    /// with the data that run handed in against the JSON Schema in
    /// `schema_file`. Starts a run, which costs money, and the message is
    /// sent whatever becomes of the wait: never call it twice for one need.
    /// Gives up after `timeout` ([`REQUEST_OUTPUT_TIMEOUT`] unless there is
    /// a reason for another), and then the outcome is unclear.
    fn request_output(
        &self,
        permit: &ActPermit,
        thread: &str,
        schema_file: &Path,
        text: &str,
        timeout: Duration,
    ) -> impl Future<Output = Result<Value, ActFailure>> + Send;
    /// How `thread` is doing. Read-only. `Err` when it could not be told.
    fn thread_state(
        &self,
        thread: &str,
    ) -> impl Future<Output = Result<ThreadState, String>> + Send;
}

/// The thread id in what `t3 thread start --json` printed (the launch, as
/// `{"threadId": ...}`). `None` when it is not there.
pub fn parse_started(stdout: &str) -> Option<String> {
    let value: Value = serde_json::from_str(stdout.trim()).ok()?;
    let id = value.get("threadId")?.as_str()?.trim();
    usable_thread_id(id).then(|| id.to_owned())
}

/// A thread id the register can keep: no spaces, no `/`, not too long.
fn usable_thread_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '/')
}

/// How long [`T3Actions::request_output`] waits for the run it starts,
/// unless told otherwise. Handing in again what a thread already worked
/// out is one short turn; a quarter of an hour leaves room for a slow
/// provider without holding a grading job for long.
pub const REQUEST_OUTPUT_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The exit status of `thread send --wait` when the run failed.
const EXIT_RUN_FAILED: i32 = 1;
/// The exit status of `thread send --wait` when the thread stopped to ask
/// the user something.
const EXIT_WAITS_FOR_ANSWER: i32 = 2;

/// Statuses of a thread whose run is in flight or about to be. `waiting` is
/// here too: the turn ended while the thread waits on work it started (a
/// build, a watch), and it resumes by itself. A thread that waits for the
/// user is told apart by its pending request count, before this is read.
const RUNNING_STATUSES: &[&str] = &["preparing", "queued", "starting", "running", "waiting"];
const FAILED_STATUSES: &[&str] = &["failed", "cancelled", "interrupted", "rolled_back"];

/// How the thread in what `t3 thread show <thread> --json` printed is
/// doing. `None` when it could not be told: not JSON, no `thread`, a
/// status this build does not know, or a field of another kind than the
/// one measured.
///
/// In this order: a thread with a pending request waits for the user
/// (`pendingRequestCount > 0`); one with an active run is running
/// (`activeRunId` not null), whatever the status of its latest finished run
/// says; and `status == "completed"` with `activeRunId` null is finished.
/// An `activeRunId` that is not there at all is read as null.
pub fn parse_thread_show(stdout: &str) -> Option<ThreadState> {
    let value: Value = serde_json::from_str(stdout.trim()).ok()?;
    let thread = value.get("thread")?.as_object()?;
    let status = thread.get("status")?.as_str()?.trim().to_ascii_lowercase();
    let asks = thread
        .get("pendingRequestCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if asks > 0 {
        return Some(ThreadState::WaitingForUser);
    }
    match thread.get("activeRunId") {
        None | Some(Value::Null) => {}
        Some(Value::String(_)) => return Some(ThreadState::Running),
        Some(_) => return None,
    }
    if RUNNING_STATUSES.contains(&status.as_str()) {
        return Some(ThreadState::Running);
    }
    if FAILED_STATUSES.contains(&status.as_str()) {
        let reason = value
            .get("error")
            .and_then(Value::as_str)
            .map(one_line)
            .filter(|reason| !reason.is_empty());
        return Some(ThreadState::Failed { reason });
    }
    let latest_run = thread.get("latestRunId").and_then(Value::as_str);
    match status.as_str() {
        "completed" => Some(ThreadState::Finished {
            output: structured_output(&value, latest_run),
        }),
        // A thread with no run yet has not started: the launch is on its way.
        "idle" if latest_run.is_none() => Some(ThreadState::Running),
        "idle" => Some(ThreadState::Finished {
            output: structured_output(&value, latest_run),
        }),
        _ => None,
    }
}

/// The JSON object in the final message of the thread's latest run, in
/// what `thread show --json` printed.
///
/// `thread show` prints the thread, its latest messages and its last
/// error, and never the data a run handed in against its `--output-schema`:
/// only a call that waits for the run prints that, as `output`
/// ([`parse_waited_run`]). The runner does not wait for a grading: it takes
/// far longer than a command may hang, and must survive a restart of the
/// app. So this reads the last assistant message of the latest run instead,
/// which costs nothing, and finds the JSON object in its text
/// ([`json_object_in`]). The grader's brief asks for the report there as
/// well, but the final message is prose about the submission and may leave
/// the report out, so `None`, or an object that is not the report, is an
/// ordinary outcome: the runner then asks the thread once to hand the
/// report in again ([`T3Actions::request_output`]).
///
/// Whatever is found is only a candidate: the runner reads it as core's
/// `GradingReport` and checks it against the decision before using it.
pub fn structured_output(shown: &Value, latest_run: Option<&str>) -> Option<Value> {
    let messages = shown.get("messages")?.as_array()?;
    let last = messages.iter().rev().find(|message| {
        message.get("role").and_then(Value::as_str) == Some("assistant")
            && match (latest_run, message.get("runId").and_then(Value::as_str)) {
                (Some(latest), Some(run)) => latest == run,
                _ => true,
            }
    })?;
    json_object_in(last.get("text")?.as_str()?)
}

/// The JSON object in `text`, looked for where a model puts one: the whole
/// text; else the last fenced block that is one; else everything from the
/// first `{` to the last `}`. A grader that adds a sentence around its
/// report is still read, and so is the measured reply, which has the object
/// between single backticks after `Submitted:`.
fn json_object_in(text: &str) -> Option<Value> {
    let parse = |candidate: &str| {
        serde_json::from_str::<Value>(candidate.trim())
            .ok()
            .filter(Value::is_object)
    };
    if let Some(value) = parse(text) {
        return Some(value);
    }
    // Between fences: every second piece. A fence's language tag ends at
    // the first line break.
    let fenced = text
        .split("```")
        .skip(1)
        .step_by(2)
        .filter_map(|block| {
            let body = match block.split_once('\n') {
                Some((tag, body)) if tag.trim().chars().all(|c| c.is_ascii_alphanumeric()) => body,
                _ => block,
            };
            parse(body)
        })
        .last();
    if fenced.is_some() {
        return fenced;
    }
    let (first, last) = (text.find('{')?, text.rfind('}')?);
    (first < last).then(|| parse(&text[first..=last])).flatten()
}

fn one_line(text: &str) -> String {
    const MOST: usize = 300;
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > MOST {
        let mut cut: String = flat.chars().take(MOST).collect();
        cut.push_str("...");
        cut
    } else {
        flat
    }
}

/// The data in the answer of a call that waited for a run: `t3 thread send
/// <thread> - --output-schema <file> --wait --json`, which prints one
/// document, `{"threadId", "runId", "status", "reply", "error", "output"}`,
/// and exits 0 when the run completed, 1 when it failed and 2 when the
/// thread stopped to ask the user something.
///
/// `exit` is the command's exit status (`None` when a signal ended it) and
/// `printed` its standard output. `Ok` is `output`, and only when the
/// command exited 0, `status` is `completed`, `error` is null and `output`
/// is a JSON object. Everything else is a failure with one plain sentence:
/// T3 Code's own `error` when it gave one. Every such failure "may have
/// happened": the command ran to its end, so the message reached the
/// thread, and sending it again would be a second message.
pub fn parse_waited_run(exit: Option<i32>, printed: &str) -> Result<Value, ActFailure> {
    let answer: Option<Value> = serde_json::from_str(printed.trim()).ok();
    let field = |name: &str| answer.as_ref().and_then(|answer| answer.get(name));
    if exit == Some(EXIT_WAITS_FOR_ANSWER) {
        return Err(ActFailure::unclear(
            "The thread is waiting for an answer, so it handed nothing in.",
        ));
    }
    let error = field("error")
        .filter(|error| !error.is_null())
        .map(|error| match error.as_str() {
            Some(text) => one_line(text),
            None => one_line(&error.to_string()),
        });
    if let Some(error) = error {
        return Err(ActFailure::unclear(format!(
            "The thread's run failed: {error}"
        )));
    }
    if exit == Some(EXIT_RUN_FAILED) {
        return Err(ActFailure::unclear(
            "The thread's run failed, and T3 Code did not say why.",
        ));
    }
    if exit != Some(0) {
        return Err(ActFailure::unclear(
            "T3 Code's t3 command stopped before it said what the thread handed in.",
        ));
    }
    let completed = field("status")
        .and_then(Value::as_str)
        .is_some_and(|status| status.trim().eq_ignore_ascii_case("completed"));
    match field("output") {
        Some(output) if completed && output.is_object() => Ok(output.clone()),
        _ => Err(ActFailure::unclear(
            "The thread's run ended without handing in the data it was asked for.",
        )),
    }
}

/// The arguments of the `t3 thread send` that asks `thread` for data, after
/// the two words of the subcommand: the thread, `-` (the message comes on
/// standard input), the schema the data must match, and `--wait --json` so
/// that the data is printed as `output`.
pub fn request_output_args(thread: &str, schema_file: &Path) -> Vec<OsString> {
    vec![
        thread.into(),
        "-".into(),
        "--output-schema".into(),
        schema_file.as_os_str().to_owned(),
        "--wait".into(),
        "--json".into(),
    ]
}

/// The arguments of `t3 thread start` for `request`, after the two words of
/// the subcommand: the project, `-` (the message comes on standard input),
/// then the flags.
pub fn start_args(request: &StartRequest) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        request.project.clone().into(),
        "-".into(),
        "--title".into(),
        request.title.clone().into(),
        "--provider".into(),
        request.provider.clone().into(),
        "--model".into(),
        request.model.clone().into(),
        "--option".into(),
        format!("effort={}", request.effort).into(),
        "--worktree".into(),
        request.worktree.clone().into(),
    ];
    if let Some(schema) = &request.output_schema {
        args.push("--output-schema".into());
        args.push(schema.clone().into_os_string());
    }
    args.push("--json".into());
    args
}

/// What a start must hold before the command is run: nothing that the
/// command line would read as a flag, and nothing empty.
pub fn check_start(request: &StartRequest) -> Result<(), ActFailure> {
    let fields = [
        ("project", &request.project),
        ("title", &request.title),
        ("provider", &request.provider),
        ("model", &request.model),
        ("effort", &request.effort),
        ("base branch", &request.worktree),
    ];
    for (name, value) in fields {
        let value = value.trim();
        if value.is_empty() {
            return Err(ActFailure::not_done(format!(
                "The thread could not be started: its {name} is empty."
            )));
        }
        if value.starts_with('-') {
            return Err(ActFailure::not_done(format!(
                "The thread could not be started: its {name} starts with a dash."
            )));
        }
    }
    if request.message.trim().is_empty() {
        return Err(ActFailure::not_done(
            "The thread could not be started: its message is empty.",
        ));
    }
    Ok(())
}

#[cfg(not(mobile))]
pub use real::T3CliActions;

/// The real thing. Desktop only: a phone has no `t3` command and never
/// starts a process.
#[cfg(not(mobile))]
mod real {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use serde_json::Value;

    use super::{
        ActFailure, ActPermit, EXIT_RUN_FAILED, EXIT_WAITS_FOR_ANSWER, StartRequest, T3Actions,
        ThreadState, check_start, parse_started, parse_thread_show, parse_waited_run,
        request_output_args, start_args, usable_thread_id,
    };
    use crate::t3::cli::{self, Call, CallError, Subcommand, default_cli_path};

    /// Starting a thread makes its worktree first, which takes a while in a
    /// large repository.
    const START_TIMEOUT: Duration = Duration::from_secs(180);
    const SEND_TIMEOUT: Duration = Duration::from_secs(60);
    const SHOW_TIMEOUT: Duration = Duration::from_secs(20);
    /// The latest messages `thread show` is asked for: the final answer is
    /// the last one.
    const SHOWN_MESSAGES: &str = "4";

    /// T3 Code through its `t3` command.
    #[derive(Debug, Default)]
    pub struct T3CliActions {
        cli: Option<PathBuf>,
    }

    impl T3CliActions {
        /// The command where T3 Code installs it.
        pub fn new() -> Self {
            Self::default()
        }

        /// The command at this place instead.
        pub fn at(cli: PathBuf) -> Self {
            Self { cli: Some(cli) }
        }

        fn cli(&self) -> Result<PathBuf, String> {
            self.cli
                .clone()
                .or_else(default_cli_path)
                .filter(|path| path.is_file())
                .ok_or_else(|| "T3 Code's t3 command is not installed on this computer.".to_owned())
        }
    }

    fn failure(what: &str, error: CallError) -> ActFailure {
        match error {
            CallError::TimedOut(seconds) => ActFailure::unclear(format!(
                "T3 Code gave no answer within {seconds} seconds when asked to {what}. It may have done it all the same: look in T3 Code before trying again."
            )),
            CallError::NotPermitted(_) => ActFailure::not_done(format!(
                "PR Status did not {what}: \"This computer carries out decisions\" is off."
            )),
            CallError::NotStarted(why) => ActFailure::not_done(format!(
                "T3 Code's t3 command could not be started to {what}: {why}."
            )),
            // It ran to its end, and what it printed cannot be read: what
            // was asked for was done.
            CallError::Failed {
                exit: Some(0),
                said,
                ..
            } => ActFailure::unclear(format!(
                "T3 Code was asked to {what} and its answer could not be read ({said}). Look in T3 Code before trying again."
            )),
            CallError::Failed { said, .. } => {
                ActFailure::not_done(format!("T3 Code could not {what}: {said}"))
            }
        }
    }

    impl T3Actions for T3CliActions {
        async fn start_thread(
            &self,
            permit: &ActPermit,
            request: StartRequest,
        ) -> Result<String, ActFailure> {
            check_start(&request)?;
            let cli = self.cli().map_err(ActFailure::not_done)?;
            let call = Call {
                subcommand: Subcommand::ThreadStart,
                args: start_args(&request),
                stdin: Some(&request.message),
                timeout: START_TIMEOUT,
            };
            let printed = cli::run(&cli, call, Some(permit))
                .await
                .map_err(|e| failure("start the thread", e))?;
            parse_started(&printed).ok_or_else(|| {
                ActFailure::unclear(
                    "T3 Code started a thread but did not say which. Look in T3 Code before trying again.",
                )
            })
        }

        async fn send_message(
            &self,
            permit: &ActPermit,
            thread: &str,
            text: &str,
        ) -> Result<(), ActFailure> {
            if !usable_thread_id(thread) || thread.starts_with('-') {
                return Err(ActFailure::not_done(
                    "The message could not be sent: that is not a thread id.",
                ));
            }
            if text.trim().is_empty() {
                return Err(ActFailure::not_done(
                    "The message could not be sent: it is empty.",
                ));
            }
            let cli = self.cli().map_err(ActFailure::not_done)?;
            let call = Call {
                subcommand: Subcommand::ThreadSend,
                args: vec![thread.into(), "-".into(), "--json".into()],
                stdin: Some(text),
                timeout: SEND_TIMEOUT,
            };
            cli::run(&cli, call, Some(permit))
                .await
                .map(|_| ())
                .map_err(|e| failure("send the message", e))
        }

        async fn request_output(
            &self,
            permit: &ActPermit,
            thread: &str,
            schema_file: &Path,
            text: &str,
            timeout: Duration,
        ) -> Result<Value, ActFailure> {
            const WHAT: &str = "have the thread hand in its data";
            if !usable_thread_id(thread) || thread.starts_with('-') {
                return Err(ActFailure::not_done(
                    "The thread could not be asked for its data: that is not a thread id.",
                ));
            }
            if text.trim().is_empty() {
                return Err(ActFailure::not_done(
                    "The thread could not be asked for its data: the message is empty.",
                ));
            }
            if schema_file.as_os_str().as_encoded_bytes().first() == Some(&b'-') {
                return Err(ActFailure::not_done(
                    "The thread could not be asked for its data: the schema file's path starts with a dash.",
                ));
            }
            let cli = self.cli().map_err(ActFailure::not_done)?;
            let call = Call {
                subcommand: Subcommand::ThreadSend,
                args: request_output_args(thread, schema_file),
                stdin: Some(text),
                timeout,
            };
            match cli::run(&cli, call, Some(permit)).await {
                Ok(printed) => parse_waited_run(Some(0), &printed),
                // The two exit statuses that are an answer about the run.
                // A 1 with nothing printed is the command itself failing
                // (T3 Code not running, say): that is told below, in the
                // command's own words.
                Err(CallError::Failed { exit, printed, .. })
                    if exit == Some(EXIT_WAITS_FOR_ANSWER)
                        || (exit == Some(EXIT_RUN_FAILED) && !printed.trim().is_empty()) =>
                {
                    parse_waited_run(exit, &printed)
                }
                Err(error) => Err(failure(WHAT, error)),
            }
        }

        async fn thread_state(&self, thread: &str) -> Result<ThreadState, String> {
            if !usable_thread_id(thread) || thread.starts_with('-') {
                return Err("that is not a thread id".to_owned());
            }
            let cli = self.cli()?;
            let call = Call {
                subcommand: Subcommand::ThreadShow,
                args: vec![
                    thread.into(),
                    "--json".into(),
                    "--messages".into(),
                    SHOWN_MESSAGES.into(),
                ],
                stdin: None,
                timeout: SHOW_TIMEOUT,
            };
            let printed = cli::run(&cli, call, None)
                .await
                .map_err(|e| e.to_string())?;
            parse_thread_show(&printed)
                .ok_or_else(|| format!("its answer was not understood: {}", cli::excerpt(&printed)))
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    /// What `thread start ... --output-schema <file> --wait --json`
    /// printed for the one real thread the formats were measured on, byte
    /// for byte.
    const MEASURED_WAITED_RUN: &str = r#"{"threadId":"mcp:dead6979-2e01-4960-a073-a155825f2ebc","runId":"run:thread:mcp%3Adead6979-2e01-4960-a073-a155825f2ebc:ordinal:1","status":"completed","reply":"Submitted: `{\"ok\": true, \"note\": \"hello\"}`.","error":null,"output":{"ok":true,"note":"hello"}}"#;
    const MEASURED_THREAD: &str = "mcp:dead6979-2e01-4960-a073-a155825f2ebc";
    const MEASURED_RUN: &str = "run:thread:mcp%3Adead6979-2e01-4960-a073-a155825f2ebc:ordinal:1";

    fn shown(status: &str, extra: Value) -> String {
        let mut thread = json!({
            "threadId": "thr_1",
            "title": "Grade D-12",
            "status": status,
            "latestRunId": "run_2",
            "activeRunId": null,
            "pendingRequestCount": 0,
        });
        let mut whole = json!({ "messages": [], "error": null });
        for (key, value) in extra.as_object().cloned().unwrap_or_default() {
            if key == "thread" {
                for (k, v) in value.as_object().cloned().unwrap_or_default() {
                    thread[k] = v;
                }
            } else {
                whole[key] = value;
            }
        }
        whole["thread"] = thread;
        whole.to_string()
    }

    #[test]
    fn should_read_the_thread_id_of_a_launch() {
        assert_eq!(
            parse_started(r#"{"threadId":"thr_9","projectId":"p1","runId":"run_1"}"#).as_deref(),
            Some("thr_9")
        );
        // A queued launch has no run yet.
        assert_eq!(
            parse_started("  {\"threadId\":\"thr_9\",\"runId\":null}\n").as_deref(),
            Some("thr_9")
        );
        // A real id has a colon in it.
        assert_eq!(
            parse_started(MEASURED_WAITED_RUN).as_deref(),
            Some(MEASURED_THREAD)
        );
        for unreadable in [
            "",
            "thr_9",
            "[]",
            r#"{"thread":"thr_9"}"#,
            r#"{"threadId":7}"#,
            r#"{"threadId":""}"#,
            r#"{"threadId":"a b"}"#,
            r#"{"threadId":"a/b"}"#,
        ] {
            assert_eq!(parse_started(unreadable), None, "{unreadable}");
        }
    }

    #[test]
    fn should_take_the_output_of_the_measured_waited_run() {
        assert_eq!(
            parse_waited_run(Some(0), MEASURED_WAITED_RUN),
            Ok(json!({"ok": true, "note": "hello"}))
        );
        // The same with the line break a command ends its output with.
        assert_eq!(
            parse_waited_run(Some(0), &format!("{MEASURED_WAITED_RUN}\n")),
            Ok(json!({"ok": true, "note": "hello"}))
        );
    }

    #[test]
    fn should_say_why_a_waited_run_handed_nothing_in() {
        let answer = |change: Value| {
            let mut answer: Value = serde_json::from_str(MEASURED_WAITED_RUN).unwrap();
            for (key, value) in change.as_object().cloned().unwrap_or_default() {
                answer[key] = value;
            }
            answer.to_string()
        };
        let failed = answer(json!({
            "status": "failed", "error": "The provider\n  gave up.", "output": null
        }));
        let cases: Vec<(Option<i32>, String, &str)> = vec![
            // The run failed, and T3 Code said why.
            (
                Some(1),
                failed.clone(),
                "The thread's run failed: The provider gave up.",
            ),
            // An error is an error whatever the exit status says.
            (
                Some(0),
                failed,
                "The thread's run failed: The provider gave up.",
            ),
            (
                Some(0),
                answer(json!({"error": {"code": "E1"}})),
                "The thread's run failed: {\"code\":\"E1\"}",
            ),
            (
                Some(1),
                answer(json!({"status": "failed", "output": null})),
                "The thread's run failed, and T3 Code did not say why.",
            ),
            (
                Some(1),
                "not json".to_owned(),
                "The thread's run failed, and T3 Code did not say why.",
            ),
            // It stopped to ask the user something, whatever else it says.
            (
                Some(2),
                answer(json!({"status": "waiting", "output": null})),
                "The thread is waiting for an answer, so it handed nothing in.",
            ),
            (
                Some(2),
                String::new(),
                "The thread is waiting for an answer, so it handed nothing in.",
            ),
            // Completed, and no data that can be used.
            (
                Some(0),
                answer(json!({"output": null})),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                answer(json!({"output": [1, 2]})),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                answer(json!({"output": "{\"ok\": true}"})),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                answer(json!({"status": "running"})),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                r#"{"output":{"ok":true}}"#.to_owned(),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                String::new(),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            (
                Some(0),
                "[]".to_owned(),
                "The thread's run ended without handing in the data it was asked for.",
            ),
            // An exit status nobody promised, or none: output is not trusted.
            (
                Some(3),
                MEASURED_WAITED_RUN.to_owned(),
                "T3 Code's t3 command stopped before it said what the thread handed in.",
            ),
            (
                None,
                MEASURED_WAITED_RUN.to_owned(),
                "T3 Code's t3 command stopped before it said what the thread handed in.",
            ),
        ];
        for (exit, printed, sentence) in cases {
            let failure = parse_waited_run(exit, &printed).unwrap_err();
            assert_eq!(failure.message, sentence, "{exit:?} {printed}");
            // The message was sent in every one of them: never again.
            assert!(failure.may_have_happened, "{exit:?} {printed}");
        }
    }

    #[test]
    fn should_ask_a_thread_for_data_with_the_message_on_standard_input() {
        let args: Vec<String> =
            request_output_args(MEASURED_THREAD, Path::new("/cache/grading.schema.json"))
                .into_iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
        assert_eq!(
            args,
            vec![
                MEASURED_THREAD,
                "-",
                "--output-schema",
                "/cache/grading.schema.json",
                "--wait",
                "--json",
            ]
        );
        assert_eq!(REQUEST_OUTPUT_TIMEOUT, Duration::from_secs(900));
    }

    #[test]
    fn should_tell_a_running_thread_from_one_that_has_not_started() {
        for status in [
            "preparing",
            "queued",
            "starting",
            "running",
            "waiting",
            "RUNNING",
        ] {
            assert_eq!(
                parse_thread_show(&shown(status, json!({}))),
                Some(ThreadState::Running),
                "{status}"
            );
        }
        // Launched a moment ago: no run yet.
        assert_eq!(
            parse_thread_show(&shown("idle", json!({"thread": {"latestRunId": null}}))),
            Some(ThreadState::Running)
        );
    }

    #[test]
    fn should_call_a_thread_finished_only_when_nothing_runs_in_it() {
        // As measured: completed, and no active run.
        assert_eq!(
            parse_thread_show(&shown("completed", json!({}))),
            Some(ThreadState::Finished { output: None })
        );
        // A new run is in flight (a message sent to it after it finished):
        // the status of the run before says nothing about this one.
        for status in ["completed", "idle", "failed", "running"] {
            assert_eq!(
                parse_thread_show(&shown(status, json!({"thread": {"activeRunId": "run_3"}}))),
                Some(ThreadState::Running),
                "{status}"
            );
        }
        // An active run of a kind nobody measured: could not tell.
        for odd in [json!(7), json!(true), json!({"id": "run_3"}), json!([])] {
            assert_eq!(
                parse_thread_show(&shown("completed", json!({"thread": {"activeRunId": odd}}))),
                None,
                "{odd}"
            );
        }
        // A `t3` that does not print the field at all is read as before.
        let mut without: Value = serde_json::from_str(&shown("completed", json!({}))).unwrap();
        without["thread"]
            .as_object_mut()
            .unwrap()
            .remove("activeRunId");
        assert_eq!(
            parse_thread_show(&without.to_string()),
            Some(ThreadState::Finished { output: None })
        );
    }

    #[test]
    fn should_read_the_object_in_the_measured_reply_backticks_and_all() {
        let reply = serde_json::from_str::<Value>(MEASURED_WAITED_RUN).unwrap()["reply"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(reply, "Submitted: `{\"ok\": true, \"note\": \"hello\"}`.");
        // The shape `thread show --json --messages 5` printed for that
        // thread: no `output` anywhere, the reply as the last message.
        let shown = json!({
            "thread": {
                "threadId": MEASURED_THREAD,
                "projectId": "p_1",
                "title": "Format check",
                "status": "completed",
                "latestRunId": MEASURED_RUN,
                "activeRunId": null,
                "runCount": 1,
                "pendingRequestCount": 0,
                "pendingBackgroundTasks": [],
                "worktreePath": null,
                "branch": null,
                "pullRequests": [],
                "model": "claude-fable-5-2",
                "providerInstanceId": "claudeAgent_cliproxy",
            },
            "messages": [
                {"role": "user", "runId": MEASURED_RUN, "text": "Hand in ok and a note."},
                {"role": "assistant", "runId": MEASURED_RUN, "text": reply},
            ],
            "error": null,
        });
        assert_eq!(
            parse_thread_show(&shown.to_string()),
            Some(ThreadState::Finished {
                output: Some(json!({"ok": true, "note": "hello"}))
            })
        );
    }

    #[test]
    fn should_say_when_a_thread_waits_for_the_user_whatever_its_status() {
        for status in ["waiting", "running", "completed", "idle"] {
            assert_eq!(
                parse_thread_show(&shown(
                    status,
                    json!({"thread": {"pendingRequestCount": 1}})
                )),
                Some(ThreadState::WaitingForUser),
                "{status}"
            );
        }
    }

    #[test]
    fn should_read_a_failed_thread_with_its_reason_on_one_line() {
        assert_eq!(
            parse_thread_show(&shown(
                "failed",
                json!({"error": "The provider\n  gave up."})
            )),
            Some(ThreadState::Failed {
                reason: Some("The provider gave up.".to_owned())
            })
        );
        for status in ["cancelled", "interrupted", "rolled_back"] {
            assert_eq!(
                parse_thread_show(&shown(status, json!({}))),
                Some(ThreadState::Failed { reason: None }),
                "{status}"
            );
        }
    }

    #[test]
    fn should_read_the_report_from_the_final_message_of_the_latest_run() {
        let report = json!({"grades": [], "pick": {"option": "B", "reason": "Sooner."}});
        let messages = json!([
            {"role": "assistant", "runId": "run_1", "text": "{\"old\": true}"},
            {"role": "user", "runId": "run_2", "text": "Grade it."},
            {"role": "assistant", "runId": "run_2", "text": report.to_string()},
        ]);
        assert_eq!(
            parse_thread_show(&shown("completed", json!({"messages": messages}))),
            Some(ThreadState::Finished {
                output: Some(report.clone())
            })
        );
        // The same inside one fenced block.
        let fenced = json!([
            {"role": "assistant", "runId": "run_2", "text": format!("```json\n{report}\n```")},
        ]);
        assert_eq!(
            parse_thread_show(&shown("idle", json!({"messages": fenced}))),
            Some(ThreadState::Finished {
                output: Some(report.clone())
            })
        );
        // `thread show` prints no `output`. One that turned up there would
        // be of a format nobody measured: the message is what is read.
        let direct = json!({"output": {"direct": 1}, "messages": [
            {"role": "assistant", "runId": "run_2", "text": report.to_string()},
        ]});
        assert_eq!(
            parse_thread_show(&shown("completed", direct)),
            Some(ThreadState::Finished {
                output: Some(report)
            })
        );
    }

    #[test]
    fn should_still_find_the_report_when_the_grader_wrote_around_it() {
        let report = json!({"grades": [], "pick": {"option": "B", "reason": "Use {braces}."}});
        for text in [
            format!("Here is the report:\n{report}"),
            format!("```json\n{report}\n```\nDone."),
            format!("Notes:\n```\nnot json\n```\nThe report:\n```json\n{report}\n```"),
            format!("{report}\n\nThat is my grading."),
        ] {
            let messages = json!([{"role": "assistant", "runId": "run_2", "text": text}]);
            assert_eq!(
                parse_thread_show(&shown("completed", json!({"messages": messages}))),
                Some(ThreadState::Finished {
                    output: Some(report.clone())
                }),
                "{text}"
            );
        }
    }

    #[test]
    fn should_find_no_report_where_there_is_none() {
        for text in [
            "[1, 2]",
            "Done.",
            "",
            "I could not finish: the build { failed }.",
            "```json\n[1]\n```",
        ] {
            let messages = json!([{"role": "assistant", "runId": "run_2", "text": text}]);
            assert_eq!(
                parse_thread_show(&shown("completed", json!({"messages": messages}))),
                Some(ThreadState::Finished { output: None }),
                "{text}"
            );
        }
        // The last message of an earlier run is not this run's answer.
        let report = json!({"grades": []}).to_string();
        let stale = json!([{"role": "assistant", "runId": "run_1", "text": report}]);
        assert_eq!(
            parse_thread_show(&shown("completed", json!({"messages": stale}))),
            Some(ThreadState::Finished { output: None })
        );
        assert_eq!(
            parse_thread_show(&shown("completed", json!({}))),
            Some(ThreadState::Finished { output: None })
        );
    }

    #[test]
    fn should_not_guess_at_output_it_cannot_read() {
        for unreadable in [
            String::new(),
            "No running T3 Code server uses /Users/x/.t3.".to_owned(),
            "[]".to_owned(),
            r#"{"messages":[]}"#.to_owned(),
            r#"{"thread":"thr_1"}"#.to_owned(),
            r#"{"thread":{"threadId":"thr_1"}}"#.to_owned(),
            shown("some_new_status", json!({})),
        ] {
            assert_eq!(parse_thread_show(&unreadable), None, "{unreadable}");
        }
    }

    fn request() -> StartRequest {
        StartRequest {
            project: "/Users/sam/src/platform".into(),
            title: "Grade D-12: Which host?".into(),
            provider: "claudeAgent".into(),
            model: "claude-fable-5-2".into(),
            effort: "high".into(),
            worktree: "origin/v5.1-dev".into(),
            output_schema: Some(PathBuf::from("/cache/grading.schema.json")),
            message: "The whole brief, which never goes on the command line.".into(),
        }
    }

    #[test]
    fn should_build_the_start_with_the_message_on_standard_input() {
        let args: Vec<String> = start_args(&request())
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "/Users/sam/src/platform",
                "-",
                "--title",
                "Grade D-12: Which host?",
                "--provider",
                "claudeAgent",
                "--model",
                "claude-fable-5-2",
                "--option",
                "effort=high",
                "--worktree",
                "origin/v5.1-dev",
                "--output-schema",
                "/cache/grading.schema.json",
                "--json",
            ]
        );
        assert!(!args.iter().any(|arg| arg.contains("whole brief")));
        // It never waits for the run, and never asks for a generated title.
        assert!(!args.iter().any(|arg| arg == "--wait"));

        let mut plain = request();
        plain.output_schema = None;
        assert!(
            !start_args(&plain)
                .iter()
                .any(|arg| arg == "--output-schema")
        );
    }

    #[test]
    fn should_refuse_a_start_the_command_line_would_misread() {
        assert!(check_start(&request()).is_ok());
        let mut dashed = request();
        dashed.worktree = "--branch".into();
        let refused = check_start(&dashed).unwrap_err();
        assert!(!refused.may_have_happened);
        assert!(
            refused.message.contains("base branch"),
            "{}",
            refused.message
        );
        let mut empty = request();
        empty.project = "  ".into();
        assert!(check_start(&empty).is_err());
        let mut silent = request();
        silent.message = "\n".into();
        assert!(check_start(&silent).is_err());
    }
}
