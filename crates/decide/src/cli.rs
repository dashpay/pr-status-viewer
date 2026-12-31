//! The command line: what `decide` can be asked.
//!
//! There is no command here that answers a decision, confirms what an
//! answer runs, puts a decision aside or settles an inbox draft, and none
//! may be added: those are a person's. A test walks this list and fails on
//! a name that sounds like one. Three commands close a decision without an
//! answer, for a person who asked for it: `withdraw`, `not-a-decision` and
//! `replace`. One moves a decision from this computer to the team's
//! register, for a person who asked for that one to be moved: `move`.
//! Expectation moves are values of one command, never commands that could
//! answer a decision.

use std::num::NonZeroU64;
use std::path::PathBuf;

use chrono::NaiveDate;
use clap::{Args, Parser, Subcommand, ValueEnum};
use decisions_core::api::StatusFilter;
use decisions_core::decision::{OptionEffort, Visibility};
use decisions_core::expectation::{Cause, Move};
use decisions_core::ids::{
    CategoryName, DecisionId, EpicId, ExpectationId, IdempotencyKey, LinkId, Login, OptionId,
    QuestionId, Repo, RoadmapRunId, TeamName, ThreadId,
};
use decisions_core::roadmap::Area;

const AFTER_HELP: &str = "\
Exit codes:
  0  Done.
  1  A register refused it. The refusal is printed as the register gave it.
  2  The service could not be reached, and nothing was queued.
  3  What was given to the tool is not usable: an argument, a file, JSON.
  4  The tool is not set up, or not signed in. Run `decide setup`.

Start with `decide guide`. This tool files decisions and describes them. It
never answers one itself: only the decider does, in PR Status or on the web
page. When your person told you their answer to a decision kept on this
computer only, it records that answer with their words (`decide answer`).
It can close one your person decides, only when they asked for it (`decide
withdraw`, `decide not-a-decision`, `decide replace`), and move one from this
computer to the team's register, only when they asked for that one to be
moved (`decide move`).
It can set an expectation in your person's name (`decide expectation set`)
or move one when they told you to (`decide expectation move`).
Questions and the roadmap are read only.";

/// The whole command line.
#[derive(Debug, Parser)]
#[command(
    name = "decide",
    version,
    about = "File a decision that is a person's to take, instead of leaving it as prose",
    after_help = AFTER_HELP
)]
pub struct Cli {
    /// Print exactly one JSON document, also for an error
    #[arg(long, global = true)]
    pub json: bool,

