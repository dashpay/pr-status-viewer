//! The tool itself: each command, on top of the client's hub.
//!
//! Everything here files or describes. Nothing answers a decision: there
//! is no code path to an outcome, and the hub is opened as an agent's
//! device, which both registers refuse for one anyway.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use decisions_client::paths::{TOKEN_ENV, URL_ENV};
use decisions_client::{
    ClientError, ConfigError, ConnectionState, DataDir, Filed, Hub, HubError, LocalRegister,
    Outbox, Service, ServiceAddress, ServiceClient, Settings,
};
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddOptionRequest, DecisionView, DeviceKind, DeviceToken,
    EditOptionRequest, Empty, ErrorCode, FileDecisionRequest, FileDraftRequest, FindDecisionsQuery,
    ListDecisionsQuery, ListOrder, RegradeRequest, StatusFilter, UpdateDecisionRequest,
    VersionQuery,
};
use decisions_core::decision::{DecisionOption, OptionSource, Visibility};
use decisions_core::edit::FieldChange;
use decisions_core::event::CommentKind;
use decisions_core::filing::NewDecision;
use decisions_core::ids::{DecisionId, IdempotencyKey, LinkId, Login, OptionId, Repo, ThreadId};
use decisions_core::link::{Direction, LinkTarget, NewLink, WorkBrief};
use decisions_core::port;
use decisions_core::schema;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::cli::{
    Cli, Command, ExampleKind, Input, LinkCommand, OptionCommand, OptionFields, SchemaKind, Where,
};
use crate::guide::{GUIDE, example_filing};
use crate::keys::{draft_key, filing_key};
use crate::links::{EpicFlags, describe, parse_on, parse_target};
use crate::output::{Exit, Failure, Output, sentence};
use crate::render;

/// What a command gives back.
pub type Outcome = Result<Output, Failure>;

/// The environment variable T3 Code sets to the id of the thread a
/// command runs in.
pub const THREAD_ENV: &str = "T3CODE_THREAD_ID";

/// What the tool reads from the environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Env {
    /// `DECISIONS_URL`: the service's address, before the settings file.
    pub url: Option<String>,
    /// `DECISIONS_TOKEN`: the agent token, before the token file.
    pub token: Option<String>,
    /// `T3CODE_THREAD_ID`: the thread the tool runs in, when it runs in
    /// one.
    pub thread: Option<String>,
}

impl Env {
    /// Reads the three variables of this process.
    pub fn from_process() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Self {
            url: var(URL_ENV),
            token: var(TOKEN_ENV),
            thread: var(THREAD_ENV),
        }
    }
}

/// Makes the client for a service. The real one opens connections; tests
/// hand in one that does not.
pub type Connector =
    Arc<dyn Fn(ServiceAddress, DeviceToken) -> Result<ServiceClient, ClientError> + Send + Sync>;

/// Reads the whole of standard input.
pub type Stdin = Arc<dyn Fn() -> std::io::Result<String> + Send + Sync>;

/// Which decisions `list` shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListArgs {
    /// The person's own "Needs me", in its order.
    pub needs_me: bool,
    /// Only these statuses. The open ones when not given.
    pub status: Option<StatusFilter>,
    /// Only decisions about this repository.
    pub project: Option<Repo>,
    /// Only decisions for this decider.
    pub decider: Option<Login>,
    /// Only decisions for the person the tool files for.
    pub mine: bool,
    /// How many to show.
    pub limit: Option<u32>,
    /// Where the page starts.
    pub cursor: Option<String>,
}

/// The tool, set up for one run.
pub struct App {
    dir: DataDir,
    env: Env,
    connect: Connector,
    stdin: Stdin,
    hub: Mutex<Option<Hub>>,
}

fn read_json<T: serde::de::DeserializeOwned>(
    text: &str,
    what: &str,
    see: &str,
) -> Result<T, Failure> {
    serde_json::from_str(text)
        .map_err(|error| Failure::bad_input(format!("{what} could not be read: {error}. {see}")))
}

const SEE_FILING: &str = "See `decide example filing` and `decide schema filing`.";

fn view_json(view: &DecisionView) -> Value {
    serde_json::to_value(view).unwrap_or(Value::Null)
}

fn missing_json(missing: Option<&decisions_client::Unavailable>) -> Value {
    match missing {
        Some(missing) => json!({
            "state": missing.state,
            "message": missing.message,
        }),
        None => Value::Null,
    }
}

impl App {
    /// The tool over the files in `dir`, with what it read from the
    /// environment, a way to make a client, and a way to read standard
    /// input.
    pub fn new(dir: DataDir, env: Env, connect: Connector, stdin: Stdin) -> Self {
        Self {
            dir,
            env,
            connect,
            stdin,
            hub: Mutex::new(None),
        }
    }

    /// The tool as the program runs it: the real network and the real
    /// standard input.
    pub fn for_process(dir: DataDir) -> Self {
        Self::new(
            dir,
            Env::from_process(),
            Arc::new(ServiceClient::new),
            Arc::new(|| std::io::read_to_string(std::io::stdin())),
        )
    }

