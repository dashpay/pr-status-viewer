//! The feed: a read-only view of the team's register for other tools,
//! such as a roadmap tool that posts "blocked by D-35, waiting on petra",
//! or a dashboard of pull requests that shows the decisions one waits on.
//!
//! One shape for the three kinds of record a person waits on: decisions,
//! questions and expectations. Each [`FeedItem`] says what it is, whether
//! it is still open, whose move it is, its date, and what waits on it,
//! written the way a tool on GitHub's side already keys things:
//! `owner/name#number` in lower case for issues and pull requests, the
//! epic's own GitHub issue for a roadmap epic, GitHub logins for people.
//!
//! Everything here is worked out from the records by the rules the rest
//! of this crate already holds ([`Decision::waits_on`],
//! [`Question::waits_on`], [`Expectation::waits_on`], [`Tree::standing`],
//! [`crate::roadmap::way`]), never stored. Only the team's records are in
//! it: a local decision (an `L-` id) never is, whatever store it is
//! built from.
//!
//! The format is versioned by [`FEED_VERSION`] and pinned by
//! `tests/fixtures/feed.json` and `schemas/feed.schema.json`. A field may
//! be added within a version; a field is never renamed, removed or given
//! another meaning without a new version.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::api::{ApiError, ReadFeedQuery, RoadmapWorld};
use crate::decision::{Decision, Level};
use crate::expectation::{self, About, Expectation, Standing};
use crate::ids::{DecisionId, EpicId, ExpectationId, Login, QuestionId, Repo, StoreKind, TeamName};
use crate::importance;
use crate::limits::{FEED_CLOSED_DAYS, MAX_FEED_CLOSED_DAYS};
use crate::link::{Direction, LinkTarget};
use crate::outcome::Answer;
use crate::question::{self, Question};
use crate::roadmap::{
    Epic, EpicState, IssueRef, decision_is_tied, expectation_is_tied, question_is_tied,
};
use crate::status::StatusKind;
use crate::validate::Problem;

#[cfg(doc)]
use crate::expectation::Tree;

/// The version of the feed's format. It goes up only when a change would
/// break a reader of the old form: a field renamed, removed, or given
/// another meaning. Adding a field does not raise it.
pub const FEED_VERSION: u32 = 1;

/// One page of the feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedPage {
    /// The version of this format: 1. A reader should refuse a version it
    /// does not know rather than guess.
    pub version: u32,
    /// When the register was read for this page, in UTC. The feed is read
    /// live on every call: there is no snapshot that could be stale.
    pub generated_at: DateTime<Utc>,
    /// The decisions, questions and expectations on this page: decisions
    /// first, then questions, then expectations, each kind by number.
    pub items: Vec<FeedItem>,
    /// Pass this back as `cursor` to get the next page. `null` on the last
    /// page. It means nothing to the reader and may stop working after a
    /// while: start again from the first page when it is refused.
    pub next_cursor: Option<String>,
}

impl FeedPage {
    /// Gives every item, every epic and every decision a page names its
    /// address on the register's web page at `origin`, such as
    /// `https://decisions.example.org`. Without this they have none.
    pub fn with_web(mut self, origin: &str) -> Self {
        let origin = origin.trim_end_matches('/');
        for item in &mut self.items {
            item.url = Some(web_url(origin, item.id.as_str()));
            for target in item.blocks.iter_mut().chain(item.blocked_by.iter_mut()) {
                if let FeedTarget::Decision { id, url } = target {
                    *url = Some(web_url(origin, id.as_str()));
                }
            }
            for epic in &mut item.epics {
                epic.url = Some(web_url(origin, epic.id.as_str()));
            }
        }
        self
    }
}

/// The address of a record on the register's web page: `#/d/D-12`,
/// `#/q/Q-3`, `#/e/E-7` or `#/r/R-3`.
fn web_url(origin: &str, id: &str) -> String {
    let screen = match id.chars().next() {
        Some('Q') => "q",
        Some('E') => "e",
        Some('R') => "r",
        _ => "d",
    };
    format!("{origin}/#/{screen}/{id}")
}

/// Which kind of record an item is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum FeedKind {
    /// A decision only a person can take (`D-12`): its decider chooses one
    /// of the options, or answers in their own words.
    Decision,
    /// A plain question one person asked another (`Q-3`).
    Question,
    /// What one person expects of another person, or of a team, by a date
    /// (`E-7`).
    Expectation,
}

impl FeedKind {
    /// The name used in JSON and in query strings.
    pub fn key(self) -> &'static str {
        match self {
            FeedKind::Decision => "decision",
            FeedKind::Question => "question",
            FeedKind::Expectation => "expectation",
        }
    }
}

/// The id of a record in the feed: `D-12`, `Q-3` or `E-7`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RecordId {
    /// A decision in the team's register.
    Decision(DecisionId),
    /// A question.
    Question(QuestionId),
    /// An expectation.
    Expectation(ExpectationId),
}

impl RecordId {
    /// The id as text.
    pub fn as_str(&self) -> &str {
        match self {
            RecordId::Decision(id) => id.as_str(),
            RecordId::Question(id) => id.as_str(),
            RecordId::Expectation(id) => id.as_str(),
        }
    }

    /// Where the record stands in the feed's order: its kind, then its
    /// number.
    pub fn place(&self) -> FeedPlace {
        match self {
            RecordId::Decision(id) => FeedPlace {
                kind: FeedKind::Decision,
                number: id.number(),
            },
            RecordId::Question(id) => FeedPlace {
                kind: FeedKind::Question,
                number: id.number(),
            },
            RecordId::Expectation(id) => FeedPlace {
                kind: FeedKind::Expectation,
                number: id.number(),
            },
        }
    }
}

/// A place in the feed's order, for paging: kind first, then number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeedPlace {
    /// The kind of record.
    pub kind: FeedKind,
    /// Its number within its kind.
    pub number: u64,
}