    /// The folder the tool keeps its files in, when it is not the usual one
    #[arg(long, global = true, env = "DECISIONS_HOME", value_name = "DIR")]
    pub home: Option<PathBuf>,

    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// Where a filing comes from.
#[derive(Debug, Clone, Args, Default)]
pub struct Input {
    /// The JSON file to read. Standard input when not given, or when it is `-`
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
}

/// Who may see what is filed.
#[derive(Debug, Clone, Copy, Args, Default)]
pub struct Where {
    /// File it in the team's register, where everyone on the team can read
    /// it
    #[arg(long, conflicts_with_all = ["restricted", "local"])]
    pub team: bool,
    /// File it in the team's register, for DCG team members, its decider
    /// and whoever files it only. This is also what happens when no flag is
    /// given and the JSON does not say
    #[arg(long, conflicts_with = "local")]
    pub restricted: bool,
    /// Keep it on this computer only. For something trivial, or when there
    /// is no team service
    #[arg(long)]
    pub local: bool,
}

/// One command.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Set the tool up: the service's address, your login, and an agent
    /// token read from standard input
    Setup {
        /// The address of the team's decisions service. Leave it out to
        /// use only the register on this computer
        #[arg(long, value_name = "ADDRESS")]
        url: Option<String>,
        /// Your GitHub login: who the tool files for
        #[arg(long)]
        login: Login,
    },
    /// Show how the tool is set up and whether the service answers
    Status,
    /// Look for decisions like the one you are about to file
    Find {
        /// Words of the question
        #[arg(required = true, value_name = "TEXT")]
        text: Vec<String>,
        /// Only decisions about this repository
        #[arg(long, value_name = "OWNER/NAME")]
        project: Option<Repo>,
        /// Also look among decisions that are answered or closed
        #[arg(long)]
        include_closed: bool,
    },
    /// File a decision, read as JSON
    File {
        /// Who may see it.
        #[command(flatten)]
        place: Where,
        /// Where the JSON is read from.
        #[command(flatten)]
        input: Input,
        /// The key to file under, when the one worked out from the thread
        /// and the question will not do
        #[arg(long)]
        key: Option<IdempotencyKey>,
    },
    /// Show one decision
    Read {
        /// The decision's id, such as D-12 or L-3
        id: DecisionId,
    },
    /// List decisions
    List {
        /// The decisions that wait for your answer, most important first
        #[arg(long, conflicts_with_all = ["status", "decider", "mine"])]
        needs_me: bool,
        /// Only these statuses, with commas: needsYou,grading. The open
        /// ones when not given
        #[arg(long, value_name = "KEYS", value_parser = parse_statuses)]
        status: Option<StatusFilter>,
        /// Only decisions about this repository
        #[arg(long, value_name = "OWNER/NAME")]
        project: Option<Repo>,
        /// Only decisions for this decider
        #[arg(long, value_name = "LOGIN", conflicts_with = "mine")]
        decider: Option<Login>,
        /// Only decisions that are yours to answer
        #[arg(long)]
        mine: bool,
        /// How many to show
        #[arg(long)]
        limit: Option<u32>,
        /// Where the page starts: the cursor the page before gave
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Change fields of a decision, read as a JSON list of changes
    Update {
        /// The decision's id
        id: DecisionId,
        /// Where the JSON is read from.
        #[command(flatten)]
        input: Input,
    },
    /// Add, edit or remove an option of a decision
    Option {
        /// What to do with the option.
        #[command(subcommand)]
        action: OptionCommand,
    },
    /// Add or remove a link of a decision
    Link {
        /// What to do with the link.
        #[command(subcommand)]
        action: LinkCommand,
    },
    /// Comment on a decision
    Comment {
        /// The decision's id
        id: DecisionId,
        /// Post it as the reply to a question the decider asked the grader.
        /// It shows under that question on the decision
        #[arg(long)]
        reply: bool,
        /// The comment. A single `-` reads it from standard input, which
        /// keeps quotes, backticks and new lines as they are
        #[arg(required = true, value_name = "TEXT")]
        text: Vec<String>,
    },
    /// Record the answer your person gave you, on a decision kept on this
    /// computer only (L-3), with their own words. Only when they told you
    /// their answer: never an answer of your own, and never a team or a
    /// restricted decision
    Answer {
        /// The decision's id, such as L-3. Only a local decision
        id: DecisionId,
        /// How it is answered.
        #[command(flatten)]
        answer: Answering,
    },
    /// Take back a decision that no longer matters, in your person's name
    /// and only when they asked for it. It cannot be opened again
    Withdraw {
        /// The decision's id, such as D-12 or L-3
        id: DecisionId,
        /// How it is closed.
        #[command(flatten)]
        close: Closing,
    },
    /// Close a choice that did not need a person, in your person's name and
    /// only when they asked for it. It cannot be opened again
    NotADecision {
        /// The decision's id, such as D-12 or L-3
        id: DecisionId,
        /// How it is closed.
        #[command(flatten)]
        close: Closing,
    },
    /// Say that another decision took this one's place, in your person's
    /// name and only when they asked for it. It cannot be opened again
    Replace {
        /// The decision that is closed, such as D-12 or L-3
        id: DecisionId,
        /// The decision that takes its place. It stays as it is
        #[arg(long, value_name = "D-N|L-N")]
        by: DecisionId,
        /// How it is closed.
        #[command(flatten)]
        close: Closing,
    },
    /// Move decisions from this computer to the team's register, in your
    /// person's name and only when they asked for those to be moved.
    /// Everyone on the team can read them then, or only a restricted
    /// decision's readers, as --to says. It cannot be taken back. Look first
    /// with --preview
    Move {
        /// The decisions to move, each with the version you read, as L-3@2.
        /// With --preview the version can be left out
        #[arg(required = true, value_name = "L-N@VERSION", value_parser = parse_moving)]
        decisions: Vec<Moving>,
        /// Who can read them there
        #[arg(long, value_enum)]
        to: Destination,
        /// Send nothing: show the exact text they would read, and what
        /// would stay behind or make no sense there
        #[arg(long)]
        preview: bool,
        /// Your person's own words that confirm one decision by name, for
        /// one that may hold something not public and goes to the whole
        /// team: L-3="<what they wrote>".
        /// Repeat it for each
        #[arg(long, value_name = "L-N=WORDS", value_parser = parse_said)]
        person_said: Vec<(DecisionId, String)>,
    },
    /// Put a draft in the inbox: a decision found written in prose
    Draft {
        /// The thread whose message it was found in
        #[arg(long)]
        thread: ThreadId,
        /// The text it was found in, as written
        #[arg(long)]
        quote: String,
        /// Who may see it.
        #[command(flatten)]
        place: Where,
        /// Where the JSON is read from.
        #[command(flatten)]
        input: Input,
        /// The key to file under, when the one worked out will not do
        #[arg(long)]
        key: Option<IdempotencyKey>,
    },
    /// Ask for a decision to be graded, the first time or again, on a computer of yours
    Regrade {
        /// The decision's id
        id: DecisionId,
        /// Why, for the history
        #[arg(long)]
        reason: Option<String>,
    },
    /// List the gradings asked for that wait for a computer of yours, or run on one now
    Gradings,
    /// Cancel the grading of a decision that waits for a computer, so that none takes it
    CancelGrading {
        /// The decision's id
        id: DecisionId,
        /// Why, for the history
        #[arg(long)]
        reason: Option<String>,
    },
    /// Send the filings that wait because the service could not be reached
    Flush,
    /// Read expectations, or set or move one in
    /// your person's name
    Expectation {
        /// What to do.
        #[command(subcommand)]
        action: ExpectationCommand,
    },
    /// Read the questions people asked each other (read only)
    Question {
        /// What to read.
        #[command(subcommand)]
        action: QuestionCommand,
    },
    /// Read the roadmap's epics, and find the one your work belongs to
    /// (read only)
    Epic {
        /// What to read.
        #[command(subcommand)]
        action: EpicCommand,
    },
    /// Read the roadmap's categories (read only)
    Category {
        /// What to read.
        #[command(subcommand)]
        action: CategoryCommand,
    },
    /// Read one run of a roadmap job, such as "What's left?" or QA: where
    /// it stands, and its answer once it has one (read only)
    Run {
        /// What to read.
        #[command(subcommand)]
        action: RunCommand,
    },
    /// Read the teams something can be expected of (read only)
    Team {
        /// What to read.
        #[command(subcommand)]
        action: TeamCommand,
    },
    /// Print a JSON Schema
    Schema {
        /// Which one
        what: SchemaKind,
    },
    /// Print a complete filing to copy and edit
    Example {
        /// What to show an example of
        what: ExampleKind,
    },
    /// Print when and how to file a decision
    Guide,
    /// Run as an MCP server on standard input and output
    Mcp,
}

/// Where a decision can be moved to: the team's register, for the readers
/// named. There is no default, because it cannot be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Destination {
    /// The team's register, where everyone on the team can read it.
    Team,
    /// The team's register, as a restricted decision: only DCG team members,
    /// its decider and whoever filed it can read it.
    Restricted,
}

impl Destination {
    /// Who can read a decision that was moved there.
    pub fn readers(self) -> Visibility {
        match self {
            Destination::Team => Visibility::Team,
            Destination::Restricted => Visibility::Restricted,
        }
    }

    /// As it is written after `--to`.
    pub fn as_str(self) -> &'static str {
        match self {
            Destination::Team => "team",
            Destination::Restricted => "restricted",
        }
    }
}

/// One decision to move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moving {
    /// The decision.
    pub id: DecisionId,
    /// The version that was read. A preview can do without.
    pub version: Option<NonZeroU64>,
    /// The person's own words that confirm this one by name.
    pub person_said: Option<String>,
}

/// Reads `L-3@2`, or `L-3` for a preview.
fn parse_moving(text: &str) -> Result<Moving, String> {
    let (id, version) = match text.split_once('@') {
        Some((id, version)) => (id, Some(version)),
        None => (text, None),
    };
    let version = version
        .map(|version| {
            version.parse::<NonZeroU64>().map_err(|_| {
                format!("\"{version}\" is not a version. Write the decision as L-3@2.")
            })
        })
        .transpose()?;
    Ok(Moving {
        id: DecisionId::parse(id).map_err(|error| format!("{error}. Write it as L-3@2."))?,
        version,
        person_said: None,
    })
}