    /// The folder the tool keeps its files in.
    pub fn dir(&self) -> &DataDir {
        &self.dir
    }

    /// The thread the tool runs in, when T3 Code said. A value that is
    /// not a thread id is left aside: the filing is then the person's
    /// own.
    fn thread(&self) -> Option<ThreadId> {
        self.env
            .thread
            .as_deref()
            .and_then(|text| ThreadId::parse(text.trim()).ok())
    }

    fn address(&self) -> Result<Option<ServiceAddress>, Failure> {
        self.dir
            .address(self.env.url.as_deref())
            .map_err(|error| match error {
                ConfigError::Paths(error) => error.into(),
                other => Failure::bad_input(sentence(&other)),
            })
    }

    /// The hub, opened on first use: the service when there is an address
    /// and a token, this computer's register (as an agent's device), and
    /// the outbox.
    pub async fn hub(&self) -> Result<Hub, Failure> {
        let mut held = self.hub.lock().await;
        if let Some(hub) = held.as_ref() {
            return Ok(hub.clone());
        }
        let settings = self.dir.read_settings()?;
        let login = settings.login.ok_or_else(|| {
            Failure::not_set_up(
                "The tool does not know who it files for. Run `decide setup --login <your GitHub login>` first, with `--url <address>` to use the team's register.",
            )
        })?;
        let address = self.address()?;
        let token = self.dir.token(self.env.token.as_deref())?;
        self.dir.ensure()?;
        let local =
            LocalRegister::open(&self.dir.local_register(), login.clone(), DeviceKind::Agent)
                .map_err(|error| {
                    Failure::bad_input(format!(
                        "The register on this computer could not be opened: {error}."
                    ))
                })?;
        let outbox = Outbox::open(&self.dir.outbox())
            .map_err(|error| Failure::bad_input(sentence(&error)))?;
        let service = match (address, token) {
            (None, _) => Service::NotSetUp,
            (Some(_), None) => Service::SignedOut,
            (Some(address), Some(token)) => Service::Ready(
                (self.connect)(address, token)
                    .map_err(|error| Failure::bad_input(sentence(&error)))?,
            ),
        };
        let hub = Hub::new(service, Some(local), outbox, login);
        *held = Some(hub.clone());
        Ok(hub)
    }

    /// Reads what a command takes as JSON: the file named, or standard
    /// input when none is named or the name is `-`.
    fn read_input(&self, file: Option<&Path>) -> Result<String, Failure> {
        match file.filter(|path| *path != Path::new("-")) {
            Some(path) => std::fs::read_to_string(path).map_err(|error| {
                Failure::bad_input(format!("Could not read {}: {error}.", path.display()))
            }),
            None => (self.stdin)().map_err(|error| {
                Failure::bad_input(format!("Could not read standard input: {error}."))
            }),
        }
    }

    /// Runs one command line.
    pub async fn run(&self, cli: Cli) -> Outcome {
        match cli.command {
            Command::Setup { url, login } => self.setup(url, login).await,
            Command::Status => self.status().await,
            Command::Find {
                text,
                project,
                include_closed,
            } => self.find(&text.join(" "), project, include_closed).await,
            Command::File { place, input, key } => {
                let text = self.read_input(input.file.as_deref())?;
                let filing = parse_filing(&text, false)?;
                self.file(filing, visibility_of(place), key).await
            }
            Command::Read { id } => self.read(&id).await,
            Command::List {
                needs_me,
                status,
                project,
                decider,
                mine,
                limit,
                cursor,
            } => {
                self.list(ListArgs {
                    needs_me,
                    status,
                    project,
                    decider,
                    mine,
                    limit,
                    cursor,
                })
                .await
            }
            Command::Update { id, input } => {
                let changes = self.read_changes(&input)?;
                self.update(&id, changes).await
            }
            Command::Option { action } => self.option(action).await,
            Command::Link { action } => self.link(action).await,
            Command::Comment { id, reply, text } => {
                // A single `-` is the comment on standard input.
                let text = if text.len() == 1 && text[0] == "-" {
                    self.read_input(None)?
                } else {
                    text.join(" ")
                };
                self.comment(&id, &text, comment_kind(reply)).await
            }
            Command::Draft {
                thread,
                quote,
                place,
                input,
                key,
            } => {
                let text = self.read_input(input.file.as_deref())?;
                let filing = parse_filing(&text, true)?;
                self.draft(&thread, &quote, filing, visibility_of(place), key)
                    .await
            }
            Command::Regrade { id, reason } => self.regrade(&id, reason).await,
            Command::Flush => self.flush().await,
            Command::Schema { what } => Ok(schema_output(what)),
            Command::Example {
                what: ExampleKind::Filing,
            } => Ok(example_output()),
            Command::Guide => Ok(guide_output()),
            Command::Mcp => Err(Failure::bad_input(
                "The MCP server reads standard input and is started by the program, not from here.",
            )),
        }
    }

