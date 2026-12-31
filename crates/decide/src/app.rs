//! The tool itself: each command, on top of the client's hub.
//!
//! Nothing here answers a decision. The hub opens as an agent's device,
//! which both registers refuse for an outcome, and hold to core's limits
//! when it closes a decision for its person. The hub itself holds it to
//! core's limits when it moves one to the team ([`crate::moving`]).

use std::future::Future;
use std::num::NonZeroU64;
use std::path::Path;
use std::sync::Arc;

use decisions_client::paths::{TOKEN_ENV, URL_ENV};
use decisions_client::{
    ClientError, ConfigError, ConnectionState, DataDir, Filed, Hub, HubError, LocalRegister,
    Outbox, Service, ServiceAddress, ServiceClient, Settings,
};
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddOptionRequest, CancelGradingRequest, DecisionView,
    DeviceKind, DeviceToken, EditOptionRequest, Empty, EpicFilter, EpicView, ErrorCode,
    ExpectationFilter, ExpectationView, FileDecisionRequest, FileDraftRequest,
    FileExpectationRequest, FindDecisionsQuery, ListDecisionsQuery, ListExpectationsQuery,
    ListOrder, ListQuestionsQuery, ListRoadmapRunsQuery, MoveExpectationRequest,
    NotADecisionRequest, Page, QaCoverageQuery, QuestionFilter, ReadRoadmapQuery,
    RecordOutcomeRequest, RecordOutcomeResponse, RegradeRequest, ReplaceRequest, RoadmapView,
    ScopeKind, StatusFilter, UpdateDecisionRequest, VersionQuery, WithdrawRequest,
};
use decisions_core::decision::{DecisionOption, OptionSource, Visibility};
use decisions_core::edit::FieldChange;
use decisions_core::event::CommentKind;
use decisions_core::expectation::{Cause, Move, MoveKind, NewExpectation, NewParty};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{
    CategoryName, DecisionId, EpicId, ExpectationId, IdempotencyKey, LinkId, Login, OptionId,
    QuestionId, Repo, RoadmapRunId, StoreKind, TeamName, ThreadId,
};
use decisions_core::job::JobState;
use decisions_core::limits::{DEFAULT_FIND_LIMIT, MAX_PAGE_SIZE};
use decisions_core::link::{Direction, LinkTarget, NewLink, WorkBrief};
use decisions_core::outcome::Answer;
use decisions_core::port;
use decisions_core::roadmap::runs::{QaCoverage, RunKind, RunScope};
use decisions_core::roadmap::{Area, Epic, Item};
use decisions_core::schema;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use crate::cli::{
    Answering, CategoryCommand, Cli, Closing, Command, EpicCommand, ExampleKind,
    ExpectationCommand, Input, Involving, LinkCommand, OptionCommand, OptionFields,
    QuestionCommand, RunCommand, SchemaKind, Search, Show, TeamCommand, Where,
};
use crate::guide::{GUIDE, example_filing};
use crate::keys::{draft_key, expectation_key, filing_key};
use crate::links::{
    EpicFlags, Wanted, describe, parse_about, parse_on, parse_target, parse_wanted,
};
use crate::moving::with_words;
use crate::output::{Exit, Failure, Output, sentence};
use crate::render;
use crate::search;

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

/// Which expectations `expectation list` shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpectationListArgs {
    /// Only those this person is one of the two in.
    pub involves: Option<Login>,
    /// Only those the person the tool works for is one of the two in.
    pub mine: bool,
    /// Only those that wait on this person's answer.
    pub waits_on: Option<Login>,
    /// Only those expected of this team.
    pub team: Option<TeamName>,
    /// Only the sub-expectations of this one.
    pub parent: Option<ExpectationId>,
    /// Open ones, closed ones, or all.
    pub show: Show,
    /// How many to show.
    pub limit: Option<u32>,
    /// Where the page starts.
    pub cursor: Option<String>,
}

/// Which questions `question list` shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionListArgs {
    /// Only those this person asked or was asked.
    pub involves: Option<Login>,
    /// Only those the person the tool works for asked or was asked.
    pub mine: bool,
    /// Only those that wait on this person's answer.
    pub waits_on: Option<Login>,
    /// Open ones, closed ones, or all.
    pub show: Show,
    /// How many to show.
    pub limit: Option<u32>,
    /// Where the page starts.
    pub cursor: Option<String>,
}

/// Which epics `epic list` shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpicListArgs {
    /// Only the epics in this category.
    pub category: Option<CategoryName>,
    /// Only the epics in no category.
    pub uncategorized: bool,
    /// Only the epics of this repository.
    pub project: Option<Repo>,
    /// Only the epics in this area, set or guessed from their project.
    pub area: Option<Area>,
    /// Open ones, done or dropped ones, or all.
    pub show: Show,
}

/// What `expectation find`, `question find` and `epic find` look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextSearch {
    /// A few words.
    pub text: String,
    /// Also look among the closed ones.
    pub include_closed: bool,
    /// How many to show at most.
    pub limit: Option<u32>,
}

/// The three ways to close a decision without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseAs {
    /// Take it back.
    Withdrawn,
    /// It was a choice that did not need a person.
    NotADecision,
    /// This decision took its place.
    ReplacedBy(DecisionId),
}

/// How many pages of [`MAX_PAGE_SIZE`] records `expectation find` and
/// `question find` read at most, newest first.
pub const FIND_PAGES: usize = 10;

/// The tool, set up for one run.
pub struct App {
    dir: DataDir,
    env: Env,
    connect: Connector,
    stdin: Stdin,
    hub: Mutex<Option<Hub>>,
}

fn expectation_status(view: &ExpectationView) -> String {
    match &view.waits_on {
        Some(who) => format!("It waits on {who}'s answer."),
        None => format!("It is {}.", view.expectation.state.label()),
    }
}