/// Where a record stands, as its own kind names it. Each kind uses its own
/// words; `kind` says which list a value comes from.
///
/// - A decision: `draft`, `grading`, `needsYou`, `deferred` (open);
///   `decided`, `carriedOut`, `done` (answered); `withdrawn`, `replaced`,
///   `notADecision` (closed without an answer).
/// - A question: `asked`, `clarifying` (open); `answered`; `withdrawn`.
/// - An expectation: `proposed`, `asked` (a follow-up question waits for
///   a reply), `countered` (another date was offered), `agreed`,
///   `delivered` (reported done, not yet confirmed) (open); `met`,
///   `notMet`, `declined`, `withdrawn`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FeedStatus {
    Draft,
    Grading,
    NeedsYou,
    Deferred,
    Decided,
    CarriedOut,
    Done,
    Replaced,
    NotADecision,
    Asked,
    Clarifying,
    Answered,
    Proposed,
    Countered,
    Agreed,
    Delivered,
    Met,
    NotMet,
    Declined,
    Withdrawn,
}

impl FeedStatus {
    fn of_decision(kind: StatusKind) -> Self {
        match kind {
            StatusKind::Draft => FeedStatus::Draft,
            StatusKind::Grading => FeedStatus::Grading,
            StatusKind::NeedsYou => FeedStatus::NeedsYou,
            StatusKind::Deferred => FeedStatus::Deferred,
            StatusKind::Decided => FeedStatus::Decided,
            StatusKind::CarriedOut => FeedStatus::CarriedOut,
            StatusKind::Done => FeedStatus::Done,
            StatusKind::Withdrawn => FeedStatus::Withdrawn,
            StatusKind::Replaced => FeedStatus::Replaced,
            StatusKind::NotADecision => FeedStatus::NotADecision,
        }
    }

    fn of_question(state: &question::State) -> Self {
        match state {
            question::State::Asked => FeedStatus::Asked,
            question::State::Clarifying => FeedStatus::Clarifying,
            question::State::Answered { .. } => FeedStatus::Answered,
            question::State::Withdrawn => FeedStatus::Withdrawn,
        }
    }

    fn of_expectation(state: &expectation::State) -> Self {
        match state {
            expectation::State::Proposed => FeedStatus::Proposed,
            expectation::State::Asked => FeedStatus::Asked,
            expectation::State::Countered { .. } => FeedStatus::Countered,
            expectation::State::Agreed => FeedStatus::Agreed,
            expectation::State::Delivered => FeedStatus::Delivered,
            expectation::State::Met { .. } => FeedStatus::Met,
            expectation::State::NotMet => FeedStatus::NotMet,
            expectation::State::Declined => FeedStatus::Declined,
            expectation::State::Withdrawn => FeedStatus::Withdrawn,
        }
    }
}

/// One decision, question or expectation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    /// Its id: `D-12` for a decision, `Q-3` for a question, `E-7` for an
    /// expectation. Never changes.
    pub id: RecordId,
    /// Which kind of record it is.
    pub kind: FeedKind,
    /// Its page on the register's web page, such as
    /// `https://decisions.example.org/#/d/D-12`. `null` when the service
    /// has no public address set.
    pub url: Option<String>,
    /// What it asks or expects, as one line: the decision's question, the
    /// question itself, or what is expected. Written by a person or an
    /// agent: show it as plain text, never as markup.
    pub title: String,
    /// True while someone still has to act on it: a decision not yet
    /// answered, a question not yet answered, an expectation still between
    /// the two people.
    pub open: bool,
    /// Where it stands, in its kind's own words (see `FeedStatus`).
    pub status: FeedStatus,
    /// `status` in words for people, such as "Needs you" or "Agreed".
    pub status_label: String,
    /// Who raised it: whoever filed the decision, expects the expectation,
    /// or asked the question. A GitHub login.
    pub from: Login,
    /// Who it is for: the decision's decider, whoever is asked the
    /// question, or whoever the expectation is of. For a team this is the
    /// person who answers for it (its lead when it was raised). A GitHub
    /// login.
    pub to: Login,
    /// The team it was raised with, when it was raised with a team rather
    /// than a person. `to` is then who answers for that team.
    pub team: Option<TeamName>,
    /// Whose move it is now, when it waits on someone's answer: a decision
    /// in `needsYou` waits on its decider, or, when colleagues decide it
    /// too, on whichever of them has to act (`alsoWaitsOn` names the
    /// others); a question or an expectation on
    /// whichever of the two has to reply. `null` when it waits on nobody's
    /// answer: a decision still being graded or deferred, an agreed
    /// expectation (it waits on the work, by `to`), or anything closed.
    pub waits_on: Option<Login>,
    /// Who else it waits on, for a decision that several people take
    /// together: everyone but `waitsOn` whose choice, agreement or final
    /// word is missing. Empty for every other item.
    pub also_waits_on: Vec<Login>,
    /// Since when it has waited on `waitsOn`, for a question or an
    /// expectation. `null` for a decision and when it waits on nobody.
    pub waiting_since: Option<DateTime<Utc>>,
    /// The day it is due: the date, in UTC, of a decision's due time, or
    /// the date of an expectation (the one asked for until the two agree,
    /// then the one they agreed on). `null` when it has none; a question
    /// never has one.
    pub due_on: Option<NaiveDate>,
    /// True when it is past its date and not done: an open decision past
    /// its due time, or an expectation whose standing is `late` (from the
    /// day after its date).
    pub late: bool,
    /// True when it has waited on `waitsOn` for longer than the register
    /// allows (two days for a question or an expectation).
    pub answer_overdue: bool,
    /// How important an open decision is now: `critical`, `high`, `medium`
    /// or `low`, from what it holds up and its date, or as a person set it.
    /// `null` for a closed decision and for the other kinds.
    pub level: Option<Level>,
    /// How an expectation is doing today, its sub-expectations taken into
    /// account: `unanswered`, `onTrack`, `atRisk`, `late`, `met`,
    /// `metLate`, `notMet`, `declined` or `withdrawn`. `null` for the other
    /// kinds.
    pub standing: Option<Standing>,
    /// The repository it is about, as `owner/name` in lower case, when it
    /// names one.
    pub project: Option<String>,
    /// What waits on it: pull requests, issues, roadmap epic issues on
    /// GitHub, and other decisions. Links to agent threads and to work not
    /// started yet are left out.
    pub blocks: Vec<FeedTarget>,
    /// What it waits on itself: for a decision, what its links say it is
    /// blocked by; for an expectation, the decisions it depends on.
    pub blocked_by: Vec<FeedTarget>,
    /// The register's roadmap epics it concerns: it was joined to the
    /// epic, or it names the epic's GitHub issue in `blocks`. While it is
    /// open it is in each one's way.
    pub epics: Vec<FeedEpic>,
    /// The answer in force, for an answered decision or question. `null`
    /// otherwise.
    pub answer: Option<FeedAnswer>,
    /// When it was raised.
    pub created_at: DateTime<Utc>,
    /// When its record last changed.
    pub updated_at: DateTime<Utc>,
    /// When it stopped being open: when it was answered, met, withdrawn
    /// and so on. It stays put when a closed record changes again later
    /// (an answer changed, a reason given for a missed date); for a
    /// decision closed without an answer it is the time of its last
    /// change. `null` while it is open.
    pub closed_at: Option<DateTime<Utc>>,
}