    fn read_changes(&self, input: &Input) -> Result<Vec<FieldChange>, Failure> {
        let text = self.read_input(input.file.as_deref())?;
        read_json(
            &text,
            "The list of changes",
            "Write it as a JSON list, such as [{\"field\":\"question\",\"value\":\"Which host?\"}].",
        )
    }

    // ------------------------------------------------------------------
    // Setting up.

    /// `decide setup`: the address and the login go into the settings,
    /// the agent token (read from standard input, never from an argument)
    /// into its own file, once the service has said it is an agent's.
    pub async fn setup(&self, url: Option<String>, login: Login) -> Outcome {
        let Some(url) = url else {
            // This computer only: nothing to sign in to.
            let mut settings = self.dir.read_settings()?;
            settings.login = Some(login.clone());
            self.dir.write_settings(&settings)?;
            *self.hub.lock().await = None;
            return Ok(Output::new(
                format!(
                    "The tool files for {login}. No service address was given, so decisions stay on this computer.\nFiles: {}",
                    self.dir.dir().display()
                ),
                json!({
                    "login": login,
                    "address": settings.address,
                    "device": null,
                    "tokenStored": false,
                    "home": self.dir.dir(),
                }),
            ));
        };
        let address =
            ServiceAddress::parse(&url).map_err(|error| Failure::bad_input(error.to_string()))?;
        let typed = (self.stdin)().map_err(|error| {
            Failure::bad_input(format!(
                "Could not read the token from standard input: {error}."
            ))
        })?;
        let typed = typed.trim();
        if typed.is_empty() {
            return Err(Failure::bad_input(
                "No token was given. Pipe the agent token to standard input: decisions-service device create --login <login> --name <name> --agent | decide setup --url <address> --login <login>",
            ));
        }
        if typed.chars().any(char::is_whitespace) {
            return Err(Failure::bad_input(
                "Standard input held more than a token. Give the token alone.",
            ));
        }
        let token = DeviceToken::new(typed.to_owned());
        let client = (self.connect)(address.clone(), token.clone())
            .map_err(|error| Failure::bad_input(sentence(&error)))?;
        let me = match client.call::<port::WhoAmI>(&(), &Empty {}).await {
            Ok(me) => me,
            Err(ClientError::Unauthorized) => {
                return Err(Failure {
                    exit: Exit::NotSetUp,
                    kind: "signedOut",
                    message: format!(
                        "The service at {address} did not accept this token. Nothing was stored."
                    ),
                    api: None,
                });
            }
            Err(ClientError::Unreachable(_)) => {
                return Err(Failure::unreachable(format!(
                    "The service at {address} could not be reached, so the token could not be checked. Nothing was stored."
                )));
            }
            Err(ClientError::Api(error)) => return Err(Failure::refused(error)),
            Err(ClientError::Failed(text)) => {
                return Err(HubError::Failed(text).into());
            }
        };
        let Some(device) = me.device else {
            return Err(Failure::bad_input(
                "The service does not know a device for this token. Nothing was stored.",
            ));
        };
        if device.kind != DeviceKind::Agent {
            return Err(Failure::bad_input(format!(
                "This token belongs to \"{}\", a person's own device, which can answer decisions. A tool for agents must hold an agent token, which can file decisions and never answer one. Make one with `decisions-service device create --login {} --name <name> --agent`. Nothing was stored.",
                device.name, me.login
            )));
        }
        if me.login != login {
            return Err(Failure::bad_input(format!(
                "This token belongs to {}, not to {login}. Nothing was stored.",
                me.login
            )));
        }
        let mut settings = self.dir.read_settings()?;
        settings.address = Some(address.as_str().to_owned());
        // As the service's list spells it.
        settings.login = Some(me.login.clone());
        self.dir.write_settings(&settings)?;
        self.dir.write_token(&token)?;
        *self.hub.lock().await = None;
        Ok(Output::new(
            format!(
                "Set up. The tool files for {}, as the device \"{}\" (kind: {}).\nService: {address}\nFiles: {}",
                me.login,
                device.name,
                device.kind,
                self.dir.dir().display()
            ),
            json!({
                "login": me.login,
                "address": address.as_str(),
                "device": {"id": device.id, "name": device.name, "kind": device.kind},
                "tokenStored": true,
                "home": self.dir.dir(),
            }),
        ))
    }