/// Reads `L-3=<what the person wrote>`.
fn parse_said(text: &str) -> Result<(DecisionId, String), String> {
    let (id, words) = text
        .split_once('=')
        .ok_or("Write it as L-3=\"<what they wrote>\".")?;
    let id = DecisionId::parse(id.trim()).map_err(|error| format!("{error}."))?;
    Ok((id, words.to_owned()))
}

/// What recording a person's answer takes.
#[derive(Debug, Clone, Args)]
pub struct Answering {
    /// The version you read before recording it, as `decide read` shows it
    #[arg(long, value_name = "N")]
    pub version: NonZeroU64,
    /// Which of the two the answer is.
    #[command(flatten)]
    pub what: Answered,
    /// What your person wrote that gave this answer, copied as they wrote
    /// it. Never write it yourself. It is kept on the answer, where they
    /// read it
    #[arg(long, value_name = "WORDS")]
    pub person_said: String,
    /// A note your person added to their answer, in their words
    #[arg(long, value_name = "TEXT")]
    pub note: Option<String>,
}

/// The answer: one of the decision's options, or something else.
#[derive(Debug, Clone, Args)]
#[group(required = true, multiple = false)]
pub struct Answered {
    /// The option your person chose, such as B
    #[arg(long, value_name = "ID")]
    pub option: Option<OptionId>,
    /// Their answer when it is none of the options, in their words
    #[arg(long, value_name = "TEXT")]
    pub other: Option<String>,
}

/// What closing a decision takes, whichever way it is closed.
#[derive(Debug, Clone, Args)]
pub struct Closing {
    /// The version you read before closing it, as `decide read` shows it
    #[arg(long, value_name = "N")]
    pub version: NonZeroU64,
    /// Why, in a sentence. It shows on the decision and in its history
    #[arg(long, value_name = "TEXT")]
    pub reason: String,
}

/// The fields of an option, as flags.
#[derive(Debug, Clone, Args, Default)]
pub struct OptionFields {
    /// A few words naming the option
    #[arg(long)]
    pub title: Option<String>,
    /// What choosing it means, in plain words
    #[arg(long, value_name = "TEXT")]
    pub means: Option<String>,
    /// What happens next if it is chosen
    #[arg(long, value_name = "TEXT")]
    pub next: Option<String>,
    /// How much work it is
    #[arg(long, value_enum)]
    pub effort: Option<Effort>,
    /// A reason for it. Repeat for more
    #[arg(long = "pro", value_name = "TEXT")]
    pub pros: Vec<String>,
    /// A reason against it. Repeat for more
    #[arg(long = "con", value_name = "TEXT")]
    pub cons: Vec<String>,
    /// Choosing it can be undone later
    #[arg(long, conflicts_with = "cannot_be_undone")]
    pub can_be_undone: bool,
    /// Choosing it cannot be undone later
    #[arg(long)]
    pub cannot_be_undone: bool,
}

/// How much work an option is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Effort {
    /// Nothing to do.
    None,
    /// Hours.
    Small,
    /// Days.
    Medium,
    /// Weeks or more.
    Large,
}

impl From<Effort> for OptionEffort {
    fn from(effort: Effort) -> Self {
        match effort {
            Effort::None => OptionEffort::None,
            Effort::Small => OptionEffort::Small,
            Effort::Medium => OptionEffort::Medium,
            Effort::Large => OptionEffort::Large,
        }
    }
}

/// `decide option ...`
#[derive(Debug, Subcommand)]
pub enum OptionCommand {
    /// Add an option: from a JSON file, or from the flags
    Add {
        /// The decision's id
        id: DecisionId,
        /// The new option's id, short, such as C. Not needed with --file
        option: Option<OptionId>,
        /// A JSON file that holds the whole option (`-` for standard input)
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The option's fields, as flags.
        #[command(flatten)]
        fields: OptionFields,
    },
    /// Edit an option: replace it from a JSON file, or change what the
    /// flags name
    Edit {
        /// The decision's id
        id: DecisionId,
        /// The option's id
        option: OptionId,
        /// A JSON file that holds the whole option (`-` for standard input)
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The option's fields, as flags.
        #[command(flatten)]
        fields: OptionFields,
    },
    /// Remove an option
    Remove {
        /// The decision's id
        id: DecisionId,
        /// The option's id
        option: OptionId,
    },
}

/// `decide link ...`
#[derive(Debug, Subcommand)]
pub enum LinkCommand {
    /// Add a link: what waits on the decision, or what it waits on
    Add {
        /// The decision's id
        id: DecisionId,
        /// What to link: owner/name#123 (a pull request),
        /// issue:owner/name#123, a GitHub address, epic:owner/name#123,
        /// thread:<id>, card:<thread>/<card>, or decision:<id>
        #[arg(required_unless_present = "work", conflicts_with = "work")]
        target: Option<String>,
        /// Link work that has not started, from a JSON file with its brief
        #[arg(long, value_name = "BRIEF.JSON")]
        work: Option<PathBuf>,
        /// The decision waits on the target, not the other way round
        #[arg(long)]
        blocked_by: bool,
        /// What happens to the target for one option: <option>=run,
        /// <option>=run:<text> or <option>=skip. Repeat for more
        #[arg(long = "on", value_name = "OPTION=EFFECT")]
        on: Vec<String>,
        /// For an epic: it is a release epic
        #[arg(long)]
        release: bool,
        /// For an epic: the decision holds up its next step
        #[arg(long)]
        next_step: bool,
    },
    /// Remove a link
    Remove {
        /// The decision's id
        id: DecisionId,
        /// The link's id, as `decide read` shows it
        link: LinkId,
    },
}

/// Which records a list holds: the open ones, the closed ones, or all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Show {
    /// Those still open.
    #[default]
    Open,
    /// Those that are over.
    Closed,
    /// All of them.
    All,
}

/// Who a list of expectations or questions is about.
#[derive(Debug, Clone, Args, Default)]
pub struct Involving {
    /// Only those this person is one of the two in
    #[arg(long, value_name = "LOGIN", conflicts_with = "mine")]
    pub involves: Option<Login>,
    /// Only those the person you work for is one of the two in
    #[arg(long)]
    pub mine: bool,
    /// Only those that wait on this person's answer
    #[arg(long, value_name = "LOGIN")]
    pub waits_on: Option<Login>,
    /// Open ones, closed ones, or all
    #[arg(long, value_enum, default_value_t = Show::Open)]
    pub show: Show,
    /// How many to show
    #[arg(long)]
    pub limit: Option<u32>,
    /// Where the page starts: the cursor the page before gave
    #[arg(long)]
    pub cursor: Option<String>,
}