/// An issue or a pull request on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRef {
    /// The repository as `owner/name`, in lower case.
    pub repo: String,
    /// The issue's or pull request's number.
    pub number: u64,
    /// `owner/name#number`, in lower case: the key to join on.
    pub key: String,
    /// Its page on github.com.
    pub url: String,
}

impl GitHubRef {
    fn issue(repo: &Repo, number: u64) -> Self {
        Self::new(repo, number, "issues")
    }

    fn pull(repo: &Repo, number: u64) -> Self {
        Self::new(repo, number, "pull")
    }

    fn new(repo: &Repo, number: u64, page: &str) -> Self {
        let repo = repo.as_str().to_ascii_lowercase();
        Self {
            key: format!("{repo}#{number}"),
            url: format!("https://github.com/{repo}/{page}/{number}"),
            repo,
            number,
        }
    }

    fn is(&self, issue: &IssueRef) -> bool {
        self.number == issue.number && self.repo.eq_ignore_ascii_case(issue.repo.as_str())
    }
}

/// Something that waits on an item, or that an item waits on. In JSON it is
/// an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FeedTarget {
    /// A pull request on GitHub.
    PullRequest(GitHubRef),
    /// An issue on GitHub.
    Issue(GitHubRef),
    /// The GitHub issue of a roadmap epic, such as one labelled
    /// `roadmap-epic`.
    EpicIssue(GitHubRef),
    /// A decision in the team's register.
    Decision {
        /// Its id, such as `D-5`.
        id: DecisionId,
        /// Its page on the register's web page, when the service has a
        /// public address set.
        url: Option<String>,
    },
}

impl FeedTarget {
    /// The issue or pull request, when it is one.
    fn github(&self) -> Option<&GitHubRef> {
        match self {
            FeedTarget::PullRequest(target)
            | FeedTarget::Issue(target)
            | FeedTarget::EpicIssue(target) => Some(target),
            FeedTarget::Decision { .. } => None,
        }
    }

    fn decision(id: &DecisionId) -> Option<Self> {
        // A team record never points a reader at one they cannot read.
        (id.store() == StoreKind::Service && !id.says_restricted()).then(|| FeedTarget::Decision {
            id: id.clone(),
            url: None,
        })
    }

    fn of_link(target: &LinkTarget) -> Option<Self> {
        match target {
            LinkTarget::PullRequest { repo, number, .. } => {
                Some(FeedTarget::PullRequest(GitHubRef::pull(repo, *number)))
            }
            LinkTarget::Issue { repo, number } => {
                Some(FeedTarget::Issue(GitHubRef::issue(repo, *number)))
            }
            LinkTarget::Epic { repo, number, .. } => {
                Some(FeedTarget::EpicIssue(GitHubRef::issue(repo, *number)))
            }
            LinkTarget::Decision { decision } => Self::decision(decision),
            LinkTarget::Thread { .. }
            | LinkTarget::QuestionCard { .. }
            | LinkTarget::Work { .. } => None,
        }
    }

    fn of_about(about: &About) -> Option<Self> {
        match about {
            About::Epic { repo, number } => {
                Some(FeedTarget::EpicIssue(GitHubRef::issue(repo, *number)))
            }
            About::Issue { repo, number } => {
                Some(FeedTarget::Issue(GitHubRef::issue(repo, *number)))
            }
            About::PullRequest { repo, number } => {
                Some(FeedTarget::PullRequest(GitHubRef::pull(repo, *number)))
            }
            About::Decision { decision } => Self::decision(decision),
        }
    }
}

/// A roadmap epic of the register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedEpic {
    /// Its id in the register, such as `R-3`.
    pub id: EpicId,
    /// Its title in the register, which can differ from its GitHub
    /// issue's.
    pub title: String,
    /// True while the epic is open: not done and not dropped.
    pub open: bool,
    /// Its own GitHub issue, when it has one: the key to join a roadmap
    /// tool's epics on.
    pub issue: Option<GitHubRef>,
    /// Its page on the register's web page, when the service has a public
    /// address set.
    pub url: Option<String>,
}

impl FeedEpic {
    fn of(epic: &Epic) -> Self {
        Self {
            id: epic.id.clone(),
            title: epic.title.clone(),
            open: epic.state == EpicState::Open,
            issue: epic
                .anchor
                .as_ref()
                .map(|anchor| GitHubRef::issue(&anchor.repo, anchor.number)),
            url: None,
        }
    }
}

