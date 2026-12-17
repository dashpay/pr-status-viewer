//! `decide mcp`: the tool as an MCP server on standard input and output,
//! for an agent that calls tools instead of running commands.
//!
//! It is JSON-RPC 2.0, one message per line, written by hand like the
//! app's own MCP client: `initialize`, `notifications/initialized`,
//! `ping`, `tools/list` and `tools/call`. Each tool does what the command
//! of the same name does, through the same code. No tool answers a
//! decision. Standard output carries only messages; anything else goes to
//! standard error.

use decisions_core::decision::Visibility;
use decisions_core::edit::FieldChange;
use decisions_core::ids::{DecisionId, IdempotencyKey, Login, Repo, ThreadId};
use decisions_core::link::{Direction, NewLink};
use decisions_core::schema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::app::{App, ListArgs, Outcome, comment_kind, guide_output, parse_filing};
use crate::links::{EpicFlags, parse_on, parse_target};
use crate::output::Failure;

/// The version of the protocol this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Earlier versions a client may ask for and get: nothing this server
/// offers differs between them.
const ALSO_SPOKEN: [&str; 2] = ["2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// One tool as `tools/list` describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// Its name.
    pub name: &'static str,
    /// What it does, for the agent that chooses a tool.
    pub description: &'static str,
    /// The JSON Schema of its arguments.
    pub input_schema: Value,
}

/// A schema from core as the schema of one property: without what only a
/// whole document carries. Its definitions are handed back to be put at
/// the top of the tool's schema, where its references point.
fn embedded(schema: Value) -> (Value, Map<String, Value>) {
    let Value::Object(mut object) = schema else {
        return (schema, Map::new());
    };
    object.remove("$schema");
    object.remove("title");
    let definitions = match object.remove("$defs") {
        Some(Value::Object(definitions)) => definitions,
        _ => Map::new(),
    };
    (Value::Object(object), definitions)
}

/// The schema of a tool's arguments: an object with these properties.
/// Properties that embed one of core's schemas bring its definitions.
fn arguments(
    properties: Vec<(&str, Value)>,
    required: &[&str],
    embed: Vec<(&str, Value)>,
) -> Value {
    let mut all = Map::new();
    let mut definitions = Map::new();
    for (name, property) in properties {
        all.insert(name.to_owned(), property);
    }
    for (name, schema) in embed {
        let (mut property, held) = embedded(schema);
        // A list has no description of its own to bring.
        if let Some(object) = property.as_object_mut()
            && !object.contains_key("description")
        {
            object.insert(
                "description".to_owned(),
                json!("The fields to set, each as {\"field\": <name>, \"value\": <new value>}. All are applied, or none."),
            );
        }
        all.insert(name.to_owned(), property);
        definitions.extend(held);
    }
    let mut schema = json!({
        "type": "object",
        "properties": all,
        "required": required,
        "additionalProperties": false,
    });
    if !definitions.is_empty() {
        schema["$defs"] = Value::Object(definitions);
    }
    schema
}

fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn flag(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

fn id_property() -> Value {
    text("The decision's id, such as D-12 (in the team's register) or L-3 (on this computer only).")
}

fn visibility_property() -> Value {
    json!({
        "type": "string",
        "enum": ["team", "restricted"],
        "description": "Who may see it. `restricted` keeps it on this computer only: use it for anything that touches a finding that is not public. `team` sends it to the team's register. When you cannot tell, leave it out or say `restricted`: without this, the filing's own `visibility` is used, and without that it is restricted.",
    })
}

fn key_property() -> Value {
    text(
        "The key to file under, 8 to 128 letters, digits, `.`, `_`, `:` or `-`. Leave it out: the key is then worked out from your thread and the question, so filing the same question again gives the same decision.",
    )
}

/// Every tool the server offers.
pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "decisions_find",
            description: "Look for decisions like the one you are about to file, in the team's register and on this computer. Always call this before decisions_file, with includeClosed true, so the same question is not filed twice and one that was already answered is not asked again.",
            input_schema: arguments(
                vec![
                    ("text", text("A few words of the question.")),
                    (
                        "project",
                        text("Only decisions about this repository, as owner/name."),
                    ),
                    (
                        "includeClosed",
                        flag(
                            "Also look among decisions that are answered or closed. Off when left out.",
                        ),
                    ),
                ],
                &["text"],
                vec![],
            ),
        },
        Tool {
            name: "decisions_file",
            description: "File a decision that is the person's to take, not yours. Give every real option with its pros and cons, what waits on the answer, your own pick with the reason, and the commits you read. Then put the returned `link` line in your last message and end your turn: do not wait for the answer. You cannot answer a decision.",
            input_schema: arguments(
                vec![
                    ("visibility", visibility_property()),
                    ("key", key_property()),
                ],
                &["filing"],
                vec![("filing", schema::filing_schema())],
            ),
        },
        Tool {
            name: "decisions_read",
            description: "Read one decision in full: its options, picks, links, status and, once its decider has answered, the answer.",
            input_schema: arguments(vec![("id", id_property())], &["id"], vec![]),
        },
        Tool {
            name: "decisions_list",
            description: "List decisions from the team's register and this computer, most important first. Open ones unless `status` says otherwise.",
            input_schema: arguments(
                vec![
                    (
                        "needsMe",
                        flag(
                            "Only the decisions that wait for the answer of the person you work for.",
                        ),
                    ),
                    (
                        "status",
                        text(
                            "Only these statuses, with commas, from: draft, grading, needsYou, decided, carriedOut, done, deferred, withdrawn, replaced, notADecision.",
                        ),
                    ),
                    (
                        "project",
                        text("Only decisions about this repository, as owner/name."),
                    ),
                    (
                        "decider",
                        text("Only decisions for this decider, a GitHub login."),
                    ),
                    (
                        "mine",
                        flag("Only decisions that are for the person you work for to answer."),
                    ),
                    (
                        "limit",
                        json!({"type": "integer", "minimum": 1, "maximum": 200, "description": "How many to return."}),
                    ),
                    (
                        "cursor",
                        text("Where the page starts: the `nextCursor` of the page before."),
                    ),
                ],
                &[],
                vec![],
            ),
        },
        Tool {
            name: "decisions_update",
            description: "Change fields of a decision you filed or describe: the question, why it matters, the project, the area, your pick, the linked decisions, where its facts were read, the due date, the \"cannot be undone\" mark. The decider and the importance are a person's to change and are refused.",
            input_schema: arguments(
                vec![("id", id_property())],
                &["id", "changes"],
                vec![("changes", schema::field_changes_schema())],
            ),
        },
        Tool {
            name: "decisions_add_option",
            description: "Add an option to a decision that is still open, for example one the filing missed. Give its pros and its cons.",
            input_schema: arguments(
                vec![("id", id_property())],
                &["id", "option"],
                vec![("option", schema::option_schema())],
            ),
        },
        Tool {
            name: "decisions_add_link",
            description: "Link a decision to what waits on it (a pull request, an issue, an epic, a thread, a question card, work not started, another decision), or to what it waits on. Give `target` in the short form, or `link` in full.",
            input_schema: arguments(
                vec![
                    ("id", id_property()),
                    (
                        "target",
                        text(
                            "What to link, in the short form: owner/name#123 (a pull request), issue:owner/name#123, a GitHub address, epic:owner/name#123, thread:<id>, card:<thread>/<card>, or decision:<id>.",
                        ),
                    ),
                    (
                        "blockedBy",
                        flag(
                            "With `target`: the decision waits on the target, not the other way round.",
                        ),
                    ),
                    (
                        "on",
                        json!({
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "With `target`: what happens to it per option, each as <option>=run, <option>=run:<text> or <option>=skip.",
                        }),
                    ),
                    (
                        "release",
                        flag("With an epic `target`: it is a release epic."),
                    ),
                    (
                        "nextStep",
                        flag("With an epic `target`: the decision holds up its next step."),
                    ),
                ],
                &["id"],
                vec![("link", schema::link_schema())],
            ),
        },
        Tool {
            name: "decisions_comment",
            description: "Comment on a decision. The comment joins its history. Use it to add a fact you measured or read, not to answer.",
            input_schema: arguments(
                vec![
                    ("id", id_property()),
                    ("text", text("The comment, in plain words.")),
                    (
                        "reply",
                        flag(
                            "True only when you graded this decision and the comment is your reply to a question its decider asked you. It then shows under that question.",
                        ),
                    ),
                ],
                &["id", "text"],
                vec![],
            ),
        },
        Tool {
            name: "decisions_draft",
            description: "Put a draft in the person's inbox: a decision you found written as prose at the end of a thread's turn. The person confirms it into a decision or dismisses it. For a sweeper, not for a decision of your own: file that with decisions_file.",
            input_schema: arguments(
                vec![
                    (
                        "thread",
                        text("The id of the thread whose message it was found in."),
                    ),
                    (
                        "quote",
                        text("The text it was found in, quoted as written."),
                    ),
                    ("visibility", visibility_property()),
                    ("key", key_property()),
                ],
                &["thread", "quote", "filing"],
                vec![("filing", schema::filing_schema())],
            ),
        },
        Tool {
            name: "decisions_guide",
            description: "When to file a decision and when not to, how to file one well, when to keep it restricted, and what to do after filing. Read it once before the first filing.",
            input_schema: arguments(vec![], &[], vec![]),
        },
    ]
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FindArgs {
    text: String,
    project: Option<Repo>,
    #[serde(default)]
    include_closed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileArgs {
    filing: Value,
    visibility: Option<Visibility>,
    key: Option<IdempotencyKey>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdArgs {
    id: DecisionId,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListToolArgs {
    #[serde(default)]
    needs_me: bool,
    status: Option<String>,
    project: Option<Repo>,
    decider: Option<Login>,
    #[serde(default)]
    mine: bool,
    limit: Option<u32>,
    cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateArgs {
    id: DecisionId,
    changes: Vec<FieldChange>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OptionArgs {
    id: DecisionId,
    option: decisions_core::decision::DecisionOption,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LinkArgs {
    id: DecisionId,
    target: Option<String>,
    link: Option<NewLink>,
    #[serde(default)]
    blocked_by: bool,
    #[serde(default)]
    on: Vec<String>,
    #[serde(default)]
    release: bool,
    #[serde(default)]
    next_step: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommentArgs {
    id: DecisionId,
    text: String,
    #[serde(default)]
    reply: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftArgs {
    thread: ThreadId,
    quote: String,
    filing: Value,
    visibility: Option<Visibility>,
    key: Option<IdempotencyKey>,
}

fn read_arguments<T: serde::de::DeserializeOwned>(
    tool: &str,
    arguments: Value,
) -> Result<T, Failure> {
    serde_json::from_value(arguments).map_err(|error| {
        Failure::bad_input(format!(
            "The arguments of {tool} could not be read: {error}."
        ))
    })
}

/// Runs the tool `name` with `arguments`: the same code the command of
/// that name runs. `None` when there is no such tool.
pub async fn call_tool(app: &App, name: &str, arguments: Value) -> Option<Outcome> {
    let arguments = match arguments {
        Value::Null => json!({}),
        other => other,
    };
    let outcome = match name {
        "decisions_find" => match read_arguments::<FindArgs>(name, arguments) {
            Ok(args) => {
                app.find(&args.text, args.project, args.include_closed)
                    .await
            }
            Err(failure) => Err(failure),
        },
        "decisions_file" => match read_arguments::<FileArgs>(name, arguments) {
            Ok(args) => match parse_filing(&args.filing.to_string(), false) {
                Ok(filing) => app.file(filing, args.visibility, args.key).await,
                Err(failure) => Err(failure),
            },
            Err(failure) => Err(failure),
        },
        "decisions_read" => match read_arguments::<IdArgs>(name, arguments) {
            Ok(args) => app.read(&args.id).await,
            Err(failure) => Err(failure),
        },
        "decisions_list" => match read_arguments::<ListToolArgs>(name, arguments) {
            Ok(args) => match args
                .status
                .as_deref()
                .map(decisions_core::api::StatusFilter::parse)
                .transpose()
            {
                Ok(status) => {
                    app.list(ListArgs {
                        needs_me: args.needs_me,
                        status,
                        project: args.project,
                        decider: args.decider,
                        mine: args.mine,
                        limit: args.limit,
                        cursor: args.cursor,
                    })
                    .await
                }
                Err(error) => Err(Failure::bad_input(format!("{error}."))),
            },
            Err(failure) => Err(failure),
        },
        "decisions_update" => match read_arguments::<UpdateArgs>(name, arguments) {
            Ok(args) => app.update(&args.id, args.changes).await,
            Err(failure) => Err(failure),
        },
        "decisions_add_option" => match read_arguments::<OptionArgs>(name, arguments) {
            Ok(args) => app.add_option(&args.id, args.option).await,
            Err(failure) => Err(failure),
        },
        "decisions_add_link" => match read_arguments::<LinkArgs>(name, arguments) {
            Ok(args) => match link_of(&args) {
                Ok(link) => app.add_link(&args.id, link).await,
                Err(failure) => Err(failure),
            },
            Err(failure) => Err(failure),
        },
        "decisions_comment" => match read_arguments::<CommentArgs>(name, arguments) {
            Ok(args) => {
                app.comment(&args.id, &args.text, comment_kind(args.reply))
                    .await
            }
            Err(failure) => Err(failure),
        },
        "decisions_draft" => match read_arguments::<DraftArgs>(name, arguments) {
            Ok(args) => match parse_filing(&args.filing.to_string(), true) {
                Ok(filing) => {
                    app.draft(&args.thread, &args.quote, filing, args.visibility, args.key)
                        .await
                }
                Err(failure) => Err(failure),
            },
            Err(failure) => Err(failure),
        },
        "decisions_guide" => Ok(guide_output()),
        _ => return None,
    };
    Some(outcome)
}

/// The link the arguments of `decisions_add_link` describe: `link` in
/// full, or `target` in the short form with its flags.
fn link_of(args: &LinkArgs) -> Result<NewLink, Failure> {
    match (&args.link, &args.target) {
        (Some(_), Some(_)) => Err(Failure::bad_input("Give `target` or `link`, not both.")),
        (Some(link), None) => Ok(link.clone()),
        (None, Some(target)) => Ok(NewLink {
            target: parse_target(
                target,
                EpicFlags {
                    release: args.release,
                    next_step: args.next_step,
                },
            )
            .map_err(Failure::bad_input)?,
            direction: if args.blocked_by {
                Direction::BlockedBy
            } else {
                Direction::Blocks
            },
            on_choice: args
                .on
                .iter()
                .map(|entry| parse_on(entry))
                .collect::<Result<Vec<_>, _>>()
                .map_err(Failure::bad_input)?,
        }),
        (None, None) => Err(Failure::bad_input(
            "Say what to link: give `target` in the short form, or `link` in full.",
        )),
    }
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message.into()},
    })
}

fn result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// What a tool call answers with: the text for a person or a model to
/// read, and the same document `--json` prints. A failure is a result
/// with `isError`, not a protocol error, so the agent can read why.
fn tool_result(outcome: Outcome) -> Value {
    match outcome {
        Ok(output) => json!({
            "content": [{"type": "text", "text": output.text}],
            "structuredContent": output.json,
            "isError": false,
        }),
        Err(failure) => json!({
            "content": [{"type": "text", "text": failure.text()}],
            "structuredContent": failure.json(),
            "isError": true,
        }),
    }
}

/// Answers one message. `None` for a notification, and for anything that
/// is not a request: those get no answer.
pub async fn handle(app: &App, line: &str) -> Option<Value> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(_) => {
            return Some(error(Value::Null, PARSE_ERROR, "The message is not JSON."));
        }
    };
    let Some(object) = message.as_object() else {
        // Batches were dropped from the protocol; one message per line.
        return Some(error(
            Value::Null,
            INVALID_REQUEST,
            "Send one JSON-RPC message, as an object, per line.",
        ));
    };
    let id = object.get("id").cloned();
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        // A response to something this server never asked, or not a
        // message at all.
        return match (
            id,
            object.contains_key("result") || object.contains_key("error"),
        ) {
            (Some(id), false) => Some(error(id, INVALID_REQUEST, "The message has no method.")),
            _ => None,
        };
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return id.map(|id| error(id, INVALID_REQUEST, "The message is not JSON-RPC 2.0."));
    }
    // A notification is never answered, whatever it is.
    let id = id.filter(|id| !id.is_null())?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = match asked {
                Some(asked) if ALSO_SPOKEN.contains(&asked) => asked,
                _ => PROTOCOL_VERSION,
            };
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {
                        "name": "decide",
                        "title": "Decisions register",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": "File a decision that is the person's to take with decisions_file, after looking for it with decisions_find. Then link it in your last message and end your turn. No tool here answers a decision. Call decisions_guide once before the first filing.",
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(
            id,
            json!({
                "tools": tools()
                    .into_iter()
                    .map(|tool| json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    }))
                    .collect::<Vec<_>>(),
            }),
        ),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, INVALID_PARAMS, "The call names no tool."));
            };
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            match call_tool(app, name, arguments).await {
                Some(outcome) => result(id, tool_result(outcome)),
                None => error(id, INVALID_PARAMS, format!("Unknown tool: {name}")),
            }
        }
        other => error(id, METHOD_NOT_FOUND, format!("Method not found: {other}")),
    })
}

/// Serves messages from `input` until it ends, writing each answer to
/// `output` as one line.
pub async fn serve<R, W>(app: &App, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = handle(app, &line).await {
            let mut text = answer.to_string();
            text.push('\n');
            output.write_all(text.as_bytes()).await?;
            output.flush().await?;
        }
    }
    Ok(())
}