/// Words to look for, and where.
#[derive(Debug, Clone, Args, Default)]
pub struct Search {
    /// A few words
    #[arg(required = true, value_name = "TEXT")]
    pub text: Vec<String>,
    /// Also look among the closed ones
    #[arg(long)]
    pub include_closed: bool,
    /// How many to show at most. 10 when not given
    #[arg(long)]
    pub limit: Option<u32>,
}

/// The move to make, in the same order as the app offers them.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum MoveArg {
    /// The person it is expected of agrees to the date
    Agree,
    /// The person it is expected of offers another date
    Counter,
    /// The person it is expected of asks a follow-up
    Ask,
    /// The person it is expected of declines
    Decline,
    /// The person who expects it replies
    Answer,
    /// The person who expects it accepts the offer
    Accept,
    /// The person who expects it keeps the date
    Hold,
    /// The person who expects it asks again
    Propose,
    /// The person it is expected of reports it done
    Deliver,
    /// The person who expects it confirms it was met
    Confirm,
    /// The person who expects it says what is missing
    #[value(alias = "notYet")]
    NotYet,
    /// The person who expects it closes it as not met
    Miss,
    /// The person it is expected of says why
    Explain,
    /// The person who expects it takes it back
    Withdraw,
}

impl MoveArg {
    pub(crate) fn movement(
        self,
        text: Option<String>,
        due: Option<NaiveDate>,
        because: Option<Cause>,
    ) -> Result<Move, String> {
        if due.is_some() && !matches!(self, Self::Counter | Self::Propose) {
            return Err("This move does not take --due.".into());
        }
        if because.is_some() && !matches!(self, Self::Explain) {
            return Err("Only explain takes --because.".into());
        }
        if text.is_some() && matches!(self, Self::Agree | Self::Accept | Self::Confirm) {
            return Err("This move does not take text.".into());
        }
        let words = |text: Option<String>| text.ok_or("This move needs text.");
        let date = || due.ok_or("This move needs --due.");
        Ok(match self {
            Self::Agree => Move::Agree,
            Self::Accept => Move::Accept,
            Self::Confirm => Move::Confirm,
            Self::Ask => Move::Ask {
                question: words(text)?,
            },
            Self::Answer => Move::Answer { text: words(text)? },
            Self::Decline => Move::Decline {
                reason: words(text)?,
            },
            Self::NotYet => Move::NotYet {
                reason: words(text)?,
            },
            Self::Explain => Move::Explain {
                note: words(text)?,
                because,
            },
            Self::Counter => Move::Counter {
                due: date()?,
                reason: text,
            },
            Self::Propose => Move::Propose {
                due: date()?,
                note: text,
            },
            Self::Hold => Move::Hold { reason: text },
            Self::Withdraw => Move::Withdraw { reason: text },
            Self::Deliver => Move::Deliver { note: text },
            Self::Miss => Move::Miss { note: text },
        })
    }
}

/// `decide expectation ...`
#[derive(Debug, Subcommand)]
pub enum ExpectationCommand {
    /// List expectations, newest first
    List {
        /// Who and which.
        #[command(flatten)]
        who: Involving,
        /// Only those expected of this team
        #[arg(long, value_name = "NAME")]
        team: Option<TeamName>,
        /// Only the sub-expectations of this one
        #[arg(long, value_name = "E-N")]
        parent: Option<ExpectationId>,
    },
    /// Show one expectation, with its exchange
    #[command(visible_alias = "show")]
    Read {
        /// The expectation's id, such as E-7
        id: ExpectationId,
    },
    /// Show why an expectation is late or was not met, down to where it
    /// slipped first
    Trace {
        /// The expectation's id, such as E-7
        id: ExpectationId,
    },
    /// Look for expectations by a few words
    Find {
        /// What to look for.
        #[command(flatten)]
        search: Search,
    },
    /// Set an expectation of someone in your person's name. It reaches
    /// them at once, marked as set by an agent
    Set {
        /// Who it is expected of: a GitHub login
        #[arg(
            long,
            value_name = "LOGIN",
            conflicts_with = "team",
            required_unless_present = "team"
        )]
        of: Option<Login>,
        /// The team it is expected of, by its short name. Its lead answers
        #[arg(long, value_name = "NAME")]
        team: Option<TeamName>,
        /// The day it is due, as 2027-01-15
        #[arg(long, value_name = "DATE")]
        due: NaiveDate,
        /// Why, or what "done" means here
        #[arg(long, value_name = "TEXT")]
        why: Option<String>,
        /// The expectation this one serves: one that is expected of your
        /// person
        #[arg(long, value_name = "E-N")]
        parent: Option<ExpectationId>,
        /// The repository it is about, as owner/name
        #[arg(long, value_name = "OWNER/NAME")]
        project: Option<Repo>,
        /// What it is about: owner/name#123 (a pull request),
        /// issue:owner/name#123, epic:owner/name#123, a GitHub address, or
        /// a decision such as D-12. Repeat for more
        #[arg(long, value_name = "TARGET")]
        about: Vec<String>,
        /// The key to set it under, when the one worked out will not do
        #[arg(long)]
        key: Option<IdempotencyKey>,
        /// What is expected, as one plain sentence. A single `-` reads it
        /// from standard input
        #[arg(required = true, value_name = "WHAT")]
        what: Vec<String>,
    },
    /// Make one move in your person's name, only when they told you to
    Move {
        /// The expectation to move
        #[arg(value_name = "E-N")]
        id: ExpectationId,
        /// Whose move it is and what it does
        #[arg(value_enum, value_name = "MOVE")]
        action: MoveArg,
        /// The version you read before making this move
        #[arg(long, value_name = "N")]
        version: NonZeroU64,
        /// The date to offer or ask for, as 2027-01-20
        #[arg(long, value_name = "DATE")]
        due: Option<NaiveDate>,
        /// The sub-expectation or team decision that held it up
        #[arg(long, value_name = "E-N|D-N")]
        because: Option<String>,
        /// The words to send. A single `-` reads standard input
        #[arg(value_name = "TEXT")]
        text: Vec<String>,
    },
}