/// The answer in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedAnswer {
    /// What was picked: the decision's option, such as `B`, or the
    /// question's choice in its own words, such as `Yes`. `null` for an
    /// answer in the answerer's own words.
    pub option: Option<String>,
    /// The answer on one line: the option's title, the choice with any
    /// note after a colon, or the answerer's own words. Plain text.
    pub text: String,
    /// Who answered. A GitHub login.
    pub by: Login,
    /// When they answered. A changed answer has the time of the change.
    pub at: DateTime<Utc>,
}

/// Which records a page holds, read from a [`ReadFeedQuery`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedFilter {
    /// Only this kind.
    pub kind: Option<FeedKind>,
    /// Only those that name this issue or pull request in `blocks`, or
    /// concern an epic whose GitHub issue it is.
    pub blocks: Option<IssueRef>,
    /// Closed ones are kept for this many days after they closed. Zero
    /// keeps open ones only.
    pub closed_within_days: u32,
}

impl FeedFilter {
    /// The filter a query asks for: its issue read, its days checked.
    pub fn of(query: &ReadFeedQuery) -> Result<Self, ApiError> {
        let mut problems = Vec::new();
        let blocks = match query.blocks.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) => {
                let found = IssueRef::parse(text);
                if found.is_none() {
                    problems.push(Problem::new(
                        "blocks",
                        format!("\"{text}\" is not an issue or pull request: write it as owner/name#123."),
                    ));
                }
                found
            }
        };
        let closed_within_days = query.closed_within_days.unwrap_or(FEED_CLOSED_DAYS);
        if closed_within_days > MAX_FEED_CLOSED_DAYS {
            problems.push(Problem::new(
                "closedWithinDays",
                format!(
                    "{closed_within_days} days is too far back; the most is {MAX_FEED_CLOSED_DAYS}."
                ),
            ));
        }
        if !problems.is_empty() {
            return Err(ApiError::invalid(problems));
        }
        Ok(Self {
            kind: query.kind,
            blocks,
            closed_within_days,
        })
    }

    fn allows(&self, item: &FeedItem, now: DateTime<Utc>) -> bool {
        if self.kind.is_some_and(|kind| kind != item.kind) {
            return false;
        }
        let recent = item.open
            || item.closed_at.is_some_and(|closed| {
                self.closed_within_days > 0
                    && closed >= now - Duration::days(i64::from(self.closed_within_days))
            });
        if !recent {
            return false;
        }
        match &self.blocks {
            None => true,
            Some(issue) => {
                item.blocks
                    .iter()
                    .filter_map(FeedTarget::github)
                    .any(|target| target.is(issue))
                    || item
                        .epics
                        .iter()
                        .filter_map(|epic| epic.issue.as_ref())
                        .any(|target| target.is(issue))
            }
        }
    }
}

/// Every item of the feed that `filter` allows, in the feed's order:
/// decisions, then questions, then expectations, each by number. `world`
/// holds every decision, question and expectation of the register, and
/// `epics` every epic. A restricted or a local decision is left out,
/// whatever store it comes from, and counts for nothing in the others.
pub fn items(
    world: &RoadmapWorld<'_>,
    epics: &[Epic],
    filter: &FeedFilter,
    now: DateTime<Utc>,
) -> Vec<FeedItem> {
    let ranking =
        importance::Register::of(world.decisions.iter().filter(|held| held.is_the_teams()));
    let decisions = world
        .decisions
        .iter()
        .filter(|decision| decision.is_the_teams())
        .map(|decision| of_decision(decision, &ranking, epics, now));
    let questions = world
        .questions
        .iter()
        .map(|question| of_question(question, epics, now));
    let expectations = world
        .expectations
        .iter()
        .map(|expectation| of_expectation(expectation, world, epics, now));
    let mut items: Vec<FeedItem> = decisions
        .chain(questions)
        .chain(expectations)
        .filter(|item| filter.allows(item, now))
        .collect();
    items.sort_by_key(|item| item.id.place());
    items
}

/// The page of `items` that starts after `after` (from the start when
/// `None`), at most `limit` long, and the place to continue after when
/// more follow.
pub fn page(
    items: Vec<FeedItem>,
    after: Option<FeedPlace>,
    limit: usize,
) -> (Vec<FeedItem>, Option<FeedPlace>) {
    let mut page: Vec<FeedItem> = items
        .into_iter()
        .filter(|item| after.is_none_or(|after| item.id.place() > after))
        .take(limit.saturating_add(1))
        .collect();
    let more = page.len() > limit;
    page.truncate(limit);
    let next = if more {
        page.last().map(|item| item.id.place())
    } else {
        None
    };
    (page, next)
}

/// Words for people, with a capital letter first.
fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn project(repo: Option<&Repo>) -> Option<String> {
    repo.map(|repo| repo.as_str().to_ascii_lowercase())
}

fn of_decision(
    decision: &Decision,
    ranking: &importance::Register<'_>,
    epics: &[Epic],
    now: DateTime<Utc>,
) -> FeedItem {
    let open = decision.is_open();
    let links = |direction: Direction| -> Vec<FeedTarget> {
        decision
            .links
            .iter()
            .filter(|link| link.direction == direction)
            .filter_map(|link| FeedTarget::of_link(&link.target))
            .collect()
    };
    let answer = decision
        .outcome
        .as_ref()
        .map(|outcome| match &outcome.answer {
            Answer::Option { option } => FeedAnswer {
                option: Some(option.as_str().to_owned()),
                text: decision.option(option).map_or_else(
                    || option.as_str().to_owned(),
                    |found| found.title.trim().to_owned(),
                ),
                by: outcome.decided_by.clone(),
                at: outcome.decided_at,
            },
            Answer::Other { text } => FeedAnswer {
                option: None,
                text: text.trim().to_owned(),
                by: outcome.decided_by.clone(),
                at: outcome.decided_at,
            },
        });
    let kind = decision.status.kind();
    // The decider comes first when it waits on them.
    let waiting = decision.waits_on();
    FeedItem {
        id: RecordId::Decision(decision.id.clone()),
        kind: FeedKind::Decision,
        url: None,
        title: decision.question.clone(),
        open,
        status: FeedStatus::of_decision(kind),
        status_label: kind.label().to_owned(),
        from: decision.filed_by.login.clone(),
        to: decision.decider.clone(),
        team: None,
        waits_on: waiting.first().map(|who| (*who).clone()),
        also_waits_on: waiting.iter().skip(1).map(|who| (*who).clone()).collect(),
        waiting_since: None,
        due_on: decision.due_at.map(|due| due.date_naive()),
        late: open && decision.due_at.is_some_and(|due| due < now),
        answer_overdue: false,
        level: open
            .then(|| ranking.rank(&decision.id, now).map(|ranked| ranked.level))
            .flatten(),
        standing: None,
        project: project(decision.project.as_ref()),
        blocks: links(Direction::Blocks),
        blocked_by: links(Direction::BlockedBy),
        epics: epics
            .iter()
            .filter(|epic| decision_is_tied(epic, decision))
            .map(FeedEpic::of)
            .collect(),
        closed_at: (!open).then(|| {
            decision
                .outcome
                .as_ref()
                .map_or(decision.updated_at, |outcome| outcome.decided_at)
        }),
        answer,
        created_at: decision.created_at,
        updated_at: decision.updated_at,
    }
}