/// A missing mark is a warning after success. A failure would invite
/// the agent to send the move again.
pub(crate) fn move_receipt(view: &ExpectationView, kind: MoveKind) -> Output {
    let held = &view.expectation;
    let step = held.exchange.last();
    let by = step.map_or("unknown", |step| step.by.as_str());
    let marked = step.is_some_and(|step| step.set_by_agent.is_some());
    let mark = if marked {
        "It is marked as made by an agent.".to_owned()
    } else {
        format!(
            "Warning: the service did not mark it as made by an agent. Do not make it again. Tell {by} in your last message."
        )
    };
    let offer = step
        .filter(|_| kind == MoveKind::Counter)
        .and_then(|step| step.due)
        .map_or_else(String::new, |due| format!(" ({due})"));
    let label = kind.label();
    let id = &held.id;
    let link = format!(
        "Expectation {id}, \"{label}\"{offer}: {} (of {}, by {})",
        render::flat(&held.what),
        held.expected_of.describe(),
        held.due
    );
    let status = expectation_status(view);
    Output::new(
        format!(
            "Made the move \"{label}\" on {id}, in {by}'s name. {mark}\n{status}\nPut this line in your last message, so {by} knows what was done in their name:\n{link}"
        ),
        json!({"moved":true,"id":id,"move":kind,"version":held.version,"markedAsAgent":marked,"link":link,"expectation":view}),
    )
}

/// What closing a decision prints. As for a move, a missing mark is a
/// warning after success.
pub(crate) fn close_receipt(view: &DecisionView) -> Output {
    let held = &view.decision;
    let (id, decider) = (&held.id, &held.decider);
    let marked = held.closed_by_agent.is_some();
    let mark = if marked {
        "It is marked as closed by an agent.".to_owned()
    } else {
        format!(
            "Warning: the register did not mark it as closed by an agent. Tell {decider} in your last message."
        )
    };
    let link = render::closed_link(view);
    Output::new(
        format!(
            "Closed {id} in {decider}'s name. Status: {}. {mark} It cannot be opened again, and nobody who waits on it is told.\nPut this line in your last message, so {decider} knows what was closed in their name:\n{link}",
            render::status_words(&held.status)
        ),
        json!({
            "closed": true,
            "id": id,
            "status": held.status.kind(),
            "version": held.version,
            "markedAsAgent": marked,
            "link": link,
            "decision": view,
        }),
    )
}

/// What recording a person's answer prints. As for closing, a missing mark
/// is a warning after success.
pub(crate) fn answer_receipt(recorded: &RecordOutcomeResponse) -> Output {
    let view = &recorded.decision;
    let held = &view.decision;
    let (id, decider) = (&held.id, &held.decider);
    let outcome = held.outcome.as_ref();
    let marked = outcome.is_some_and(|outcome| outcome.recorded_by_agent.is_some());
    let mark = if marked {
        "It is marked as recorded by an agent, with what they wrote.".to_owned()
    } else {
        format!(
            "Warning: the register did not mark it as recorded by an agent. Tell {decider} in your last message."
        )
    };
    let waits = match recorded.actions.len() {
        0 => "Nothing runs for this answer.".to_owned(),
        1 => format!(
            "1 action waits for {decider} to confirm in PR Status. Nothing runs until they do, so do not act as if the threads that wait were told."
        ),
        count => format!(
            "{count} actions wait for {decider} to confirm in PR Status. Nothing runs until they do, so do not act as if the threads that wait were told."
        ),
    };
    let link = render::answered_link(view);
    Output::new(
        format!(
            "Recorded {decider}'s answer to {id}. Status: {}. {mark} {waits}\nPut this line in your last message, so {decider} knows what was recorded in their name:\n{link}",
            render::status_words(&held.status)
        ),
        json!({
            "recorded": true,
            "id": id,
            "status": held.status.kind(),
            "version": held.version,
            "markedAsAgent": marked,
            "actionsWaiting": recorded.actions.len(),
            "link": link,
            "decision": view,
        }),
    )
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

/// A failure to read a record only the team's service holds: the same as
/// any other, and when the service is not there, saying that these
/// records are never on this computer.
fn team_only(error: HubError) -> Failure {
    let mut failure = Failure::from(error);
    if matches!(failure.exit, Exit::NotSetUp | Exit::Unreachable) {
        failure.message = format!(
            "{} Expectations, questions and the roadmap are kept only in the team's register.",
            failure.message.trim_end()
        );
    }
    failure
}

impl Show {
    fn expectations(self) -> ExpectationFilter {
        match self {
            Show::Open => ExpectationFilter::Open,
            Show::Closed => ExpectationFilter::Closed,
            Show::All => ExpectationFilter::All,
        }
    }

    fn questions(self) -> QuestionFilter {
        match self {
            Show::Open => QuestionFilter::Open,
            Show::Closed => QuestionFilter::Closed,
            Show::All => QuestionFilter::All,
        }
    }

    fn epics(self) -> EpicFilter {
        match self {
            Show::Open => EpicFilter::Open,
            Show::Closed => EpicFilter::Closed,
            Show::All => EpicFilter::All,
        }
    }

    fn of(include_closed: bool) -> Self {
        if include_closed {
            Show::All
        } else {
            Show::Open
        }
    }
}

/// Reads pages from `page` until there are no more, or [`FIND_PAGES`] of
/// them. Answers with the rows and whether every page was read.
pub(crate) async fn every_page<T, F, Fut>(mut page: F) -> Result<(Vec<T>, bool), HubError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Page<T>, HubError>>,
{
    let mut rows = Vec::new();
    let mut cursor = None;
    for _ in 0..FIND_PAGES {
        let read = page(cursor.take()).await?;
        rows.extend(read.items);
        match read.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok((rows, true)),
        }
    }
    Ok((rows, false))
}

/// The words of a search, or why there are none.
fn search_words(text: &str) -> Result<Vec<String>, Failure> {
    let words = search::words(text);
    if words.is_empty() {
        return Err(Failure::bad_input("Give at least one word to look for."));
    }
    Ok(words)
}

fn find_limit(limit: Option<u32>) -> usize {
    limit.unwrap_or(DEFAULT_FIND_LIMIT).clamp(1, MAX_PAGE_SIZE) as usize
}