/// `decide question ...`
#[derive(Debug, Subcommand)]
pub enum QuestionCommand {
    /// List questions, newest first
    List {
        /// Who and which.
        #[command(flatten)]
        who: Involving,
    },
    /// Show one question, with its answer and its exchange
    #[command(visible_alias = "show")]
    Read {
        /// The question's id, such as Q-3
        id: QuestionId,
    },
    /// Look for questions by a few words, before you raise the same thing
    Find {
        /// What to look for.
        #[command(flatten)]
        search: Search,
    },
}

/// `decide epic ...`
#[derive(Debug, Subcommand)]
pub enum EpicCommand {
    /// List the roadmap's epics, by category
    List {
        /// Only the epics in this category
        #[arg(long, value_name = "NAME", conflicts_with = "uncategorized")]
        category: Option<CategoryName>,
        /// Only the epics in no category
        #[arg(long)]
        uncategorized: bool,
        /// Only the epics of this repository
        #[arg(long, value_name = "OWNER/NAME")]
        project: Option<Repo>,
        /// Only the epics in this area, set or guessed from their project:
        /// mobile, platform or core
        #[arg(long, value_name = "AREA", value_parser = parse_area)]
        area: Option<Area>,
        /// Open ones, done or dropped ones, or all
        #[arg(long, value_enum, default_value_t = Show::Open)]
        show: Show,
    },
    /// Show one epic: what belongs to it and what is in its way
    #[command(visible_alias = "show")]
    Read {
        /// The epic's id, such as R-3
        id: EpicId,
    },
    /// Find the epic that holds an issue, a pull request, a decision, a
    /// question or an expectation, or epics by a few words
    Find {
        /// A few words of the epic's title, summary, category or GitHub issue's title
        #[arg(value_name = "TEXT", required_unless_present = "item")]
        text: Vec<String>,
        /// What the epic holds: owner/name#123, a GitHub address, or an id
        /// such as D-12, Q-3 or E-7
        #[arg(long, value_name = "ITEM", conflicts_with = "text")]
        item: Option<String>,
        /// Also look among epics that are done or dropped
        #[arg(long)]
        include_closed: bool,
        /// How many to show at most. 10 when not given
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Show the latest answer to "What's left?" about one epic: what is
    /// done, what is left and work that is not listed
    WhatsLeft {
        /// The epic's id, such as R-3
        id: EpicId,
    },
    /// Show what QA has shown of one epic: the latest finished QA run that
    /// had it in scope, and how each check that covers it came out
    Qa {
        /// The epic's id, such as R-3
        id: EpicId,
    },
}

/// `decide run ...`
#[derive(Debug, Subcommand)]
pub enum RunCommand {
    /// Show where one run stands (waiting, running, answered, failed or
    /// stopped) and its answer once it has one. The thread of a QA run
    /// reads its own run with it between steps, and stops when it says
    /// stopped
    Read {
        /// The run's id, such as run_4
        id: RoadmapRunId,
    },
}

/// `decide category ...`
#[derive(Debug, Subcommand)]
pub enum CategoryCommand {
    /// List the roadmap's categories, with how many epics each has
    List,
    /// Show the latest answer to "What's left?" about one category
    WhatsLeft {
        /// The category's short name, such as pqai
        name: CategoryName,
    },
}

/// `decide team ...`
#[derive(Debug, Subcommand)]
pub enum TeamCommand {
    /// List the teams, with their leads and members
    List,
}

/// The schemas `decide schema` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SchemaKind {
    /// What `decide file` reads.
    Filing,
    /// A stored decision, as `decide read --json` prints it.
    Decision,
    /// The report a grading agent returns.
    Grading,
}

/// What `decide example` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExampleKind {
    /// A complete filing.
    Filing,
}

fn parse_area(text: &str) -> Result<Area, String> {
    Area::parse(text).ok_or_else(|| format!("{text} is not an area: mobile, platform or core"))
}

fn parse_statuses(text: &str) -> Result<StatusFilter, String> {
    let filter = StatusFilter::parse(text)?;
    if filter.0.is_empty() {
        return Err("name at least one status".to_owned());
    }
    Ok(filter)
}