    /// `decide status`: how the tool is set up, and whether the service
    /// answers. Never the token.
    pub async fn status(&self) -> Outcome {
        let settings: Settings = self.dir.read_settings()?;
        let address = self.address()?;
        let token_from = if self
            .env
            .token
            .as_deref()
            .is_some_and(|token| !token.trim().is_empty())
        {
            Some("the environment variable DECISIONS_TOKEN")
        } else if self.dir.read_token_file()?.is_some() {
            Some("the file agent-token")
        } else {
            None
        };
        let mut lines = vec![
            match &address {
                Some(address) => format!("Service: {address}"),
                None => "Service: not set up".to_owned(),
            },
            match &settings.login {
                Some(login) => format!("Login: {login}"),
                None => {
                    "Login: not set. Run `decide setup --login <your GitHub login>`.".to_owned()
                }
            },
        ];
        let mut document = json!({
            "address": address.as_ref().map(ServiceAddress::as_str),
            "login": settings.login,
            "state": ConnectionState::NotSetUp,
            "message": null,
            "device": null,
            "tokenFrom": token_from,
            "outboxWaiting": 0,
            "outboxRefused": 0,
            "localRegister": self.dir.local_register(),
            "home": self.dir.dir(),
        });
        if settings.login.is_some() {
            let hub = self.hub().await?;
            let connection = hub.check_connection().await;
            let words = match connection.state {
                ConnectionState::Connected => "the service answers",
                ConnectionState::SignedOut => "signed out",
                ConnectionState::Unreachable => "the service does not answer",
                ConnectionState::NotSetUp => "not set up",
            };
            lines.push(match &connection.message {
                Some(message) => format!("Connection: {words}. {message}"),
                None => format!("Connection: {words}."),
            });
            document["state"] = json!(connection.state);
            document["message"] = json!(connection.message);
            if let Some(device) = connection.me.and_then(|me| me.device) {
                lines.push(format!("Device: {} (kind: {})", device.name, device.kind));
                if device.kind != DeviceKind::Agent {
                    lines.push(
                        "Warning: this token belongs to a person's own device. A tool for agents must hold an agent token. Make one with `decisions-service device create --agent` and run `decide setup` again."
                            .to_owned(),
                    );
                }
                document["device"] =
                    json!({"id": device.id, "name": device.name, "kind": device.kind});
            }
            let waiting = hub.outbox().count().await.unwrap_or(0);
            let refused = hub.outbox().refused().await.map_or(0, |list| list.len());
            lines.push(format!(
                "Outbox: {waiting} waiting to be sent, {refused} refused by the service."
            ));
            document["outboxWaiting"] = json!(waiting);
            document["outboxRefused"] = json!(refused);
        } else {
            lines.push("Connection: not set up.".to_owned());
        }
        lines.push(match token_from {
            Some(from) => format!("Token: read from {from}."),
            None => "Token: none.".to_owned(),
        });
        lines.push(format!(
            "Register on this computer: {}",
            self.dir.local_register().display()
        ));
        lines.push(format!("Files: {}", self.dir.dir().display()));
        Ok(Output::new(lines.join("\n"), document))
    }

    // ------------------------------------------------------------------
    // Reading.