/// `mine` and `involves` both name whose records to list. Both at once is
/// refused on every transport, as the command line refuses it.
const MINE_OR_INVOLVES: &str = "Give `mine` or `involves`, not both.";

/// What a search says when closed records were left out, for the command
/// line and for MCP alike.
const CLOSED_LEFT_OUT: &str = "Add --include-closed (includeClosed over MCP) to look there too.";

/// Every epic of a roadmap: by category, then those in none.
fn all_epics(view: RoadmapView) -> Vec<EpicView> {
    let mut epics: Vec<EpicView> = view
        .categories
        .into_iter()
        .flat_map(|category| category.epics)
        .collect();
    epics.extend(view.uncategorized);
    epics
}

/// Why `epic` is found for `wanted`, as sentences. Empty when it is not.
fn holds(view: &EpicView, wanted: &Wanted) -> Vec<String> {
    let epic: &Epic = &view.epic;
    let joined = |item: &Item| {
        epic.items
            .iter()
            .find(|join| &join.item == item)
            .map(|join| {
                format!(
                    "It holds {}, joined by {}.",
                    join.item.describe(),
                    join.by.describe()
                )
            })
    };
    let mut why = Vec::new();
    match wanted {
        Wanted::GitHub { repo, number } => {
            if epic
                .anchor
                .as_ref()
                .is_some_and(|anchor| &anchor.repo == repo && anchor.number == *number)
            {
                why.push(format!("Its GitHub issue is {repo}#{number}."));
            }
            for item in [
                Item::Issue {
                    repo: repo.clone(),
                    number: *number,
                },
                Item::PullRequest {
                    repo: repo.clone(),
                    number: *number,
                },
            ] {
                why.extend(joined(&item));
            }
        }
        Wanted::Decision(id) => {
            why.extend(joined(&Item::Decision {
                decision: id.clone(),
            }));
            if view.in_the_way.decisions.contains(id) {
                why.push(format!("Decision {id} is in its way."));
            }
        }
        Wanted::Question(id) => {
            why.extend(joined(&Item::Question {
                question: id.clone(),
            }));
            if view.in_the_way.questions.contains(id) {
                why.push(format!("Question {id} is in its way."));
            }
        }
        Wanted::Expectation(id) => {
            why.extend(joined(&Item::Expectation {
                expectation: id.clone(),
            }));
            if view.in_the_way.expectations.contains(id) {
                why.push(format!("Expectation {id} is in its way."));
            }
        }
    }
    why
}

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
    /// not a thread id is left aside. The device still identifies the agent.
    pub(crate) fn thread(&self) -> Option<ThreadId> {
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
            Command::Answer { id, answer } => self.answer(&id, answer).await,
            Command::Withdraw { id, close } => self.close(&id, CloseAs::Withdrawn, close).await,
            Command::NotADecision { id, close } => {
                self.close(&id, CloseAs::NotADecision, close).await
            }
            Command::Replace { id, by, close } => {
                self.close(&id, CloseAs::ReplacedBy(by), close).await
            }
            Command::Move {
                decisions,
                to,
                preview,
                person_said,
            } => {
                let decisions = with_words(decisions, person_said)?;
                if preview {
                    self.preview_moves(to, decisions).await
                } else {
                    self.move_decisions(to, decisions).await
                }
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
            Command::Gradings => self.gradings().await,
            Command::CancelGrading { id, reason } => self.cancel_grading(&id, reason).await,
            Command::Flush => self.flush().await,
            Command::Expectation { action } => self.expectation_command(action).await,
            Command::Question { action } => self.question_command(action).await,
            Command::Epic { action } => self.epic_command(action).await,
            Command::Category {
                action: CategoryCommand::List,
            } => self.categories().await,
            Command::Category {
                action: CategoryCommand::WhatsLeft { name },
            } => self.whats_left(RunScope::Category { category: name }).await,
            Command::Run {
                action: RunCommand::Read { id },
            } => self.roadmap_run(&id).await,
            Command::Team {
                action: TeamCommand::List,
            } => self.teams().await,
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
                    report: None,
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
                    waits_on: None,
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
    /// word about who may see it, it is a restricted one.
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
                moved: None,
            })
            .await
            .map_err(|error| {
                // Never kept here instead by itself: whoever filed it would
                // think that others can see it.
                let mut failure = Failure::from(error);
                if failure.kind == "notSetUp" {
                    failure.message.push_str(
                        " To keep this decision on this computer only, file it with `--local`.",
                    );
                }
                failure
            })?;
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
                        format!(
                            "Filed {id} in the team's register, restricted: only DCG team members, its decider and you can read it. Status: {status}."
                        )
                    }
                    (false, Visibility::Local) => {
                        format!("Filed {id} on this computer only (local). Status: {status}.")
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
                    // An inbox is its owner's alone, whatever is in it.
                    Visibility::Team | Visibility::Restricted => "the inbox of the team's register",
                    Visibility::Local => "the inbox on this computer",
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

    /// Checks that a call to the service goes out as this person's agent.
    /// `DECISIONS_TOKEN` can put another token in the place of the one
    /// `decide setup` checked: with a person's own, the register would
    /// neither hold the call to an agent's limits nor mark it. `what` names
    /// the step ("this move"), and `failed` words a service that did not
    /// say who the token belongs to.
    pub(crate) async fn check_sender(
        &self,
        hub: &Hub,
        what: &str,
        failed: fn(HubError) -> Failure,
    ) -> Result<(), Failure> {
        let connection = hub.check_connection().await;
        let Some(me) = connection.me else {
            return Err(failed(HubError::Unavailable(
                decisions_client::Unavailable {
                    state: connection.state,
                    message: connection.message.unwrap_or_default(),
                },
            )));
        };
        if !me
            .device
            .is_some_and(|device| device.kind == DeviceKind::Agent)
        {
            return Err(Failure::not_set_up(format!(
                "The token in use belongs to a person's own device, so {what} would not be marked as an agent's. Nothing was sent. Give the tool an agent token: check DECISIONS_TOKEN, or run `decide setup`.",
            )));
        }
        if &me.login != hub.login() {
            return Err(Failure::not_set_up(format!(
                "The token in use belongs to {}, and this tool is set up for {}. Nothing was sent. Check DECISIONS_TOKEN, or run `decide setup`.",
                me.login,
                hub.login()
            )));
        }
        Ok(())
    }

    /// `decide answer`: records the answer the person the tool works for
    /// gave somewhere else, such as in a chat with the agent, on a decision
    /// kept on this computer only, at the version that was read and with
    /// the person's own words. A decision the team's service keeps (D- or
    /// S-) is refused here, before anything is sent: other people read it
    /// and wait on it, so only its decider answers it, in PR Status. The
    /// register holds the same limit and marks the answer
    /// (`Decision::record_outcome_by_agent`). What the answer plans waits
    /// for the person's own confirmation.
    pub async fn answer(&self, id: &DecisionId, answering: Answering) -> Outcome {
        if id.store() != StoreKind::Local {
            return Err(Failure::bad_input(format!(
                "`decide answer` records an answer only on a decision kept on this computer only, such as L-3. {id} is kept in the team's register, where other people read it and wait on it: only its decider can answer it, in PR Status. Nothing was sent."
            )));
        }
        let answer = match (answering.what.option, answering.what.other) {
            (Some(option), None) => Answer::option(option),
            (None, Some(text)) => Answer::Other { text },
            _ => {
                return Err(Failure::bad_input(
                    "Give the answer as --option <ID> or as --other \"<their words>\", not both.",
                ));
            }
        };
        let hub = self.hub().await?;
        let recorded = hub
            .record_outcome(
                id,
                RecordOutcomeRequest {
                    expected_version: answering.version.get(),
                    answer,
                    note: answering.note,
                    person_said: Some(answering.person_said),
                    thread: self.thread(),
                    trusted_grading: false,
                },
            )
            .await?;
        Ok(answer_receipt(&recorded))
    }

    /// `decide withdraw`, `decide not-a-decision` and `decide replace`:
    /// closes a decision in the name of the person the tool works for, at
    /// the version that was read. It is sent once and never again at a
    /// newer version: a decision that changed may be one to keep. The
    /// register says which decisions an agent may close, and marks it.
    pub async fn close(&self, id: &DecisionId, how: CloseAs, close: Closing) -> Outcome {
        if let CloseAs::ReplacedBy(by) = &how
            && id.store() == StoreKind::Service
            && by.store() != StoreKind::Service
        {
            // Core refuses it too. Here nothing about a local decision
            // is sent, the reason included.
            return Err(Failure::bad_input(format!(
                "{by} is kept only on this computer. Name a decision in the team's register, such as D-15. Nothing was sent."
            )));
        }
        let hub = self.hub().await?;
        if id.store() == StoreKind::Service {
            // This computer's register is always opened as an agent's.
            self.check_sender(&hub, "closing it", Failure::from).await?;
        }
        let expected_version = close.version.get();
        let reason = Some(close.reason);
        let thread = self.thread();
        let closed = match how {
            CloseAs::Withdrawn => {
                hub.withdraw(
                    id,
                    WithdrawRequest {
                        expected_version,
                        reason,
                        thread,
                    },
                )
                .await?
            }
            CloseAs::NotADecision => {
                hub.not_a_decision(
                    id,
                    NotADecisionRequest {
                        expected_version,
                        reason,
                        thread,
                    },
                )
                .await?
            }
            CloseAs::ReplacedBy(by) => {
                if by.store() != id.store() {
                    // A register checks that `by` is there only among its
                    // own decisions, and this cannot be taken back.
                    hub.read(&by).await?;
                }
                hub.replace(
                    id,
                    ReplaceRequest {
                        expected_version,
                        by,
                        reason,
                        thread,
                    },
                )
                .await?
            }
        };
        Ok(close_receipt(&closed.decision))
    }

    /// `decide regrade`: asks for a decision to be graded, the first time
    /// or again, on a computer of the person this tool is signed in as. The
    /// decision stays with its decider while it is graded.
    pub async fn regrade(&self, id: &DecisionId, reason: Option<String>) -> Outcome {
        let hub = self.hub().await?;
        let regrade = hub.request_regrade(id, RegradeRequest { reason }).await?;
        let asked = if regrade.decision.decision.grading.is_some() {
            format!("Asked for {id} to be graded again.")
        } else {
            format!("Asked for a grading of {id}.")
        };
        let runs = match &regrade.job.state {
            JobState::Claimed { claim } => format!("{} is grading it now.", claim.computer),
            _ => format!(
                "It runs on a computer of {} that carries out decisions.",
                regrade.job.run_by
            ),
        };
        Ok(Output::new(
            format!(
                "{asked} {runs} It stays with its decider meanwhile. Status: {}.",
                render::status_words(&regrade.decision.decision.status)
            ),
            json!({ "decision": regrade.decision, "job": regrade.job }),
        ))
    }

    /// `decide gradings`: the gradings asked for that are for the computers
    /// of the person this tool is signed in as and have not finished: the
    /// ones that wait, the ones that failed, and the ones a computer is
    /// making now. Oldest first, from both registers.
    pub async fn gradings(&self) -> Outcome {
        let hub = self.hub().await?;
        let listed = hub.list_jobs(false).await?;
        let now = chrono::Utc::now();
        let jobs: Vec<_> = listed
            .value
            .jobs
            .iter()
            .filter(|job| !job.is_finished())
            .collect();
        let mut lines: Vec<String> = jobs
            .iter()
            .map(|job| render::grading_job(job, now))
            .collect();
        if jobs.is_empty() {
            lines.push(format!(
                "No grading waits for a computer of {}.",
                hub.login()
            ));
        } else if jobs.iter().any(|job| job.is_waiting(now)) {
            lines.push(
                "A waiting one runs on a computer of yours with \"Run the gradings asked for on this computer\" on. Cancel one with: decide cancel-grading <id>"
                    .to_owned(),
            );
        }
        if let Some(missing) = &listed.team_missing {
            lines.push(render::team_missing(missing));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "jobs": jobs,
                "teamMissing": missing_json(listed.team_missing.as_ref()),
            }),
        ))
    }

    /// `decide cancel-grading`: cancels the grading of a decision that
    /// waits for a computer, so that none takes it. The register lets the
    /// person whose computers would grade it and the decider do this, and
    /// leaves a grading that a computer is making now alone.
    pub async fn cancel_grading(&self, id: &DecisionId, reason: Option<String>) -> Outcome {
        let hub = self.hub().await?;
        let cancelled = hub
            .cancel_grading(id, CancelGradingRequest { reason })
            .await?;
        Ok(Output::new(
            format!(
                "Cancelled the grading of {id} that was waiting. No computer will take it. Status: {}.",
                render::status_words(&cancelled.decision.decision.status)
            ),
            json!({ "decision": cancelled.decision }),
        ))
    }

    // ------------------------------------------------------------------
    // Expectations, questions and the roadmap live only in the team's
    // register. Setting and moving an expectation reach it at once or
    // fail. Neither belongs in the outbox.

    async fn expectation_command(&self, action: ExpectationCommand) -> Outcome {
        match action {
            ExpectationCommand::List { who, team, parent } => {
                let Involving {
                    involves,
                    mine,
                    waits_on,
                    show,
                    limit,
                    cursor,
                } = who;
                self.expectations(ExpectationListArgs {
                    involves,
                    mine,
                    waits_on,
                    team,
                    parent,
                    show,
                    limit,
                    cursor,
                })
                .await
            }
            ExpectationCommand::Read { id } => self.expectation(&id).await,
            ExpectationCommand::Trace { id } => self.trace(&id).await,
            ExpectationCommand::Find { search } => self.find_expectations(find_args(search)).await,
            ExpectationCommand::Move {
                id,
                action,
                version,
                due,
                because,
                text,
            } => {
                let text = match text.as_slice() {
                    [] => None,
                    [one] if one == "-" => Some(self.read_input(None)?),
                    _ => Some(text.join(" ")),
                };
                let cause = because
                    .as_deref()
                    .map(crate::links::parse_cause)
                    .transpose()
                    .map_err(Failure::bad_input)?;
                let movement = action
                    .movement(text, due, cause)
                    .map_err(Failure::bad_input)?;
                self.move_expectation(&id, version, movement).await
            }
            ExpectationCommand::Set {
                of,
                team,
                due,
                why,
                parent,
                project,
                about,
                key,
                what,
            } => {
                // A single `-` is what is expected on standard input.
                let what = if what.len() == 1 && what[0] == "-" {
                    self.read_input(None)?
                } else {
                    what.join(" ")
                };
                let expected_of = match (of, team) {
                    (Some(login), None) => NewParty::Person { login },
                    (None, Some(team)) => NewParty::Team { team },
                    _ => {
                        return Err(Failure::bad_input(
                            "Say who it is expected of: --of <login> or --team <name>, not both.",
                        ));
                    }
                };
                let about = about
                    .iter()
                    .map(|text| parse_about(text))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(Failure::bad_input)?;
                self.set_expectation(
                    NewExpectation {
                        what,
                        why: why.unwrap_or_default(),
                        expected_of,
                        due,
                        parent,
                        project,
                        about,
                    },
                    key,
                )
                .await
            }
        }
    }

    async fn question_command(&self, action: QuestionCommand) -> Outcome {
        match action {
            QuestionCommand::List { who } => {
                let Involving {
                    involves,
                    mine,
                    waits_on,
                    show,
                    limit,
                    cursor,
                } = who;
                self.questions(QuestionListArgs {
                    involves,
                    mine,
                    waits_on,
                    show,
                    limit,
                    cursor,
                })
                .await
            }
            QuestionCommand::Read { id } => self.question(&id).await,
            QuestionCommand::Find { search } => self.find_questions(find_args(search)).await,
        }
    }

    async fn epic_command(&self, action: EpicCommand) -> Outcome {
        match action {
            EpicCommand::List {
                category,
                uncategorized,
                project,
                area,
                show,
            } => {
                self.epics(EpicListArgs {
                    category,
                    uncategorized,
                    project,
                    area,
                    show,
                })
                .await
            }
            EpicCommand::Read { id } => self.epic(&id).await,
            EpicCommand::WhatsLeft { id } => self.whats_left(RunScope::Epic { epic: id }).await,
            EpicCommand::Qa { id } => self.epic_qa(&id).await,
            EpicCommand::Find {
                text,
                item,
                include_closed,
                limit,
            } => match item {
                Some(item) => {
                    let wanted = parse_wanted(&item).map_err(Failure::bad_input)?;
                    self.epics_holding(&wanted, include_closed).await
                }
                None => {
                    self.find_epics(TextSearch {
                        text: text.join(" "),
                        include_closed,
                        limit,
                    })
                    .await
                }
            },
        }
    }

    /// `decide expectation list`: a page of expectations, newest first.
    pub async fn expectations(&self, args: ExpectationListArgs) -> Outcome {
        if args.mine && args.involves.is_some() {
            return Err(Failure::bad_input(MINE_OR_INVOLVES));
        }
        let hub = self.hub().await?;
        let involves = if args.mine {
            Some(hub.login().clone())
        } else {
            args.involves
        };
        let page = hub
            .expectations(ListExpectationsQuery {
                involves,
                waits_on: args.waits_on,
                team: args.team,
                parent: args.parent,
                show: Some(args.show.expectations()),
                cursor: args.cursor,
                limit: args.limit,
            })
            .await
            .map_err(team_only)?;
        let mut lines: Vec<String> = page.items.iter().map(render::expectation_row).collect();
        if page.items.is_empty() {
            lines.push("No expectations match.".to_owned());
        }
        if let Some(cursor) = &page.next_cursor {
            lines.push(format!("There are more. Next page: --cursor {cursor}"));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({ "expectations": page.items, "nextCursor": page.next_cursor }),
        ))
    }

    /// `decide expectation read`: one expectation in full.
    pub async fn expectation(&self, id: &ExpectationId) -> Outcome {
        let hub = self.hub().await?;
        let view = hub.expectation(id).await.map_err(team_only)?.expectation;
        Ok(Output::new(
            render::expectation(&view, hub.login()),
            json!({ "expectation": view }),
        ))
    }

    /// `decide expectation trace`: why an expectation is late or was not
    /// met, down to where it slipped first.
    pub async fn trace(&self, id: &ExpectationId) -> Outcome {
        let hub = self.hub().await?;
        let trace = hub.trace_expectation(id).await.map_err(team_only)?;
        Ok(Output::new(
            render::trace(&trace),
            json!({ "trace": trace }),
        ))
    }

    /// `decide expectation find`: expectations that hold any of the words,
    /// the best match first.
    pub async fn find_expectations(&self, args: TextSearch) -> Outcome {
        let words = search_words(&args.text)?;
        let hub = self.hub().await?;
        let show = Show::of(args.include_closed).expectations();
        let (read, complete) = every_page(|cursor| {
            hub.expectations(ListExpectationsQuery {
                show: Some(show),
                cursor,
                limit: Some(MAX_PAGE_SIZE),
                ..ListExpectationsQuery::default()
            })
        })
        .await
        .map_err(team_only)?;
        let searched = read.len();
        let found = search::rank(
            read,
            &words,
            |view| search::expectation_text(&view.expectation),
            find_limit(args.limit),
        );
        let mut lines: Vec<String> = found.iter().map(render::expectation_row).collect();
        if found.is_empty() {
            lines.push("No expectation like this was found.".to_owned());
        }
        lines.extend(search_notes(args.include_closed, complete, searched));
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "expectations": found,
                "searched": searched,
                "complete": complete,
                "includeClosed": args.include_closed,
            }),
        ))
    }

    /// Make one move on the terms the agent read. Never fetch a newer
    /// version: agreeing to it could mean agreeing to a different date.
    pub async fn move_expectation(
        &self,
        id: &ExpectationId,
        version: NonZeroU64,
        movement: Move,
    ) -> Outcome {
        if let Some(Cause::Decision { decision }) = movement.cause()
            && decision.store() != StoreKind::Service
        {
            return Err(Failure::bad_input(format!(
                "{decision} is kept only on this computer. Name a decision in the team's register, such as D-15."
            )));
        }
        let hub = self.hub().await?;
        self.check_sender(&hub, "this move", team_only).await?;
        let kind = movement.kind();
        let moved = hub
            .move_expectation(
                id,
                MoveExpectationRequest {
                    version: version.get(),
                    thread: self.thread(),
                    movement,
                },
            )
            .await
            .map_err(team_only)?;
        Ok(move_receipt(&moved.expectation, kind))
    }

    /// `decide expectation set`: sets an expectation in the name of the
    /// person the tool works for. It reaches whoever it is expected of at
    /// once, and the register marks it as set by an agent.
    pub async fn set_expectation(
        &self,
        mut filing: NewExpectation,
        key: Option<IdempotencyKey>,
    ) -> Outcome {
        // One line, as the register asks: what came wrapped is joined.
        filing.what = filing.what.split_whitespace().collect::<Vec<_>>().join(" ");
        let hub = self.hub().await?;
        let thread = self.thread();
        let of = match &filing.expected_of {
            NewParty::Person { login } => login.to_string(),
            NewParty::Team { team } => format!("team:{team}"),
        };
        let key = match key {
            Some(key) => key,
            None => expectation_key(
                thread.as_ref(),
                hub.login(),
                &of,
                &filing.due.to_string(),
                &filing.what,
            )
            .map_err(Failure::bad_input)?,
        };
        let filed = hub
            .file_expectation(FileExpectationRequest {
                key: key.clone(),
                expectation: filing,
                thread,
            })
            .await
            .map_err(team_only)?;
        let view = &filed.expectation;
        let held = &view.expectation;
        let first = if filed.already_existed {
            format!(
                "Already set as {}: this key set it before, and nothing new was made.",
                held.id
            )
        } else {
            format!(
                "Set {} in the team's register, in {}'s name. It is marked as set by an agent.",
                held.id, held.expected_by
            )
        };
        let waits = expectation_status(view);
        let link = render::expectation_link_line(view);
        let text = format!(
            "{first}\n{waits} To change it or take it back in {}'s name: decide expectation move {} <move> --version {}\nPut this line in your last message, so {} knows what was set in their name:\n{link}",
            held.expected_by, held.id, held.version, held.expected_by
        );
        Ok(Output::new(
            text,
            json!({
                "set": true,
                "alreadyExisted": filed.already_existed,
                "id": held.id,
                "key": key,
                "link": link,
                "expectation": view,
            }),
        ))
    }

    /// `decide question list`: a page of questions, newest first.
    pub async fn questions(&self, args: QuestionListArgs) -> Outcome {
        if args.mine && args.involves.is_some() {
            return Err(Failure::bad_input(MINE_OR_INVOLVES));
        }
        let hub = self.hub().await?;
        let involves = if args.mine {
            Some(hub.login().clone())
        } else {
            args.involves
        };
        let page = hub
            .questions(ListQuestionsQuery {
                involves,
                waits_on: args.waits_on,
                needs_telling: None,
                show: Some(args.show.questions()),
                cursor: args.cursor,
                limit: args.limit,
            })
            .await
            .map_err(team_only)?;
        let mut lines: Vec<String> = page.items.iter().map(render::question_row).collect();
        if page.items.is_empty() {
            lines.push("No questions match.".to_owned());
        }
        if let Some(cursor) = &page.next_cursor {
            lines.push(format!("There are more. Next page: --cursor {cursor}"));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({ "questions": page.items, "nextCursor": page.next_cursor }),
        ))
    }

    /// `decide question read`: one question in full.
    pub async fn question(&self, id: &QuestionId) -> Outcome {
        let hub = self.hub().await?;
        let view = hub.question(id).await.map_err(team_only)?.question;
        Ok(Output::new(
            render::question(&view, hub.login()),
            json!({ "question": view }),
        ))
    }

    /// `decide question find`: questions that hold any of the words, the
    /// best match first.
    pub async fn find_questions(&self, args: TextSearch) -> Outcome {
        let words = search_words(&args.text)?;
        let hub = self.hub().await?;
        let show = Show::of(args.include_closed).questions();
        let (read, complete) = every_page(|cursor| {
            hub.questions(ListQuestionsQuery {
                show: Some(show),
                cursor,
                limit: Some(MAX_PAGE_SIZE),
                ..ListQuestionsQuery::default()
            })
        })
        .await
        .map_err(team_only)?;
        let searched = read.len();
        let found = search::rank(
            read,
            &words,
            |view| search::question_text(&view.question),
            find_limit(args.limit),
        );
        let mut lines: Vec<String> = found.iter().map(render::question_row).collect();
        if found.is_empty() {
            lines.push("No question like this was found.".to_owned());
        }
        lines.extend(search_notes(args.include_closed, complete, searched));
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "questions": found,
                "searched": searched,
                "complete": complete,
                "includeClosed": args.include_closed,
            }),
        ))
    }

    async fn roadmap(&self, show: Show, area: Option<Area>) -> Result<RoadmapView, Failure> {
        let hub = self.hub().await?;
        hub.roadmap(ReadRoadmapQuery {
            show: Some(show.epics()),
            area,
            detail: None,
            releases: None,
            category: None,
        })
        .await
        .map_err(team_only)
    }

    /// `decide epic list`: the roadmap's epics, by category.
    pub async fn epics(&self, args: EpicListArgs) -> Outcome {
        if args.category.is_some() && args.uncategorized {
            return Err(Failure::bad_input(
                "Give `category` or `uncategorized`, not both.",
            ));
        }
        let mut view = self.roadmap(args.show, args.area).await?;
        if let Some(name) = &args.category {
            let has = |view: &RoadmapView| {
                view.categories
                    .iter()
                    .any(|held| &held.category.name == name)
            };
            // With an area the roadmap leaves out a category with no epic
            // in it: whether the name exists is asked of the whole one.
            let every = match args.area {
                Some(_) if !has(&view) => Some(self.roadmap(args.show, None).await?),
                _ => None,
            };
            let known = every.as_ref().unwrap_or(&view);
            if !has(known) {
                let names: Vec<String> = known
                    .categories
                    .iter()
                    .map(|held| held.category.name.to_string())
                    .collect();
                return Err(Failure::bad_input(if names.is_empty() {
                    format!("There is no category named {name}. The roadmap has no categories.")
                } else {
                    format!(
                        "There is no category named {name}. The categories are: {}.",
                        names.join(", ")
                    )
                }));
            }
            view.categories.retain(|held| &held.category.name == name);
            view.uncategorized.clear();
        }
        if args.uncategorized {
            view.categories.clear();
        }
        if let Some(project) = &args.project {
            let keep = |epic: &EpicView| epic.epic.project.as_ref() == Some(project);
            for held in &mut view.categories {
                held.epics.retain(keep);
            }
            view.uncategorized.retain(keep);
        }
        let mut lines = Vec::new();
        for held in &view.categories {
            if held.epics.is_empty() {
                continue;
            }
            lines.push(format!(
                "{} ({})  {}",
                render::flat(&held.category.title),
                held.category.name,
                render::rollup_words(&held.rollup)
            ));
            lines.extend(
                held.epics
                    .iter()
                    .map(|epic| format!("  {}", render::epic_row(epic))),
            );
        }
        if !view.uncategorized.is_empty() {
            lines.push(format!(
                "No category  {}",
                render::rollup_words(&view.uncategorized_rollup)
            ));
            lines.extend(
                view.uncategorized
                    .iter()
                    .map(|epic| format!("  {}", render::epic_row(epic))),
            );
        }
        if lines.is_empty() {
            lines.push("No epics match.".to_owned());
        }
        Ok(Output::new(
            lines.join("\n"),
            serde_json::to_value(&view).unwrap_or(Value::Null),
        ))
    }

    /// `decide epic read`: one epic in full.
    pub async fn epic(&self, id: &EpicId) -> Outcome {
        let hub = self.hub().await?;
        let view = hub.epic(id).await.map_err(team_only)?.epic;
        Ok(Output::new(render::epic(&view), json!({ "epic": view })))
    }

    /// `decide epic find <words>`: epics whose title, summary, category or
    /// GitHub issue title holds any of the words, the best match first.
    pub async fn find_epics(&self, args: TextSearch) -> Outcome {
        let words = search_words(&args.text)?;
        let epics = all_epics(self.roadmap(Show::of(args.include_closed), None).await?);
        let searched = epics.len();
        let found = search::rank(
            epics,
            &words,
            |view| search::epic_text(&view.epic),
            find_limit(args.limit),
        );
        let mut lines: Vec<String> = found.iter().map(render::epic_row).collect();
        if found.is_empty() {
            lines.push("No epic like this was found.".to_owned());
        }
        lines.extend(search_notes(args.include_closed, true, searched));
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "epics": found,
                "searched": searched,
                "complete": true,
                "includeClosed": args.include_closed,
            }),
        ))
    }

    /// `decide epic find --item`: the epics that hold `wanted`, whose
    /// GitHub issue it is, or that it is in the way of.
    pub async fn epics_holding(&self, wanted: &Wanted, include_closed: bool) -> Outcome {
        let epics = all_epics(self.roadmap(Show::of(include_closed), None).await?);
        let mut found = Vec::new();
        let mut reasons = Map::new();
        let mut lines = Vec::new();
        for view in epics {
            let why = holds(&view, wanted);
            if why.is_empty() {
                continue;
            }
            lines.push(render::epic_row(&view));
            lines.extend(why.iter().map(|line| format!("     {line}")));
            reasons.insert(view.epic.id.to_string(), json!(why));
            found.push(view);
        }
        if found.is_empty() {
            lines.push(format!(
                "No epic holds {}, and it is in no epic's way.",
                wanted.describe()
            ));
            if matches!(wanted, Wanted::GitHub { .. }) {
                lines.push(
                    "Only what was joined to an epic itself counts. For a pull request, look for the issue it closes too."
                        .to_owned(),
                );
            }
        }
        if !include_closed {
            lines.push(format!(
                "Epics that are done or dropped were not searched. {CLOSED_LEFT_OUT}"
            ));
        }
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "item": wanted.describe(),
                "epics": found,
                "reasons": reasons,
                "includeClosed": include_closed,
            }),
        ))
    }

    /// `decide epic whats-left` and `decide category whats-left`: the
    /// latest answer to "What's left?" about one epic or one category, and
    /// where the latest run stands when it is not that one. Read only: a
    /// person asks for a run, in the app or on the web page.
    pub async fn whats_left(&self, scope: RunScope) -> Outcome {
        let hub = self.hub().await?;
        let mut query = ListRoadmapRunsQuery {
            kind: Some(RunKind::WhatsLeft),
            ..ListRoadmapRunsQuery::default()
        };
        match &scope {
            RunScope::Epic { epic } => query.epic = Some(epic.clone()),
            RunScope::Category { category } => query.category = Some(category.clone()),
            RunScope::Everything { .. } => query.about = Some(ScopeKind::Everything),
        }
        let found = hub
            .roadmap_runs(query)
            .await
            .map_err(team_only)?
            .scopes
            .into_iter()
            .find(|held| held.scope == scope);
        let (latest, answer) = match &found {
            Some(held) => {
                let answer = match held.answer.as_ref() {
                    Some(answer) => Some(answer),
                    None => held
                        .latest
                        .state
                        .kind()
                        .eq(&decisions_core::roadmap::runs::RunStateKind::Done)
                        .then_some(&held.latest),
                };
                (Some(&held.latest), answer)
            }
            None => (None, None),
        };
        Ok(Output::new(
            render::whats_left(&scope, latest, answer),
            json!({ "scope": scope, "latest": latest, "answer": answer }),
        ))
    }

    /// `decide run read`: where one run of a roadmap job stands, and its
    /// answer once it has one. Read only: the thread of a QA run reads its
    /// own run with it between steps, to know when it was stopped.
    pub async fn roadmap_run(&self, id: &RoadmapRunId) -> Outcome {
        let hub = self.hub().await?;
        let run = hub.roadmap_run(id).await.map_err(team_only)?.run;
        Ok(Output::new(render::run(&run), json!({ "run": run })))
    }

    /// `decide epic qa`: what QA has shown of one epic, the latest finished
    /// QA run that had it in scope, and how each check that covers it came
    /// out. Read only: a person asks for QA, in the app or on the web page.
    pub async fn epic_qa(&self, id: &EpicId) -> Outcome {
        let hub = self.hub().await?;
        let shown = hub
            .qa_coverage(QaCoverageQuery {
                epic: Some(id.clone()),
                ..QaCoverageQuery::default()
            })
            .await
            .map_err(team_only)?;
        let coverage = shown
            .epics
            .into_iter()
            .find(|held| &held.epic == id)
            .map_or(QaCoverage::NeverRun, |held| held.coverage);
        let run = match coverage.run() {
            Some(run) => Some(hub.roadmap_run(run).await.map_err(team_only)?.run),
            None => None,
        };
        Ok(Output::new(
            render::epic_qa(id, &coverage, run.as_ref()),
            json!({ "epic": id, "coverage": coverage, "run": run, "branch": shown.branch }),
        ))
    }

    /// `decide category list`: every category, with how many open and
    /// closed epics it has.
    pub async fn categories(&self) -> Outcome {
        let view = self.roadmap(Show::All, None).await?;
        let count = |epics: &[EpicView]| {
            let open = epics.iter().filter(|epic| epic.epic.is_open()).count();
            (open, epics.len() - open)
        };
        let mut lines = Vec::new();
        let mut rows = Vec::new();
        for held in &view.categories {
            let (open, closed) = count(&held.epics);
            lines.push(render::category(&held.category, open, closed));
            rows.push(json!({ "category": held.category, "open": open, "closed": closed }));
        }
        if view.categories.is_empty() {
            lines.push("The roadmap has no categories yet.".to_owned());
        }
        let (open, closed) = count(&view.uncategorized);
        lines.push(format!(
            "In no category: {open} open, {closed} done or dropped."
        ));
        Ok(Output::new(
            lines.join("\n"),
            json!({
                "categories": rows,
                "uncategorized": {"open": open, "closed": closed},
            }),
        ))
    }

    /// `decide team list`: the teams something can be expected of.
    pub async fn teams(&self) -> Outcome {
        let hub = self.hub().await?;
        let teams = hub.teams().await.map_err(team_only)?.teams;
        let mut lines: Vec<String> = teams.iter().map(render::team).collect();
        if teams.is_empty() {
            lines.push("There are no teams yet. An admin makes them in PR Status.".to_owned());
        }
        Ok(Output::new(lines.join("\n"), json!({ "teams": teams })))
    }
}

/// What a search says under what it found: that closed records were left
/// out, and that only the newest were read.
fn search_notes(include_closed: bool, complete: bool, searched: usize) -> Vec<String> {
    let mut notes = Vec::new();
    if !include_closed {
        notes.push(format!("Closed ones were not searched. {CLOSED_LEFT_OUT}"));
    }
    if !complete {
        notes.push(format!(
            "Only the newest {searched} were searched. Narrow it with `list` and its filters."
        ));
    }
    notes
}

fn find_args(search: Search) -> TextSearch {
    TextSearch {
        text: search.text.join(" "),
        include_closed: search.include_closed,
        limit: search.limit,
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

/// What `--team`, `--restricted` and `--local` say, when one was given.
pub fn visibility_of(place: Where) -> Option<Visibility> {
    if place.team {
        Some(Visibility::Team)
    } else if place.restricted {
        Some(Visibility::Restricted)
    } else if place.local {
        Some(Visibility::Local)
    } else {
        None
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