fn of_question(question: &Question, epics: &[Epic], now: DateTime<Utc>) -> FeedItem {
    let open = question.is_open();
    let waits_on = question.waits_on().cloned();
    let answer = question.answer().map(|answer| FeedAnswer {
        option: answer.choice_text(&question.choices).map(str::to_owned),
        text: answer.describe(&question.choices),
        by: answer.by.clone(),
        at: answer.at,
    });
    FeedItem {
        id: RecordId::Question(question.id.clone()),
        kind: FeedKind::Question,
        url: None,
        title: question.question.clone(),
        open,
        status: FeedStatus::of_question(&question.state),
        status_label: sentence(question.state.label()),
        from: question.asked_by.clone(),
        to: question.asked_of.answers().clone(),
        team: question.asked_of.team().cloned(),
        waiting_since: waits_on.as_ref().map(|_| question.waiting_since()),
        waits_on,
        also_waits_on: Vec::new(),
        due_on: None,
        late: false,
        answer_overdue: question.response_overdue(now),
        level: None,
        standing: None,
        project: project(question.project.as_ref()),
        blocks: question
            .blocks
            .iter()
            .filter_map(FeedTarget::of_about)
            .collect(),
        blocked_by: Vec::new(),
        epics: epics
            .iter()
            .filter(|epic| question_is_tied(epic, question))
            .map(FeedEpic::of)
            .collect(),
        closed_at: question.closed_at(),
        answer,
        created_at: question.created_at,
        updated_at: question.updated_at,
    }
}

fn of_expectation(
    expectation: &Expectation,
    world: &RoadmapWorld<'_>,
    epics: &[Epic],
    now: DateTime<Utc>,
) -> FeedItem {
    let open = expectation.is_open();
    let today = now.date_naive();
    let standing = world
        .tree()
        .standing(&expectation.id, today)
        .unwrap_or_else(|| expectation.standing(today));
    let waits_on = expectation.waits_on().cloned();
    let (blocks, blocked_by): (Vec<&About>, Vec<&About>) = expectation
        .about
        .iter()
        .partition(|about| !matches!(about, About::Decision { .. }));
    FeedItem {
        id: RecordId::Expectation(expectation.id.clone()),
        kind: FeedKind::Expectation,
        url: None,
        title: expectation.what.clone(),
        open,
        status: FeedStatus::of_expectation(&expectation.state),
        status_label: sentence(expectation.state.label()),
        from: expectation.expected_by.clone(),
        to: expectation.expected_of.answers().clone(),
        team: expectation.expected_of.team().cloned(),
        waiting_since: waits_on.as_ref().map(|_| expectation.waiting_since()),
        waits_on,
        also_waits_on: Vec::new(),
        due_on: Some(expectation.due),
        late: standing == Standing::Late,
        answer_overdue: expectation.response_overdue(now),
        level: None,
        standing: Some(standing),
        project: project(expectation.project.as_ref()),
        blocks: blocks
            .into_iter()
            .filter_map(FeedTarget::of_about)
            .collect(),
        blocked_by: blocked_by
            .into_iter()
            .filter_map(FeedTarget::of_about)
            .collect(),
        epics: epics
            .iter()
            .filter(|epic| expectation_is_tied(epic, expectation))
            .map(FeedEpic::of)
            .collect(),
        answer: None,
        created_at: expectation.created_at,
        updated_at: expectation.updated_at,
        closed_at: expectation.closed_at(),
    }
}

#[cfg(test)]
mod wire;

#[cfg(test)]
pub(crate) mod testing {
    //! The records the feed's tests and its wire fixture are built from,
    //! each made through the rules.

    use chrono::{DateTime, Utc};

    use super::*;
    use crate::decision::Visibility;
    use crate::expectation::testing::{day, expectation};
    use crate::expectation::{Move as ExpectationMove, MoveContext};
    use crate::link::NewLink;
    use crate::outcome::Outcome;
    use crate::question::Move as QuestionMove;
    use crate::question::testing::question;
    use crate::roadmap::testing::{imported, issue_ref, noon, person};
    use crate::roadmap::{EpicChange, Item};
    use crate::status::Status;
    use crate::testing::{decision, login, option_id, repo};

    /// The day the examples are read: 2026-12-20 at noon UTC.
    pub(crate) fn today() -> DateTime<Utc> {
        noon(2026, 12, 20)
    }