    /// `decide find`: looks in both stores for decisions like one about
    /// to be filed.
    pub async fn find(&self, text: &str, project: Option<Repo>, include_closed: bool) -> Outcome {
        let hub = self.hub().await?;
        let found = hub
            .find(FindDecisionsQuery {
                text: text.to_owned(),
                project,
                decider: None,
                include_closed: Some(include_closed),
                limit: None,
            })
            .await?;
        let decisions = &found.value.decisions;
        let mut lines: Vec<String> = decisions.iter().map(render::row).collect();
        if decisions.is_empty() {
            lines.push("No decision like this was found.".to_owned());
        }
        if !include_closed {
            lines.push(
                "Answered and closed decisions were not searched. Add --include-closed to look there too."
                    .to_owned(),
            );
        }
        if let Some(missing) = &found.team_missing {
            lines.push(render::team_missing(missing));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "decisions": decisions,
                "teamMissing": missing_json(found.team_missing.as_ref()),
            }),
        ))
    }

    /// `decide read`: one decision in full.
    pub async fn read(&self, id: &DecisionId) -> Outcome {
        let hub = self.hub().await?;
        let view = hub.read(id).await?.decision;
        Ok(Output::new(
            render::decision(&view),
            json!({ "decision": view }),
        ))
    }

    /// `decide list`: decisions from both stores.
    pub async fn list(&self, args: ListArgs) -> Outcome {
        let hub = self.hub().await?;
        let (decisions, next_cursor, team_missing) = if args.needs_me {
            let mine = hub.needs_me().await?;
            let mut decisions = mine.value;
            if let Some(project) = &args.project {
                decisions.retain(|view| view.decision.project.as_ref() == Some(project));
            }
            if let Some(limit) = args.limit {
                decisions.truncate(limit as usize);
            }
            (decisions, None, mine.team_missing)
        } else {
            let decider = if args.mine {
                Some(hub.login().clone())
            } else {
                args.decider
            };
            let page = hub
                .list(ListDecisionsQuery {
                    decider,
                    status: Some(args.status.unwrap_or_else(StatusFilter::open)),
                    project: args.project,
                    text: None,
                    order: Some(ListOrder::Importance),
                    cursor: args.cursor,
                    limit: args.limit,
                })
                .await?;
            (page.value.items, page.value.next_cursor, page.team_missing)
        };
        let mut lines: Vec<String> = decisions.iter().map(render::row).collect();
        if decisions.is_empty() {
            lines.push("No decisions match.".to_owned());
        }
        if let Some(cursor) = &next_cursor {
            lines.push(format!("There are more. Next page: --cursor {cursor}"));
        }
        if let Some(missing) = &team_missing {
            lines.push(render::team_missing(missing));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "decisions": decisions,
                "nextCursor": next_cursor,
                "teamMissing": missing_json(team_missing.as_ref()),
            }),
        ))
    }

    // ------------------------------------------------------------------
    // Filing.

    /// `decide file`: files a decision where its visibility says. With no
    /// word about who may see it, it stays on this computer.
    pub async fn file(
        &self,
        mut filing: NewDecision,
        place: Option<Visibility>,
        key: Option<IdempotencyKey>,
    ) -> Outcome {
        let hub = self.hub().await?;
        if let Some(place) = place {
            filing.visibility = place;
        }
        if filing.decider.is_none() {
            // The tool files for one person, and most decisions it files
            // are theirs. The output names the decider either way.
            filing.decider = Some(hub.login().clone());
        }
        let thread = self.thread();
        let key = match key {
            Some(key) => key,
            None => filing_key(thread.as_ref(), hub.login(), &filing.question)
                .map_err(Failure::bad_input)?,
        };
        let question = filing.question.trim().to_owned();
        let visibility = filing.visibility;
        let filed = hub
            .file(FileDecisionRequest {
                key: key.clone(),
                filing,
                thread,
            })
            .await?;
        match filed {
            Filed::Done(filed) => {
                let view = &filed.decision;
                let id = &view.decision.id;
                let status = render::status_words(&view.decision.status);
                let first = match (filed.already_existed, visibility) {
                    (true, _) => format!(
                        "Already filed as {id}: this key filed it before, and nothing new was made. Status: {status}."
                    ),
                    (false, Visibility::Team) => {
                        format!("Filed {id} in the team's register. Status: {status}.")
                    }
                    (false, Visibility::Restricted) => {
                        format!("Filed {id} on this computer only (restricted). Status: {status}.")
                    }
                };
                let link = render::link_line(view);
                let text = format!(
                    "{first}\nDecider: {}.\nPut this line in your last message, then end your turn:\n{link}",
                    view.decision.decider
                );
                Ok(Output::new(
                    text,
                    json!({
                        "filed": true,
                        "queued": false,
                        "alreadyExisted": filed.already_existed,
                        "id": id,
                        "status": view.decision.status.kind(),
                        "visibility": visibility,
                        "key": key,
                        "link": link,
                        "decision": view_json(view),
                    }),
                ))
            }
            Filed::Queued { key } => {
                let link = format!("Decision (queued, key {key}): {question}");
                let text = format!(
                    "Queued. The decisions service could not be reached, so the filing waits on this computer. It is sent by the next `decide` command that reaches the service, or by `decide flush`.\nKey: {key}\nPut this line in your last message, then end your turn:\n{link}"
                );
                Ok(Output::new(
                    text,
                    json!({
                        "filed": false,
                        "queued": true,
                        "alreadyExisted": false,
                        "id": null,
                        "status": null,
                        "visibility": visibility,
                        "key": key,
                        "link": link,
                        "decision": null,
                    }),
                ))
            }
        }
    }

    /// `decide draft`: puts a draft in the inbox, for a person to confirm
    /// into a decision or dismiss.
    pub async fn draft(
        &self,
        thread: &ThreadId,
        quote: &str,
        mut filing: NewDecision,
        place: Option<Visibility>,
        key: Option<IdempotencyKey>,
    ) -> Outcome {
        let hub = self.hub().await?;
        if let Some(place) = place {
            filing.visibility = place;
        }
        let key = match key {
            Some(key) => key,
            None => draft_key(thread, quote, &filing.question).map_err(Failure::bad_input)?,
        };
        let visibility = filing.visibility;
        let filed = hub
            .file_draft(FileDraftRequest {
                key: key.clone(),
                filing,
                source_thread: thread.clone(),
                quote: quote.to_owned(),
            })
            .await?;
        match filed {
            Filed::Done(filed) => {
                let place = match visibility {
                    Visibility::Team => "the inbox of the team's register",
                    Visibility::Restricted => "the inbox on this computer",
                };
                let text = if filed.already_existed {
                    format!(
                        "Already there as draft {}: this key filed it before.",
                        filed.draft.id
                    )
                } else {
                    format!(
                        "Draft {} is in {place}, for {} to confirm or dismiss.",
                        filed.draft.id, filed.draft.owner
                    )
                };
                Ok(Output::new(
                    text,
                    json!({
                        "filed": true,
                        "queued": false,
                        "alreadyExisted": filed.already_existed,
                        "id": filed.draft.id,
                        "visibility": visibility,
                        "key": key,
                        "draft": filed.draft,
                    }),
                ))
            }
            Filed::Queued { key } => Ok(Output::new(
                format!(
                    "Queued. The decisions service could not be reached, so the draft waits on this computer. It is sent by the next `decide` command that reaches the service, or by `decide flush`.\nKey: {key}"
                ),
                json!({
                    "filed": false,
                    "queued": true,
                    "alreadyExisted": false,
                    "id": null,
                    "visibility": visibility,
                    "key": key,
                    "draft": null,
                }),
            )),
        }
    }

    /// `decide flush`: sends what waits in the outbox, and shows what the
    /// service refused for good.
    pub async fn flush(&self) -> Outcome {
        let hub = self.hub().await?;
        let report = hub.flush().await?;
        let kept = hub
            .outbox()
            .refused()
            .await
            .map_err(|error| Failure::bad_input(sentence(&error)))?;
        let mut lines = Vec::new();
        for sent in &report.sent {
            lines.push(format!(
                "Sent the {} filed under {}: it is {}.",
                sent.what, sent.key, sent.id
            ));
        }
        for refused in &report.refused {
            lines.push(format!(
                "Refused by the service: \"{}\" (key {}). {}",
                refused.request.question().trim(),
                refused.request.key(),
                refused.error.message
            ));
        }
        if let Some(stopped) = &report.stopped {
            lines.push(format!(
                "Stopped: {}.",
                sentence(stopped).trim_end_matches('.')
            ));
        }
        lines.push(format!("{} still waiting.", report.waiting));
        if !kept.is_empty() {
            lines.push(format!(
                "{} refused filing(s) are kept. Fix and file them again:",
                kept.len()
            ));
            for refused in &kept {
                lines.push(format!(
                    "  \"{}\" (key {}): {}",
                    refused.request.question().trim(),
                    refused.request.key(),
                    refused.error.message
                ));
            }
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "sent": report.sent,
                "refused": report.refused,
                "waiting": report.waiting,
                "stopped": report.stopped.as_ref().map(ToString::to_string),
                "kept": kept,
            }),
        ))
    }

    // ------------------------------------------------------------------
    // Describing.

    /// Makes an edit against the decision's current version, and once
    /// more against the new one when somebody else changed it meanwhile.
    pub(crate) async fn edit<T, F, Fut>(
        &self,
        hub: &Hub,
        id: &DecisionId,
        call: F,
    ) -> Result<T, HubError>
    where
        F: Fn(u64) -> Fut,
        Fut: Future<Output = Result<T, HubError>>,
    {
        let version = hub.read(id).await?.decision.decision.version;
        match call(version).await {
            Err(HubError::Api(error)) if error.code == ErrorCode::VersionConflict => {
                let version = match error.current_version {
                    Some(version) => version,
                    None => hub.read(id).await?.decision.decision.version,
                };
                call(version).await
            }
            other => other,
        }
    }

    fn changed(&self, said: String, view: &DecisionView) -> Output {
        Output::new(
            format!(
                "{said} {} is now at version {}.",
                view.decision.id, view.decision.version
            ),
            json!({ "decision": view }),
        )
    }

    /// `decide update`: changes fields of a decision. The decider and the
    /// importance are a person's to change: the register refuses them.
    pub async fn update(&self, id: &DecisionId, changes: Vec<FieldChange>) -> Outcome {
        if changes.is_empty() {
            return Err(Failure::bad_input("The list of changes is empty."));
        }
        let hub = self.hub().await?;
        let updated = self
            .edit(&hub, id, |expected_version| {
                hub.update(
                    id,
                    UpdateDecisionRequest {
                        expected_version,
                        changes: changes.clone(),
                    },
                )
            })
            .await?;
        let mut fields: Vec<&str> = Vec::new();
        for change in &changes {
            if !fields.contains(&change.label()) {
                fields.push(change.label());
            }
        }
        Ok(self.changed(format!("Changed {}.", fields.join(", ")), &updated.decision))
    }

    async fn option(&self, action: OptionCommand) -> Outcome {
        match action {
            OptionCommand::Add {
                id,
                option,
                file,
                fields,
            } => {
                let option = match file {
                    Some(file) => {
                        let text = self.read_input(Some(&file))?;
                        read_json(
                            &text,
                            "The option",
                            "See `decide schema filing` for an option's fields.",
                        )?
                    }
                    None => new_option(option, fields)?,
                };
                self.add_option(&id, option).await
            }
            OptionCommand::Edit {
                id,
                option,
                file,
                fields,
            } => match file {
                Some(file) => {
                    let text = self.read_input(Some(&file))?;
                    let whole: DecisionOption = read_json(
                        &text,
                        "The option",
                        "See `decide schema filing` for an option's fields.",
                    )?;
                    self.replace_option(&id, &option, whole).await
                }
                None => self.change_option(&id, &option, fields).await,
            },
            OptionCommand::Remove { id, option } => self.remove_option(&id, &option).await,
        }
    }

    /// `decide option add`: adds an option.
    pub async fn add_option(&self, id: &DecisionId, option: DecisionOption) -> Outcome {
        let hub = self.hub().await?;
        let name = option.id.clone();
        let added = self
            .edit(&hub, id, |expected_version| {
                hub.add_option(
                    id,
                    AddOptionRequest {
                        expected_version,
                        option: option.clone(),
                    },
                )
            })
            .await?;
        Ok(self.changed(format!("Added option {name}."), &added.decision))
    }

    /// `decide option edit --file`: replaces an option.
    pub async fn replace_option(
        &self,
        id: &DecisionId,
        option: &OptionId,
        whole: DecisionOption,
    ) -> Outcome {
        let hub = self.hub().await?;
        let edited = self
            .edit(&hub, id, |expected_version| {
                hub.edit_option(
                    id,
                    option,
                    EditOptionRequest {
                        expected_version,
                        option: whole.clone(),
                    },
                )
            })
            .await?;
        Ok(self.changed(format!("Edited option {option}."), &edited.decision))
    }

    /// `decide option edit` with flags: changes what the flags name and
    /// leaves the rest of the option as it is.
    pub async fn change_option(
        &self,
        id: &DecisionId,
        option: &OptionId,
        fields: OptionFields,
    ) -> Outcome {
        if fields_are_empty(&fields) {
            return Err(Failure::bad_input(
                "Nothing to change. Name a field, such as --title or --pro, or give the whole option with --file.",
            ));
        }
        let hub = self.hub().await?;
        let held = hub.read(id).await?.decision.decision;
        let Some(current) = held.option(option).cloned() else {
            return Err(Failure::bad_input(format!("{id} has no option {option}.")));
        };
        self.replace_option(id, option, apply_fields(current, fields))
            .await
    }

    /// `decide option remove`: removes an option.
    pub async fn remove_option(&self, id: &DecisionId, option: &OptionId) -> Outcome {
        let hub = self.hub().await?;
        let removed = self
            .edit(&hub, id, |expected_version| {
                hub.remove_option(id, option, VersionQuery { expected_version })
            })
            .await?;
        Ok(self.changed(format!("Removed option {option}."), &removed.decision))
    }

    async fn link(&self, action: LinkCommand) -> Outcome {
        match action {
            LinkCommand::Add {
                id,
                target,
                work,
                blocked_by,
                on,
                release,
                next_step,
            } => {
                let target = match (target, work) {
                    (_, Some(file)) => {
                        let text = self.read_input(Some(&file))?;
                        let brief: WorkBrief = read_json(
                            &text,
                            "The brief",
                            "It needs title, t3Project, baseBranch, provider, model, effort and prompt.",
                        )?;
                        LinkTarget::Work {
                            brief,
                            started: None,
                        }
                    }
                    (Some(text), None) => parse_target(&text, EpicFlags { release, next_step })
                        .map_err(Failure::bad_input)?,
                    (None, None) => {
                        return Err(Failure::bad_input(
                            "Say what to link, or give a brief with --work.",
                        ));
                    }
                };
                let on_choice = on
                    .iter()
                    .map(|text| parse_on(text))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(Failure::bad_input)?;
                let direction = if blocked_by {
                    Direction::BlockedBy
                } else {
                    Direction::Blocks
                };
                self.add_link(
                    &id,
                    NewLink {
                        target,
                        direction,
                        on_choice,
                    },
                )
                .await
            }
            LinkCommand::Remove { id, link } => self.remove_link(&id, &link).await,
        }
    }

    /// `decide link add`: adds a link.
    pub async fn add_link(&self, id: &DecisionId, link: NewLink) -> Outcome {
        let hub = self.hub().await?;
        let added = self
            .edit(&hub, id, |expected_version| {
                hub.add_link(
                    id,
                    AddLinkRequest {
                        expected_version,
                        link: link.clone(),
                    },
                )
            })
            .await?;
        let way = match link.direction {
            Direction::Blocks => format!("{id} blocks {}", describe(&link.target)),
            Direction::BlockedBy => format!("{id} is blocked by {}", describe(&link.target)),
        };
        Ok(Output::new(
            format!(
                "Added link {}: {way}. {id} is now at version {}.",
                added.link, added.decision.decision.version
            ),
            json!({ "decision": added.decision, "link": added.link }),
        ))
    }

    /// `decide link remove`: removes a link.
    pub async fn remove_link(&self, id: &DecisionId, link: &LinkId) -> Outcome {
        let hub = self.hub().await?;
        let removed = self
            .edit(&hub, id, |expected_version| {
                hub.remove_link(id, link, VersionQuery { expected_version })
            })
            .await?;
        Ok(self.changed(format!("Removed link {link}."), &removed.decision))
    }

    /// `decide comment`: adds a comment to a decision's history. With
    /// [`CommentKind::Reply`] it is the grader's reply to a question the
    /// decider asked.
    pub async fn comment(&self, id: &DecisionId, text: &str, kind: CommentKind) -> Outcome {
        let hub = self.hub().await?;
        let comment = hub
            .comment(
                id,
                AddCommentRequest {
                    kind,
                    text: text.to_owned(),
                },
            )
            .await?;
        let said = match kind {
            CommentKind::Reply => format!("Replied on {id}."),
            CommentKind::Note | CommentKind::Question => format!("Commented on {id}."),
        };
        Ok(Output::new(said, json!({ "event": comment.event })))
    }

    /// `decide regrade`: asks for a decision to be graded again.
    pub async fn regrade(&self, id: &DecisionId, reason: Option<String>) -> Outcome {
        let hub = self.hub().await?;
        let regrade = hub.request_regrade(id, RegradeRequest { reason }).await?;
        Ok(Output::new(
            format!(
                "{id} goes to grading again. Status: {}.",
                render::status_words(&regrade.decision.decision.status)
            ),
            json!({ "decision": regrade.decision, "job": regrade.job }),
        ))
    }
}