/// The name of every command and subcommand, with its parents: `file`,
/// `option add`, `link remove`.
pub fn command_names() -> Vec<String> {
    fn walk(command: &clap::Command, prefix: &str, names: &mut Vec<String>) {
        for sub in command.get_subcommands() {
            let name = if prefix.is_empty() {
                sub.get_name().to_owned()
            } else {
                format!("{prefix} {}", sub.get_name())
            };
            if sub.get_subcommands().next().is_none() {
                names.push(name.clone());
            }
            walk(sub, &name, names);
        }
    }
    let mut names = Vec::new();
    walk(&<Cli as clap::CommandFactory>::command(), "", &mut names);
    names
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use decisions_core::status::StatusKind;
    use pretty_assertions::assert_eq;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("decide").chain(args.iter().copied()))
    }

    #[test]
    fn should_have_a_command_line_clap_accepts() {
        Cli::command().debug_assert();
    }

    #[test]
    fn should_read_setup_find_and_file() {
        let cli = parse(&[
            "setup",
            "--url",
            "https://decisions.example.org",
            "--login",
            "sam",
        ])
        .unwrap();
        assert!(!cli.json);
        assert!(matches!(
            cli.command,
            Command::Setup { url: Some(ref url), ref login }
                if url == "https://decisions.example.org" && login.as_str() == "sam"
        ));
        assert!(matches!(
            parse(&["setup", "--login", "sam"]).unwrap().command,
            Command::Setup { url: None, .. }
        ));
        // There is no way to give the token as an argument.
        assert!(parse(&["setup", "--login", "sam", "--token", "dcs_x"]).is_err());
        assert!(parse(&["setup", "--login", "sam", "dcs_x"]).is_err());
        assert!(parse(&["setup", "--login", "not a login"]).is_err());

        let cli = parse(&[
            "find",
            "which",
            "host",
            "--project",
            "dashpay/platform",
            "--include-closed",
            "--json",
        ])
        .unwrap();
        assert!(cli.json);
        let Command::Find {
            text,
            project,
            include_closed,
        } = cli.command
        else {
            panic!("find");
        };
        assert_eq!(text, vec!["which", "host"]);
        assert_eq!(project.unwrap().as_str(), "dashpay/platform");
        assert!(include_closed);
        assert!(parse(&["find"]).is_err());

        let cli = parse(&["--json", "file", "--team", "--file", "filing.json"]).unwrap();
        assert!(cli.json);
        let Command::File { place, input, key } = cli.command else {
            panic!("file");
        };
        assert!(place.team && !place.local);
        assert_eq!(input.file, Some(PathBuf::from("filing.json")));
        assert_eq!(key, None);
        let Command::File { place, input, key } =
            parse(&["file", "--local", "--file", "-", "--key", "my-own-key-1"])
                .unwrap()
                .command
        else {
            panic!("file");
        };
        assert!(place.local && !place.team);
        assert_eq!(input.file, Some(PathBuf::from("-")));
        assert_eq!(key.unwrap().as_str(), "my-own-key-1");
        let Command::File { place, .. } = parse(&["file", "--restricted"]).unwrap().command else {
            panic!("not a filing");
        };
        assert!(place.restricted && !place.team && !place.local);
        // No flag: the filing's own word, or restricted.
        let Command::File { place, input, .. } = parse(&["file"]).unwrap().command else {
            panic!("file");
        };
        assert!(!place.team && !place.restricted && !place.local);
        assert_eq!(input.file, None);
        // Never two.
        for two in [
            ["--team", "--local"],
            ["--team", "--restricted"],
            ["--restricted", "--local"],
        ] {
            assert!(parse(&["file", two[0], two[1]]).is_err(), "{two:?}");
        }
        assert!(parse(&["file", "--key", "short"]).is_err());
    }

    #[test]
    fn should_read_read_list_update_and_comment() {
        assert!(matches!(
            parse(&["read", "D-12"]).unwrap().command,
            Command::Read { ref id } if id.as_str() == "D-12"
        ));
        assert!(parse(&["read", "12"]).is_err());
        assert!(parse(&["read", "D-012"]).is_err());

        let Command::List {
            needs_me,
            status,
            project,
            decider,
            mine,
            limit,
            cursor,
        } = parse(&[
            "list",
            "--status",
            "needsYou,grading",
            "--project",
            "dashpay/platform",
            "--mine",
            "--limit",
            "5",
        ])
        .unwrap()
        .command
        else {
            panic!("list");
        };
        assert!(!needs_me && mine);
        assert_eq!(
            status,
            Some(StatusFilter(vec![
                StatusKind::NeedsYou,
                StatusKind::Grading
            ]))
        );
        assert_eq!(project.unwrap().as_str(), "dashpay/platform");
        assert_eq!(decider, None);
        assert_eq!(limit, Some(5));
        assert_eq!(cursor, None);
        assert!(matches!(
            parse(&["list", "--needs-me"]).unwrap().command,
            Command::List { needs_me: true, .. }
        ));
        assert!(matches!(
            parse(&["list", "--decider", "ana"]).unwrap().command,
            Command::List { decider: Some(ref who), .. } if who.as_str() == "ana"
        ));
        assert!(parse(&["list", "--status", "finished"]).is_err());
        assert!(parse(&["list", "--status", ""]).is_err());
        assert!(parse(&["list", "--needs-me", "--mine"]).is_err());
        assert!(parse(&["list", "--mine", "--decider", "ana"]).is_err());

        assert!(matches!(
            parse(&["update", "L-3", "--file", "changes.json"]).unwrap().command,
            Command::Update { ref id, ref input }
                if id.as_str() == "L-3" && input.file == Some(PathBuf::from("changes.json"))
        ));
        let Command::Comment { id, reply, text } =
            parse(&["comment", "D-12", "Measured:", "40", "ms."])
                .unwrap()
                .command
        else {
            panic!("comment");
        };
        assert_eq!(id.as_str(), "D-12");
        assert!(!reply);
        assert_eq!(text.join(" "), "Measured: 40 ms.");
        assert!(parse(&["comment", "D-12"]).is_err());
        assert!(matches!(
            parse(&["comment", "D-12", "--reply", "-"]).unwrap().command,
            Command::Comment { reply: true, ref text, .. } if text == &["-".to_owned()]
        ));
        assert!(matches!(
            parse(&["regrade", "D-12", "--reason", "The head moved."]).unwrap().command,
            Command::Regrade { reason: Some(ref reason), .. } if reason == "The head moved."
        ));
        assert!(matches!(
            parse(&["cancel-grading", "D-12", "--reason", "Filed twice."]).unwrap().command,
            Command::CancelGrading { reason: Some(ref reason), .. } if reason == "Filed twice."
        ));
        assert!(matches!(
            parse(&["cancel-grading", "D-12"]).unwrap().command,
            Command::CancelGrading { reason: None, .. }
        ));
        assert!(parse(&["cancel-grading"]).is_err());
        assert!(matches!(
            parse(&["gradings"]).unwrap().command,
            Command::Gradings
        ));
    }

    #[test]
    fn should_read_option_and_link_commands() {
        let Command::Option {
            action:
                OptionCommand::Add {
                    id,
                    option,
                    file,
                    fields,
                },
        } = parse(&[
            "option",
            "add",
            "D-12",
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
            "--con",
            "It holds a slot.",
            "--can-be-undone",
        ])
        .unwrap()
        .command
        else {
            panic!("option add");
        };
        assert_eq!(id.as_str(), "D-12");
        assert_eq!(option.unwrap().as_str(), "C");
        assert_eq!(file, None);
        assert_eq!(fields.title.as_deref(), Some("Decide later"));
        assert_eq!(fields.effort, Some(Effort::None));
        assert_eq!(fields.pros.len(), 1);
        assert_eq!(fields.cons.len(), 2);
        assert!(fields.can_be_undone && !fields.cannot_be_undone);
        assert!(matches!(
            parse(&["option", "add", "D-12", "--file", "option.json"])
                .unwrap()
                .command,
            Command::Option {
                action: OptionCommand::Add {
                    option: None,
                    file: Some(_),
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&["option", "edit", "D-12", "B", "--pro", "It is faster."]).unwrap().command,
            Command::Option {
                action: OptionCommand::Edit { ref option, .. }
            } if option.as_str() == "B"
        ));
        assert!(matches!(
            parse(&["option", "remove", "D-12", "B"]).unwrap().command,
            Command::Option {
                action: OptionCommand::Remove { .. }
            }
        ));
        assert!(parse(&["option", "edit", "D-12"]).is_err());
        assert!(
            parse(&[
                "option",
                "add",
                "D-12",
                "C",
                "--can-be-undone",
                "--cannot-be-undone"
            ])
            .is_err()
        );

        let Command::Link {
            action:
                LinkCommand::Add {
                    id,
                    target,
                    work,
                    blocked_by,
                    on,
                    release,
                    next_step,
                },
        } = parse(&[
            "link",
            "add",
            "D-12",
            "thread:thr_1",
            "--on",
            "A=run:Go ahead.",
            "--on",
            "B=skip",
        ])
        .unwrap()
        .command
        else {
            panic!("link add");
        };
        assert_eq!(id.as_str(), "D-12");
        assert_eq!(target.as_deref(), Some("thread:thr_1"));
        assert_eq!(work, None);
        assert!(!blocked_by && !release && !next_step);
        assert_eq!(on, vec!["A=run:Go ahead.", "B=skip"]);
        assert!(matches!(
            parse(&["link", "add", "D-12", "D-7", "--blocked-by"])
                .unwrap()
                .command,
            Command::Link {
                action: LinkCommand::Add {
                    blocked_by: true,
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&[
                "link",
                "add",
                "D-12",
                "--work",
                "brief.json",
                "--on",
                "A=run"
            ])
            .unwrap()
            .command,
            Command::Link {
                action: LinkCommand::Add {
                    target: None,
                    work: Some(_),
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&[
                "link",
                "add",
                "D-12",
                "epic:dashpay/platform#7016",
                "--release",
                "--next-step"
            ])
            .unwrap()
            .command,
            Command::Link {
                action: LinkCommand::Add {
                    release: true,
                    next_step: true,
                    ..
                }
            }
        ));
        // A target or a brief, never neither and never both.
        assert!(parse(&["link", "add", "D-12"]).is_err());
        assert!(parse(&["link", "add", "D-12", "D-7", "--work", "brief.json"]).is_err());
        assert!(matches!(
            parse(&["link", "remove", "D-12", "3"]).unwrap().command,
            Command::Link {
                action: LinkCommand::Remove { ref link, .. }
            } if link.as_str() == "3"
        ));
    }

    #[test]
    fn should_read_draft_and_the_commands_that_take_nothing() {
        let Command::Draft {
            thread,
            quote,
            place,
            input,
            key,
        } = parse(&[
            "draft",
            "--thread",
            "thr_9",
            "--quote",
            "Should we ship it as it is?",
            "--file",
            "draft.json",
        ])
        .unwrap()
        .command
        else {
            panic!("draft");
        };
        assert_eq!(thread.as_str(), "thr_9");
        assert_eq!(quote, "Should we ship it as it is?");
        assert!(!place.team && !place.local);
        assert_eq!(input.file, Some(PathBuf::from("draft.json")));
        assert_eq!(key, None);
        assert!(parse(&["draft", "--quote", "x"]).is_err());
        assert!(parse(&["draft", "--thread", "thr_9"]).is_err());

        assert!(matches!(
            parse(&["status"]).unwrap().command,
            Command::Status
        ));
        assert!(matches!(parse(&["flush"]).unwrap().command, Command::Flush));
        assert!(matches!(parse(&["guide"]).unwrap().command, Command::Guide));
        assert!(matches!(parse(&["mcp"]).unwrap().command, Command::Mcp));
        for (word, kind) in [
            ("filing", SchemaKind::Filing),
            ("decision", SchemaKind::Decision),
            ("grading", SchemaKind::Grading),
        ] {
            assert!(matches!(
                parse(&["schema", word]).unwrap().command,
                Command::Schema { what } if what == kind
            ));
        }
        assert!(parse(&["schema", "outcome"]).is_err());
        assert!(matches!(
            parse(&["example", "filing"]).unwrap().command,
            Command::Example {
                what: ExampleKind::Filing
            }
        ));
        assert!(parse(&[]).is_err());
        let home = parse(&["--home", "/tmp/decide-home", "status"]).unwrap();
        assert_eq!(home.home, Some(PathBuf::from("/tmp/decide-home")));
    }

    #[test]
    fn should_take_an_answer_only_with_the_persons_words_and_one_answer() {
        let base = ["answer", "L-3", "--version", "2"];
        let with = |more: &[&'static str]| parse(&[&base[..], more].concat());
        let read = with(&["--option", "B", "--person-said", "L-3 B"]).unwrap();
        let Command::Answer { id, answer } = read.command else {
            panic!("not an answer");
        };
        assert_eq!(id.as_str(), "L-3");
        assert_eq!(answer.version.get(), 2);
        assert_eq!(answer.what.option.unwrap().as_str(), "B");
        assert_eq!(answer.what.other, None);
        assert_eq!(answer.person_said, "L-3 B");
        assert_eq!(answer.note, None);
        let other = with(&[
            "--other",
            "Neither.",
            "--note",
            "For now.",
            "--person-said",
            "neither for now",
        ])
        .unwrap();
        assert!(matches!(
            other.command,
            Command::Answer { answer, .. }
                if answer.what.other.as_deref() == Some("Neither.")
                    && answer.note.as_deref() == Some("For now.")
        ));
        // Not without the words, not without an answer, not with two, and
        // not without the version that was read.
        assert!(with(&["--option", "B"]).is_err());
        assert!(with(&["--person-said", "L-3 B"]).is_err());
        assert!(with(&["--option", "B", "--other", "Neither.", "--person-said", "x"]).is_err());
        assert!(parse(&["answer", "L-3", "--option", "B", "--person-said", "x"]).is_err());
    }

    #[test]
    fn should_have_one_command_that_records_an_answer_and_none_that_sounds_like_another() {
        let names = command_names();
        assert_eq!(
            names,
            vec![
                "setup",
                "status",
                "find",
                "file",
                "read",
                "list",
                "update",
                "option add",
                "option edit",
                "option remove",
                "link add",
                "link remove",
                "comment",
                "answer",
                "withdraw",
                "not-a-decision",
                "replace",
                "move",
                "draft",
                "regrade",
                "gradings",
                "cancel-grading",
                "flush",
                "expectation list",
                "expectation read",
                "expectation trace",
                "expectation find",
                "expectation set",
                "expectation move",
                "question list",
                "question read",
                "question find",
                "epic list",
                "epic read",
                "epic find",
                "epic whats-left",
                "epic qa",
                "category list",
                "category whats-left",
                "run read",
                "team list",
                "schema",
                "example",
                "guide",
                "mcp",
            ]
        );
        // One command records the answer a person gave (`decide answer`,
        // held to core's limits). Nothing else sounds like an answer,
        // however it is spelled.
        for name in &names {
            if name == crate::reach::RECORDS_AN_ANSWER {
                continue;
            }
            for word in crate::reach::ANSWERING_WORDS {
                assert!(!name.contains(word), "`decide {name}` sounds like {word}");
            }
        }
        // Only expectations have writes among these records.
        for name in &names {
            if name == "expectation set" || name == "expectation move" {
                continue;
            }
            let mut words = name.split(' ');
            if let (
                Some("expectation" | "question" | "epic" | "category" | "team" | "run"),
                Some(verb),
            ) = (words.next(), words.next())
            {
                // "whats-left" reads the latest answer a person asked for,
                // and "qa" what the latest QA run a person asked for showed.
                assert!(
                    ["list", "read", "trace", "find", "whats-left", "qa"].contains(&verb),
                    "`decide {name}` is not a read"
                );
            }
        }
        // And asking for one is refused as an unknown command.
        for attempt in [
            "outcome", "answer", "choose", "confirm", "defer", "resume", "dismiss", "close",
        ] {
            assert!(parse(&[attempt, "D-12"]).is_err(), "{attempt}");
            assert!(parse(&[attempt]).is_err(), "{attempt}");
        }
    }

    #[test]
    fn should_close_a_decision_only_at_a_version_and_with_a_reason() {
        let whole = ["D-12", "--version", "3", "--reason", "It shipped."];
        for name in ["withdraw", "not-a-decision"] {
            let args: Vec<&str> = std::iter::once(name).chain(whole).collect();
            match parse(&args).unwrap().command {
                Command::Withdraw { id, close } | Command::NotADecision { id, close } => {
                    assert_eq!(id.as_str(), "D-12");
                    assert_eq!(close.version.get(), 3);
                    assert_eq!(close.reason, "It shipped.");
                }
                other => panic!("{other:?}"),
            }
            assert!(parse(&[name, "D-12", "--version", "3"]).is_err());
            assert!(parse(&[name, "D-12", "--reason", "It shipped."]).is_err());
            assert!(parse(&[name, "D-12", "--version", "0", "--reason", "x"]).is_err());
            assert!(parse(&[name, "E-7", "--version", "3", "--reason", "x"]).is_err());
        }
        let Command::Replace { id, by, close } = parse(&[
            "replace",
            "L-3",
            "--by",
            "D-12",
            "--version",
            "3",
            "--reason",
            "x",
        ])
        .unwrap()
        .command
        else {
            panic!("replace");
        };
        assert_eq!((id.as_str(), by.as_str()), ("L-3", "D-12"));
        assert_eq!(close.version.get(), 3);
        assert!(parse(&["replace", "D-3", "--version", "3", "--reason", "x"]).is_err());
    }

    #[test]
    fn should_take_every_move_with_just_its_own_fields() {
        use decisions_core::expectation::MoveKind;
        let due: NaiveDate = "2027-01-20".parse().unwrap();
        let cause = Cause::Decision {
            decision: DecisionId::service(15),
        };
        let text = || Some("Words".to_owned());
        let cases = [
            ("agree", Move::Agree),
            (
                "counter",
                Move::Counter {
                    due,
                    reason: text(),
                },
            ),
            (
                "ask",
                Move::Ask {
                    question: "Words".into(),
                },
            ),
            (
                "decline",
                Move::Decline {
                    reason: "Words".into(),
                },
            ),
            (
                "answer",
                Move::Answer {
                    text: "Words".into(),
                },
            ),
            ("accept", Move::Accept),
            ("hold", Move::Hold { reason: text() }),
            ("propose", Move::Propose { due, note: text() }),
            ("deliver", Move::Deliver { note: text() }),
            ("confirm", Move::Confirm),
            (
                "not-yet",
                Move::NotYet {
                    reason: "Words".into(),
                },
            ),
            ("miss", Move::Miss { note: text() }),
            (
                "explain",
                Move::Explain {
                    note: "Words".into(),
                    because: Some(cause.clone()),
                },
            ),
            ("withdraw", Move::Withdraw { reason: text() }),
        ];
        assert_eq!(MoveArg::value_variants().len(), cases.len());
        for ((name, expected), kind) in cases.into_iter().zip(MoveKind::ALL) {
            let arg = MoveArg::from_str(name, false).unwrap();
            let date = matches!(arg, MoveArg::Counter | MoveArg::Propose).then_some(due);
            let because = matches!(arg, MoveArg::Explain).then_some(cause.clone());
            let bare = matches!(arg, MoveArg::Agree | MoveArg::Accept | MoveArg::Confirm);
            let words = if bare { None } else { text() };
            assert_eq!(
                arg.movement(words.clone(), date, because.clone()).unwrap(),
                expected
            );
            assert_eq!(expected.kind(), kind);
            assert_eq!(
                arg.movement(None, date, None).is_err(),
                matches!(
                    arg,
                    MoveArg::Ask
                        | MoveArg::Answer
                        | MoveArg::NotYet
                        | MoveArg::Explain
                        | MoveArg::Decline
                )
            );
            assert_eq!(arg.movement(text(), date, None).is_err(), bare);
            assert_eq!(
                arg.movement(words.clone(), Some(due), None).is_ok(),
                date.is_some()
            );
            assert_eq!(
                arg.movement(words.clone(), date, Some(cause.clone()))
                    .is_ok(),
                because.is_some()
            );
            assert_eq!(arg.movement(words, None, None).is_err(), date.is_some());
        }
    }

    #[test]
    fn should_require_an_expectation_and_its_version() {
        for name in ["not-yet", "notYet"] {
            parse(&["expectation", "move", "E-1", name, "--version", "1", "More"]).unwrap();
        }
        for id in ["D-12", "L-3", "Q-3"] {
            assert!(parse(&["expectation", "move", id, "agree", "--version", "1"]).is_err());
        }
        assert!(parse(&["expectation", "move", "E-1", "agree"]).is_err());
        assert!(parse(&["expectation", "move", "E-1", "agree", "--version", "0"]).is_err());
        assert_eq!(
            parse(&["--version"]).unwrap_err().kind(),
            clap::error::ErrorKind::DisplayVersion
        );
    }
}