    /// The epic R-3, imported from the epic issue dashpay/platform#7020,
    /// with the question Q-3 joined to it by a person.
    pub(crate) fn limits_epic() -> Epic {
        let mut epic = imported(3, 7020);
        let version = epic.version;
        epic.apply(
            vec![EpicChange::Title("Limits and fees decisions".to_owned())],
            &person("ana"),
            version,
            noon(2026, 12, 17),
        )
        .unwrap();
        let version = epic.version;
        epic.join(
            Item::Question {
                question: QuestionId::numbered(3),
            },
            &person("ana"),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();
        epic
    }

    /// D-35, waiting for petra: it blocks the epic issue 7020 and the pull
    /// request 7044, waits on the pull request 7001, links a thread (left
    /// out of the feed), and is due on the 19th.
    pub(crate) fn waiting_decision() -> Decision {
        let mut made = decision(35);
        made.question = "How many identity keys may one identity hold?".to_owned();
        made.decider = login("petra");
        made.project = Some(repo("DashPay/Platform"));
        made.status = Status::NeedsYou;
        made.importance = crate::decision::Importance::computed(Level::Critical);
        made.due_at = Some(noon(2026, 12, 19));
        for link in [
            NewLink::blocks(LinkTarget::Epic {
                repo: repo("dashpay/platform"),
                number: 7020,
                release: true,
                next_step: true,
            }),
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7044)),
            NewLink::blocked_by(LinkTarget::pull_request(repo("dashpay/platform"), 7001)),
            NewLink::blocks(LinkTarget::Thread {
                thread: crate::testing::thread("t-waiting"),
            }),
        ] {
            made.add_link(link, &login("ana"), noon(2026, 12, 17))
                .unwrap();
        }
        made
    }

    /// D-36, answered with option B by sam on the 18th.
    pub(crate) fn answered_decision() -> Decision {
        let mut made = decision(36);
        made.question = "Who pays for hashing the keys?".to_owned();
        made.status = Status::Decided;
        made.outcome = Some(Outcome {
            answer: Answer::option(option_id("B")),
            note: Some("Kept out of the feed.".to_owned()),
            decided_by: login("sam"),
            decided_at: noon(2026, 12, 18),
            recorded_by_agent: None,
            trusted_grading: false,
        });
        made
    }

    /// L-4, a local decision: never in the feed.
    pub(crate) fn local_decision() -> Decision {
        let mut made = decision(4);
        made.id = DecisionId::local(4);
        made.visibility = Visibility::Local;
        made
    }

    /// Q-3, asked by ana of petra, which D-35 waits on, still unanswered.
    pub(crate) fn open_question() -> Question {
        let mut made = question(3, "ana", "petra");
        made.blocks = vec![About::Decision {
            decision: DecisionId::service(35),
        }];
        made
    }

    /// Q-4, asked by sam of bruno, answered "Yes" with a note on the
    /// 18th.
    pub(crate) fn answered_question() -> Question {
        let mut made = question(4, "sam", "bruno");
        let version = made.version;
        made.apply(
            QuestionMove::Answer {
                choice: Some(0),
                text: Some("ML-DSA-44 it is.".to_owned()),
            },
            &login("bruno"),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();
        made
    }

    /// E-7, expected by ana of bruno by the 19th, agreed on the 18th, about
    /// the epic issue 7020 and depending on D-36: late on the 20th.
    pub(crate) fn late_expectation() -> Expectation {
        let mut made = expectation(7, "ana", "bruno", day(2026, 12, 19));
        made.about = vec![
            About::Epic {
                repo: repo("dashpay/platform"),
                number: 7020,
            },
            About::Decision {
                decision: DecisionId::service(36),
            },
        ];
        let version = made.version;
        made.apply(
            ExpectationMove::Agree,
            &login("bruno"),
            version,
            &MoveContext::default(),
            noon(2026, 12, 18),
        )
        .unwrap();
        made
    }

    /// S-37, a restricted decision like D-35, which D-35 also waits on:
    /// never in the feed, and nothing in it counts it.
    pub(crate) fn restricted_decision() -> Decision {
        let mut made = waiting_decision();
        made.id = DecisionId::restricted(37);
        made.visibility = Visibility::Restricted;
        made.question = "Is this one ever shown?".to_owned();
        let link = NewLink::blocks(LinkTarget::Decision {
            decision: DecisionId::service(35),
        });
        let id = made.next_link_id();
        made.links.push(link.into_link(id, made.decider.clone()));
        made
    }

    /// Everything above, as a register holds it.
    pub(crate) fn records() -> (Vec<Decision>, Vec<Question>, Vec<Expectation>, Vec<Epic>) {
        (
            vec![
                local_decision(),
                waiting_decision(),
                answered_decision(),
                restricted_decision(),
            ],
            vec![open_question(), answered_question()],
            vec![late_expectation()],
            vec![limits_epic()],
        )
    }

    /// The anchor of R-3.
    pub(crate) fn anchor() -> IssueRef {
        issue_ref(7020)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::*;
    use super::*;
    use crate::testing::login;

    fn filter(query: ReadFeedQuery) -> FeedFilter {
        FeedFilter::of(&query).unwrap()
    }

    fn read(query: ReadFeedQuery) -> Vec<FeedItem> {
        let (decisions, questions, expectations, epics) = records();
        let world = RoadmapWorld::new(&decisions, &questions, &expectations);
        items(&world, &epics, &filter(query), today())
    }

    fn ids(items: &[FeedItem]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn should_hold_the_open_and_the_recently_closed_and_never_a_restricted_or_local_decision() {
        let all = read(ReadFeedQuery::default());
        assert_eq!(ids(&all), vec!["D-35", "D-36", "Q-3", "Q-4", "E-7"]);
        let open = read(ReadFeedQuery {
            closed_within_days: Some(0),
            ..ReadFeedQuery::default()
        });
        assert_eq!(ids(&open), vec!["D-35", "Q-3", "E-7"]);
        // Two days back from the 20th at noon: the answers of the 18th at
        // noon are exactly on the edge, and kept.
        let two = read(ReadFeedQuery {
            closed_within_days: Some(2),
            ..ReadFeedQuery::default()
        });
        assert_eq!(ids(&two), vec!["D-35", "D-36", "Q-3", "Q-4", "E-7"]);
        let one = read(ReadFeedQuery {
            closed_within_days: Some(1),
            ..ReadFeedQuery::default()
        });
        assert_eq!(ids(&one), vec!["D-35", "Q-3", "E-7"]);
    }

    #[test]
    fn should_say_whose_move_it_is_and_what_waits_on_it() {
        let all = read(ReadFeedQuery::default());
        let d35 = &all[0];
        assert!(d35.open);
        assert_eq!(d35.status, FeedStatus::NeedsYou);
        assert_eq!(d35.status_label, "Needs you");
        assert_eq!(d35.waits_on, Some(login("petra")));
        assert_eq!((&d35.from, &d35.to), (&login("ana"), &login("petra")));
        assert!(d35.late, "due on the 19th and read on the 20th");
        assert_eq!(d35.level, Some(Level::Critical));
        assert_eq!(d35.project.as_deref(), Some("dashpay/platform"));
        let keys: Vec<&str> = d35
            .blocks
            .iter()
            .filter_map(FeedTarget::github)
            .map(|target| target.key.as_str())
            .collect();
        // The thread is left out.
        assert_eq!(keys, vec!["dashpay/platform#7020", "dashpay/platform#7044"]);
        assert!(matches!(d35.blocks[0], FeedTarget::EpicIssue(_)));
        assert!(matches!(d35.blocks[1], FeedTarget::PullRequest(_)));
        assert_eq!(
            d35.blocked_by[0].github().map(|target| target.url.as_str()),
            Some("https://github.com/dashpay/platform/pull/7001")
        );
        // It names the epic issue of R-3, so it is in R-3's way.
        assert_eq!(d35.epics.len(), 1);
        assert_eq!(d35.epics[0].id.as_str(), "R-3");
        assert_eq!(
            d35.epics[0].issue.as_ref().map(|issue| issue.key.as_str()),
            Some("dashpay/platform#7020")
        );
        assert_eq!(d35.closed_at, None);
        assert_eq!(d35.answer, None);
    }

    #[test]
    fn should_give_the_answer_of_an_answered_decision_and_question() {
        let all = read(ReadFeedQuery::default());
        let d36 = &all[1];
        assert!(!d36.open);
        assert_eq!(d36.waits_on, None);
        assert_eq!(d36.level, None, "a closed decision has no importance");
        let answer = d36.answer.as_ref().unwrap();
        assert_eq!(answer.option.as_deref(), Some("B"));
        assert_eq!(answer.text, "Option B");
        assert_eq!(answer.by, login("sam"));
        assert_eq!(d36.closed_at, Some(answer.at));

        let q4 = &all[3];
        let answer = q4.answer.as_ref().unwrap();
        assert_eq!(answer.option.as_deref(), Some("Yes"));
        assert_eq!(answer.text, "Yes: ML-DSA-44 it is.");
        assert_eq!(q4.status, FeedStatus::Answered);
        assert_eq!(q4.status_label, "Answered");
        assert_eq!(q4.closed_at, Some(answer.at));
    }

    #[test]
    fn should_read_a_question_joined_to_an_epic_and_an_expectation_about_one() {
        let all = read(ReadFeedQuery::default());
        let q3 = &all[2];
        assert_eq!(q3.waits_on, Some(login("petra")));
        assert!(q3.waiting_since.is_some());
        assert!(q3.answer_overdue, "asked on the 17th, read on the 20th");
        assert!(matches!(&q3.blocks[0], FeedTarget::Decision { id, .. } if id.as_str() == "D-35"));
        assert_eq!(q3.epics[0].id.as_str(), "R-3", "joined to R-3");

        let e7 = &all[4];
        assert_eq!(e7.status, FeedStatus::Agreed);
        assert_eq!(e7.status_label, "Agreed");
        assert_eq!(e7.standing, Some(Standing::Late));
        assert!(e7.late);
        assert_eq!(e7.waits_on, None, "an agreed expectation waits on the work");
        assert_eq!(e7.to, login("bruno"));
        assert_eq!(
            e7.due_on,
            Some(crate::expectation::testing::day(2026, 12, 19))
        );
        assert!(matches!(e7.blocks[0], FeedTarget::EpicIssue(_)));
        assert!(
            matches!(&e7.blocked_by[0], FeedTarget::Decision { id, .. } if id.as_str() == "D-36")
        );
        assert_eq!(e7.epics[0].id.as_str(), "R-3");
    }

    #[test]
    fn should_keep_only_what_waits_on_an_issue_when_asked() {
        let anchored = read(ReadFeedQuery {
            blocks: Some("DashPay/Platform#7020".to_owned()),
            ..ReadFeedQuery::default()
        });
        // D-35 and E-7 name it; Q-3 is joined to the epic it anchors.
        assert_eq!(ids(&anchored), vec!["D-35", "Q-3", "E-7"]);
        let pull = read(ReadFeedQuery {
            blocks: Some("dashpay/platform#7044".to_owned()),
            ..ReadFeedQuery::default()
        });
        assert_eq!(ids(&pull), vec!["D-35"]);
        // What a decision waits on is not what waits on it.
        let waited_on = read(ReadFeedQuery {
            blocks: Some("dashpay/platform#7001".to_owned()),
            ..ReadFeedQuery::default()
        });
        assert!(waited_on.is_empty());
        let questions = read(ReadFeedQuery {
            kind: Some(FeedKind::Question),
            ..ReadFeedQuery::default()
        });
        assert_eq!(ids(&questions), vec!["Q-3", "Q-4"]);
    }

    #[test]
    fn should_refuse_a_query_it_cannot_read() {
        let error = FeedFilter::of(&ReadFeedQuery {
            blocks: Some("platform 7020".to_owned()),
            closed_within_days: Some(MAX_FEED_CLOSED_DAYS + 1),
            ..ReadFeedQuery::default()
        })
        .unwrap_err();
        let fields: Vec<&str> = error.problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, vec!["blocks", "closedWithinDays"]);
        assert_eq!(
            filter(ReadFeedQuery {
                blocks: Some("  ".to_owned()),
                ..ReadFeedQuery::default()
            })
            .blocks,
            None
        );
        assert_eq!(
            filter(ReadFeedQuery::default()).closed_within_days,
            FEED_CLOSED_DAYS
        );
        assert_eq!(filter(ReadFeedQuery::default()).blocks, None);
        assert_eq!(
            filter(ReadFeedQuery {
                blocks: Some("dashpay/platform#7020".to_owned()),
                ..ReadFeedQuery::default()
            })
            .blocks,
            Some(anchor())
        );
    }

    #[test]
    fn should_page_in_the_feeds_order() {
        let all = read(ReadFeedQuery::default());
        let (first, next) = page(all.clone(), None, 2);
        assert_eq!(ids(&first), vec!["D-35", "D-36"]);
        let next = next.unwrap();
        assert_eq!(
            next,
            FeedPlace {
                kind: FeedKind::Decision,
                number: 36
            }
        );
        let (second, next) = page(all.clone(), Some(next), 2);
        assert_eq!(ids(&second), vec!["Q-3", "Q-4"]);
        let (third, next) = page(all.clone(), next, 2);
        assert_eq!(ids(&third), vec!["E-7"]);
        assert_eq!(next, None);
        // Exactly a page: no cursor after it.
        let (whole, next) = page(all, None, 5);
        assert_eq!(whole.len(), 5);
        assert_eq!(next, None);
    }

    #[test]
    fn should_give_each_record_its_address_on_the_web_page() {
        let page = FeedPage {
            version: FEED_VERSION,
            generated_at: today(),
            items: read(ReadFeedQuery::default()),
            next_cursor: None,
        }
        .with_web("https://decisions.example.org/");
        let urls: Vec<Option<&str>> = page.items.iter().map(|item| item.url.as_deref()).collect();
        assert_eq!(
            urls,
            vec![
                Some("https://decisions.example.org/#/d/D-35"),
                Some("https://decisions.example.org/#/d/D-36"),
                Some("https://decisions.example.org/#/q/Q-3"),
                Some("https://decisions.example.org/#/q/Q-4"),
                Some("https://decisions.example.org/#/e/E-7"),
            ]
        );
        assert_eq!(
            page.items[0].epics[0].url.as_deref(),
            Some("https://decisions.example.org/#/r/R-3")
        );
        assert!(matches!(
            &page.items[2].blocks[0],
            FeedTarget::Decision { url: Some(url), .. } if url == "https://decisions.example.org/#/d/D-35"
        ));
    }

    #[test]
    fn should_read_back_the_kind_and_number_of_every_id() {
        for (text, kind, number) in [
            ("\"D-12\"", FeedKind::Decision, 12),
            ("\"Q-3\"", FeedKind::Question, 3),
            ("\"E-7\"", FeedKind::Expectation, 7),
        ] {
            let id: RecordId = serde_json::from_str(text).unwrap();
            assert_eq!(id.place(), FeedPlace { kind, number });
        }
        assert!(serde_json::from_str::<RecordId>("\"R-3\"").is_err());
        assert_eq!(FeedKind::Question.key(), "question");
    }

    #[test]
    fn should_keep_the_time_a_record_closed_when_it_changes_later() {
        use crate::expectation::{Move as ExpectationMove, MoveContext};
        use crate::question::Move as QuestionMove;
        use crate::roadmap::testing::noon;

        // E-7 is closed as not met on the 20th, and bruno says why on the
        // 21st.
        let mut missed = late_expectation();
        let version = missed.version;
        missed
            .apply(
                ExpectationMove::Miss { note: None },
                &login("ana"),
                version,
                &MoveContext::default(),
                noon(2026, 12, 20),
            )
            .unwrap();
        let version = missed.version;
        missed
            .apply(
                ExpectationMove::Explain {
                    note: "The keys were waiting on D-36.".to_owned(),
                    because: None,
                },
                &login("bruno"),
                version,
                &MoveContext::default(),
                noon(2026, 12, 21),
            )
            .unwrap();
        // Q-4 was answered on the 18th; bruno changes the answer on the
        // 19th.
        let mut changed = answered_question();
        let version = changed.version;
        changed
            .apply(
                QuestionMove::Answer {
                    choice: Some(1),
                    text: None,
                },
                &login("bruno"),
                version,
                noon(2026, 12, 19),
            )
            .unwrap();

        let world = RoadmapWorld::new(
            &[],
            std::slice::from_ref(&changed),
            std::slice::from_ref(&missed),
        );
        let found = items(
            &world,
            &[],
            &filter(ReadFeedQuery::default()),
            noon(2026, 12, 21),
        );
        let [q4, e7] = found.as_slice() else {
            panic!("{found:?}");
        };
        assert_eq!(e7.closed_at, Some(noon(2026, 12, 20)));
        assert_eq!(q4.closed_at, Some(noon(2026, 12, 18)));
        assert_eq!(
            q4.answer.as_ref().map(|answer| answer.at),
            Some(noon(2026, 12, 19))
        );

        // Fifteen days after it closed, E-7 is out of the default window
        // although it changed since.
        let later = items(
            &world,
            &[],
            &filter(ReadFeedQuery::default()),
            noon(2027, 1, 4),
        );
        assert_eq!(ids(&later), Vec::<&str>::new());
    }

    #[test]
    fn should_give_a_decisions_level_as_the_rules_have_it_now() {
        use crate::status::Status;

        // D-40 was stored as critical, but nothing waits on it and it has
        // no date: the rules give it low now.
        let mut stale = crate::testing::decision(40);
        stale.status = Status::NeedsYou;
        stale.importance = crate::decision::Importance::computed(Level::Critical);
        let decisions = [stale];
        let world = RoadmapWorld::new(&decisions, &[], &[]);
        let found = items(&world, &[], &filter(ReadFeedQuery::default()), today());
        assert_eq!(found[0].level, Some(Level::Low));
    }
}