/// What `decide comment` posts: a reply to the decider's question with
/// `--reply`, a plain comment without. There is no way to post a question
/// here: that is the person's, from the app.
pub fn comment_kind(reply: bool) -> CommentKind {
    if reply {
        CommentKind::Reply
    } else {
        CommentKind::Note
    }
}

/// What `--team` and `--restricted` say, when either was given.
pub fn visibility_of(place: Where) -> Option<Visibility> {
    match (place.team, place.restricted) {
        (true, _) => Some(Visibility::Team),
        (false, true) => Some(Visibility::Restricted),
        (false, false) => None,
    }
}

/// Reads a filing. A filing that does not say who may see it is
/// restricted: that is the type's own default, so it holds however the
/// filing arrives. A draft (`lenient`) may leave out what a person
/// completes before confirming it.
pub fn parse_filing(text: &str, lenient: bool) -> Result<NewDecision, Failure> {
    let mut value: Value = read_json(text, "The filing", SEE_FILING)?;
    let Some(object) = value.as_object_mut() else {
        return Err(Failure::bad_input(format!(
            "The filing is not a JSON object. {SEE_FILING}"
        )));
    };
    if lenient {
        object
            .entry("whyItMatters")
            .or_insert_with(|| Value::String(String::new()));
        object
            .entry("options")
            .or_insert_with(|| Value::Array(Vec::new()));
    }
    serde_json::from_value(value).map_err(|error| {
        Failure::bad_input(format!(
            "The filing could not be read: {error}. {SEE_FILING}"
        ))
    })
}

fn fields_are_empty(fields: &OptionFields) -> bool {
    fields.title.is_none()
        && fields.means.is_none()
        && fields.next.is_none()
        && fields.effort.is_none()
        && fields.pros.is_empty()
        && fields.cons.is_empty()
        && !fields.can_be_undone
        && !fields.cannot_be_undone
}

/// A new option from the flags. Everything an option must say has to be
/// given: nothing about a choice is guessed.
fn new_option(id: Option<OptionId>, fields: OptionFields) -> Result<DecisionOption, Failure> {
    let missing = |flag: &str| {
        Failure::bad_input(format!(
            "A new option needs {flag}. Or give the whole option as JSON with --file."
        ))
    };
    let can_be_undone = match (fields.can_be_undone, fields.cannot_be_undone) {
        (true, _) => true,
        (false, true) => false,
        (false, false) => return Err(missing("--can-be-undone or --cannot-be-undone")),
    };
    Ok(DecisionOption {
        id: id.ok_or_else(|| missing("an id, such as C"))?,
        title: fields.title.ok_or_else(|| missing("--title"))?,
        what_it_means: fields.means.ok_or_else(|| missing("--means"))?,
        pros: fields.pros,
        cons: fields.cons,
        what_happens_next: fields.next.ok_or_else(|| missing("--next"))?,
        effort: fields.effort.ok_or_else(|| missing("--effort"))?.into(),
        can_be_undone,
        source: OptionSource::default(),
    })
}

/// An option with what the flags name changed. Pros and cons given are
/// added to the ones it has.
fn apply_fields(mut option: DecisionOption, fields: OptionFields) -> DecisionOption {
    if let Some(title) = fields.title {
        option.title = title;
    }
    if let Some(means) = fields.means {
        option.what_it_means = means;
    }
    if let Some(next) = fields.next {
        option.what_happens_next = next;
    }
    if let Some(effort) = fields.effort {
        option.effort = effort.into();
    }
    option.pros.extend(fields.pros);
    option.cons.extend(fields.cons);
    if fields.can_be_undone {
        option.can_be_undone = true;
    }
    if fields.cannot_be_undone {
        option.can_be_undone = false;
    }
    option
}

/// `decide schema`: the schema itself, as text and as the document.
pub fn schema_output(what: SchemaKind) -> Output {
    let value = match what {
        SchemaKind::Filing => schema::filing_schema(),
        SchemaKind::Decision => schema::decision_schema(),
        SchemaKind::Grading => schema::grading_schema(),
    };
    Output::new(schema::print(&value).trim_end().to_owned(), value)
}

/// `decide example filing`.
pub fn example_output() -> Output {
    let value = example_filing();
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();
    Output::new(text, value)
}

/// `decide guide`.
pub fn guide_output() -> Output {
    Output::new(GUIDE.trim_end(), json!({ "guide": GUIDE }))
}
