//! The roadmap: the team's epics and the categories they are in.
//!
//! "Segwit is an epic, and it is in the PQAI category." An epic is a larger
//! piece of work. It may be a GitHub issue too (its `anchor`), and what
//! belongs to it are issues and pull requests on GitHub, and decisions,
//! questions and expectations in this register. Tasks stay on GitHub: an
//! epic points at them and copies nothing from them.
//!
//! - This module: the records ([`Epic`], [`Category`]), who made each
//!   thing ([`Source`]), what belongs to an epic ([`Item`], [`Join`]),
//!   what an app last saw of its issues and pull requests ([`Sighting`])
//!   and how one is made ([`NewEpic`], [`Epic::from_issue`]).
//! - [`area`]: the three areas an epic can be in, and the one table that
//!   guesses an epic's area from its project.
//! - [`release`]: the version an epic is planned for, and the one guessed
//!   from the milestone of its GitHub issue.
//! - [`change`]: every way an epic changes after it is made. Nothing
//!   changes one except the functions there.
//! - [`way`]: what is in an epic's way. Worked out, never stored.
//! - [`progress`]: how far an epic, and a category, has got: the state of
//!   each thing that belongs to it, and the counts. Worked out, never
//!   stored.
//! - [`detail`]: what a part of the roadmap has done and has left, item
//!   by item, for a screen that shows each category as a goal. Worked
//!   out, never stored.
//! - [`slip`]: why an epic slipped: what tied to it was missed, is at
//!   risk or held it up, and what happened, in time order. Worked out,
//!   never stored.
//! - [`grouping`]: the automatic grouping. What its thread is given, the
//!   report it returns, what that report may do, and when a run may start.
//!
//! Three kinds of author can make and change these records: a person, the
//! import of an epic issue an app saw on GitHub, and the automatic
//! grouping. Each epic, category and join says which made it. What a
//! person set by hand is marked in [`Held`], and neither the import nor
//! the machine changes a held field.
//!
//! The roadmap is the team's shared plan, so it lives only in the team's
//! service. Nothing here is ever written to GitHub.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{CategoryName, DecisionId, EpicId, ExpectationId, Login, QuestionId, Repo};
use crate::limits::{
    MAX_CATEGORY_SUMMARY_CHARS, MAX_CATEGORY_TITLE_CHARS, MAX_EPIC_ITEMS, MAX_EPIC_LEFT_OUT,
    MAX_EPIC_RELEASE_CHARS, MAX_EPIC_SUMMARY_CHARS, MAX_EPIC_TITLE_CHARS, MAX_OBSERVED_TEXT_CHARS,
    MAX_URL_CHARS,
};
use crate::validate::{Problem, Problems};

pub mod area;
pub mod change;
pub mod detail;
pub mod grouping;
pub mod progress;
pub mod release;
pub mod runs;
pub mod slip;
pub mod way;
#[cfg(test)]
mod wire;

pub use area::{Area, area_set};
pub use change::{EpicChange, EpicError, EpicField, Joined, Skipped, StateKind, join_among};
pub use detail::{PartDetail, PartItem, tasks_of};
pub use grouping::{
    GroupingError, GroupingInput, GroupingOutcome, GroupingReport, GroupingRun, GroupingState,
};
pub use progress::{EpicItemState, EpicProgress, EpicTally, ItemState, Rollup, Tally};
pub use slip::{
    EpicSlip, SlipCause, SlipDecision, SlipEvent, SlipExpectation, SlipLevel, SlipWait,
};
pub use way::{InTheWay, decision_is_tied, expectation_is_tied, in_the_way, question_is_tied};

/// Who made an epic, a category or a join, or made a change. In JSON it is
/// an object tagged by `kind`, for example `{"kind":"person","login":"sam"}`
/// or `{"kind":"import"}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Source {
    /// A person, by hand.
    Person {
        /// That person.
        login: Login,
    },
    /// The import: made from a GitHub epic issue an app reported.
    Import,
    /// The automatic grouping, which makes epics, puts them in categories
    /// and joins items by itself.
    Machine,
}

impl Source {
    /// The person `login`.
    pub fn person(login: Login) -> Self {
        Source::Person { login }
    }

    /// True for a person. Only a person holds a field, and only a person
    /// changes a held one.
    pub fn is_person(&self) -> bool {
        matches!(self, Source::Person { .. })
    }

    /// The source in words, as in "joined by sam".
    pub fn describe(&self) -> String {
        match self {
            Source::Person { login } => login.to_string(),
            Source::Import => "the import from GitHub".to_owned(),
            Source::Machine => "the automatic grouping".to_owned(),
        }
    }
}

/// One GitHub issue: the repository and the issue's number.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    /// The repository.
    pub repo: Repo,
    /// The issue's number.
    pub number: u64,
}

impl IssueRef {
    /// Reads an issue written as `owner/name#number`, the way
    /// [`IssueRef`] prints itself. `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let (repo, number) = text.rsplit_once('#')?;
        let number = number.parse::<u64>().ok().filter(|number| *number > 0)?;
        Some(Self {
            repo: Repo::parse(repo).ok()?,
            number,
        })
    }
}

impl std::fmt::Display for IssueRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}", self.repo, self.number)
    }
}

/// Something that belongs to an epic. In JSON it is an object tagged by
/// `kind`. An issue or a pull request is on GitHub and only pointed at; a
/// decision, a question or an expectation is in this register.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Item {
    /// An issue on GitHub.
    Issue {
        /// The repository.
        repo: Repo,
        /// The issue's number.
        number: u64,
    },
    /// A pull request on GitHub.
    PullRequest {
        /// The repository.
        repo: Repo,
        /// The pull request's number.
        number: u64,
    },
    /// A decision in the team's register.
    Decision {
        /// That decision.
        decision: DecisionId,
    },
    /// A question in the team's register.
    Question {
        /// That question.
        question: QuestionId,
    },
    /// An expectation in the team's register.
    Expectation {
        /// That expectation.
        expectation: ExpectationId,
    },
}

impl Item {
    /// The item in words, such as `issue dashpay/platform#7100` or
    /// `decision D-5`.
    pub fn describe(&self) -> String {
        match self {
            Item::Issue { repo, number } => format!("issue {repo}#{number}"),
            Item::PullRequest { repo, number } => format!("pull request {repo}#{number}"),
            Item::Decision { decision } => format!("decision {decision}"),
            Item::Question { question } => format!("question {question}"),
            Item::Expectation { expectation } => format!("expectation {expectation}"),
        }
    }

    /// True for an issue or a pull request: it belongs to at most one
    /// epic. A decision, a question or an expectation may be in several.
    pub fn in_one_epic_only(&self) -> bool {
        matches!(self, Item::Issue { .. } | Item::PullRequest { .. })
    }

    /// The number of an issue or pull request. `None` for the rest.
    fn number(&self) -> Option<u64> {
        match self {
            Item::Issue { number, .. } | Item::PullRequest { number, .. } => Some(*number),
            Item::Decision { .. } | Item::Question { .. } | Item::Expectation { .. } => None,
        }
    }
}

/// One item that belongs to an epic, with who joined it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Join {
    /// What belongs to the epic.
    pub item: Item,
    /// Who joined it: a person, the import, or the automatic grouping.
    pub by: Source,
    /// When it was joined.
    pub at: DateTime<Utc>,
    /// For an issue or a pull request: what an app last saw of it on
    /// GitHub. Left out until one has reported it, and always for a
    /// decision, a question or an expectation. Noting it does not raise
    /// the epic's version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Sighting>,
}

/// Where an issue or a pull request stands on GitHub, as an app saw it.
/// In JSON it is one word, such as `merged`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GithubState {
    /// Open: an open issue, or an open pull request (a draft too).
    Open,
    /// An issue closed as completed. An issue closed with no reason given
    /// is completed, as GitHub closes one by default.
    Completed,
    /// An issue closed as not planned.
    NotPlanned,
    /// An issue closed as a duplicate of another.
    Duplicate,
    /// A merged pull request.
    Merged,
    /// A pull request closed without merging.
    Closed,
}

impl GithubState {
    /// Where the work stands for the roadmap: an issue closed as
    /// completed, or a merged pull request, is done; an issue closed as
    /// not planned or as a duplicate, or a pull request closed without
    /// merging, is dropped; anything open is open.
    pub fn progress(self) -> StateKind {
        match self {
            GithubState::Open => StateKind::Open,
            GithubState::Completed | GithubState::Merged => StateKind::Done,
            GithubState::NotPlanned | GithubState::Duplicate | GithubState::Closed => {
                StateKind::Dropped
            }
        }
    }

    /// True when an issue or a pull request can be in this state: merged
    /// and closed without merging are a pull request's, the three ways to
    /// close an issue are an issue's, and open is both. False for a
    /// decision, a question or an expectation, which are not on GitHub.
    pub fn fits(self, item: &Item) -> bool {
        match item {
            Item::Issue { .. } => matches!(
                self,
                GithubState::Open
                    | GithubState::Completed
                    | GithubState::NotPlanned
                    | GithubState::Duplicate
            ),
            Item::PullRequest { .. } => matches!(
                self,
                GithubState::Open | GithubState::Merged | GithubState::Closed
            ),
            Item::Decision { .. } | Item::Question { .. } | Item::Expectation { .. } => false,
        }
    }

    /// The words for it, as a "What's left?" thread is told where an
    /// issue or a pull request stood when an app last saw it.
    pub fn label(self) -> &'static str {
        match self {
            GithubState::Open => "open",
            GithubState::Completed => "closed as completed",
            GithubState::NotPlanned => "closed as not planned",
            GithubState::Duplicate => "closed as a duplicate",
            GithubState::Merged => "merged",
            GithubState::Closed => "closed without merging",
        }
    }
}

/// What an app last saw of an issue or a pull request that belongs to an
/// epic. The register does not treat it as the truth, only as the last
/// thing seen, so that a screen can show it where GitHub is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Sighting {
    /// Its title on GitHub.
    pub title: String,
    /// Where it stands on GitHub.
    pub state: GithubState,
    /// When it was merged or closed, while it is. `None` while it is open,
    /// and when GitHub gave no time.
    pub closed_at: Option<DateTime<Utc>>,
    /// When this was first seen. A later report of the same thing does not
    /// move it.
    pub observed_at: DateTime<Utc>,
}

impl Sighting {
    /// True when `other` shows the same thing, whenever it was seen.
    pub fn same_sight(&self, other: &Sighting) -> bool {
        self.title == other.title && self.state == other.state && self.closed_at == other.closed_at
    }

    /// The same sight, seen no later than `now`. The time is the app's own
    /// clock: one that runs ahead would make every later sight look older
    /// and so be ignored, so the register keeps the earlier of the two.
    pub fn no_later_than(mut self, now: DateTime<Utc>) -> Self {
        self.observed_at = self.observed_at.min(now);
        self
    }

    /// Everything wrong with what an app says it saw of `item`, with each
    /// field under `field`: a title of at most
    /// [`MAX_OBSERVED_TEXT_CHARS`], a state an issue or a pull request of
    /// that kind can be in, and no time of closing while it is open.
    pub fn problems(&self, field: &str, item: &Item) -> Vec<Problem> {
        let mut problems = Problems::default();
        problems.text(
            &format!("{field}.title"),
            "The title",
            &self.title,
            MAX_OBSERVED_TEXT_CHARS,
        );
        if !self.state.fits(item) {
            problems.add(
                format!("{field}.state"),
                format!("The {} cannot be in that state on GitHub.", item.describe()),
            );
        }
        if self.state == GithubState::Open && self.closed_at.is_some() {
            problems.add(
                format!("{field}.closedAt"),
                "Something open on GitHub has no time it was closed.",
            );
        }
        problems.into_vec()
    }
}

/// Where an epic stands. In JSON it is an object tagged by `state`, for
/// example `{"state":"open"}` or `{"state":"done","at":"2026-12-18T12:00:00Z"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EpicState {
    /// Still being worked on, or still planned.
    Open,
    /// Finished.
    Done {
        /// When it was marked done.
        at: DateTime<Utc>,
    },
    /// Given up: it will not be done.
    Dropped {
        /// When it was dropped.
        at: DateTime<Utc>,
    },
}

impl EpicState {
    /// The words shown to people, on the pill beside an epic.
    pub fn label(&self) -> &'static str {
        match self {
            EpicState::Open => "Open",
            EpicState::Done { .. } => "Done",
            EpicState::Dropped { .. } => "Dropped",
        }
    }

    /// Which of the three it is, without the time.
    pub fn kind(&self) -> StateKind {
        match self {
            EpicState::Open => StateKind::Open,
            EpicState::Done { .. } => StateKind::Done,
            EpicState::Dropped { .. } => StateKind::Dropped,
        }
    }
}

/// Which fields of an epic a person has set by hand. The import and the
/// automatic grouping never change a field that is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// True once a person has set the title.
    pub title: bool,
    /// True once a person has set the summary.
    pub summary: bool,
    /// True once a person has set the category, or taken the epic out of
    /// one.
    pub category: bool,
    /// True once a person has set the state.
    pub state: bool,
    /// True once a person has set the repository it is about, or said
    /// that it is about none.
    #[serde(default)]
    pub project: bool,
    /// True once a person has set the GitHub issue that is the epic, or
    /// said that it has none.
    #[serde(default)]
    pub anchor: bool,
    /// True once a person has set the areas it is in, or said that it is
    /// in none (its area is then guessed from its project).
    #[serde(default)]
    pub areas: bool,
    /// True once a person has set the version it is planned for, or said
    /// that it has none (its version is then guessed from the milestone
    /// of its GitHub issue).
    #[serde(default)]
    pub release: bool,
}

/// How many sub-issues an issue has on GitHub, and how many are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubIssues {
    /// How many sub-issues the issue has.
    pub total: u32,
    /// How many of them are closed.
    pub done: u32,
}

/// What an app last saw of an epic's anchor issue on GitHub. The register
/// does not treat it as the truth, only as the last thing seen, so that a
/// screen can show it where GitHub is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    /// The issue's title on GitHub.
    pub title: String,
    /// True while the issue is open on GitHub.
    pub open: bool,
    /// The title of the milestone the issue is in, when it is in one.
    pub milestone: Option<String>,
    /// Its sub-issues, when GitHub gave a count.
    pub sub_issues: Option<SubIssues>,
    /// The issue's address on GitHub.
    pub url: String,
    /// When this was first seen. A later report of the same thing does not
    /// move it.
    pub observed_at: DateTime<Utc>,
}

impl Observed {
    /// True when `other` shows the same thing, whenever it was seen.
    pub fn same_sight(&self, other: &Observed) -> bool {
        self.title == other.title
            && self.open == other.open
            && self.milestone == other.milestone
            && self.sub_issues == other.sub_issues
            && self.url == other.url
    }

    /// The same sight, seen no later than `now`, for the reason
    /// [`Sighting::no_later_than`] gives.
    pub fn no_later_than(mut self, now: DateTime<Utc>) -> Self {
        self.observed_at = self.observed_at.min(now);
        self
    }

    /// Everything wrong with what an app says it saw, with each field
    /// under `field`: a title, an address on github.com, and no more
    /// sub-issues done than there are.
    pub fn problems(&self, field: &str) -> Vec<Problem> {
        let mut problems = Problems::default();
        problems.text(
            &format!("{field}.title"),
            "The issue's title",
            &self.title,
            MAX_OBSERVED_TEXT_CHARS,
        );
        if let Some(milestone) = &self.milestone {
            problems.at_most(
                &format!("{field}.milestone"),
                "The milestone",
                milestone,
                MAX_OBSERVED_TEXT_CHARS,
            );
        }
        if !self.url.starts_with("https://github.com/") {
            problems.add(
                format!("{field}.url"),
                "The issue's address must start with https://github.com/.",
            );
        }
        problems.at_most(
            &format!("{field}.url"),
            "The issue's address",
            &self.url,
            MAX_URL_CHARS,
        );
        if let Some(sub) = self.sub_issues
            && sub.done > sub.total
        {
            problems.add(
                format!("{field}.subIssues"),
                format!("{} sub-issues are done, of only {}.", sub.done, sub.total),
            );
        }
        problems.into_vec()
    }
}

/// Which fields of a category a person has set by hand. The automatic
/// grouping never changes a field that is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CategoryHeld {
    /// True once a person has set the title.
    pub title: bool,
    /// True once a person has set the summary, or removed it.
    pub summary: bool,
}

/// A category of the roadmap: a name epics are grouped under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    /// Its short name, such as `pqai`. Never changes.
    pub name: CategoryName,
    /// Its name as people write it, such as "PQAI".
    pub title: String,
    /// What the category is for. `None` when nothing was written.
    pub summary: Option<String>,
    /// Who made it: a person, the import, or the automatic grouping.
    pub made_by: Source,
    /// Which of its fields a person has set by hand.
    #[serde(default)]
    pub held: CategoryHeld,
    /// When it was made.
    pub created_at: DateTime<Utc>,
    /// When its title or summary last changed.
    pub updated_at: DateTime<Utc>,
}

impl Category {
    /// The category `name` with this title and summary: a new one made by
    /// `by`, or `existing` with its title and summary replaced. Who made
    /// it and when stay as they were. Every problem is returned, not only
    /// the first.
    ///
    /// What a person sets is held from then on: the title always, and
    /// the summary when the person wrote one for a new category or
    /// changed the one an existing category had.
    /// When `by` is not a person, a held field of `existing` keeps its
    /// value whatever was asked for.
    pub fn put(
        existing: Option<&Category>,
        name: CategoryName,
        title: &str,
        summary: Option<&str>,
        by: &Source,
        now: DateTime<Utc>,
    ) -> Result<Category, Vec<Problem>> {
        let mut title = title.trim();
        let mut summary = summary.map(str::trim).filter(|text| !text.is_empty());
        let mut held = existing.map(|known| known.held).unwrap_or_default();
        if by.is_person() {
            held.title = true;
            held.summary = match existing {
                Some(known) => known.held.summary || known.summary.as_deref() != summary,
                None => summary.is_some(),
            };
        } else if let Some(known) = existing {
            if known.held.title {
                title = known.title.as_str();
            }
            if known.held.summary {
                summary = known.summary.as_deref();
            }
        }
        let mut problems = Problems::default();
        one_line(
            &mut problems,
            "title",
            "The category's title",
            title,
            MAX_CATEGORY_TITLE_CHARS,
        );
        problems.at_most(
            "summary",
            "The summary",
            summary.unwrap_or_default(),
            MAX_CATEGORY_SUMMARY_CHARS,
        );
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(problems);
        }
        Ok(Category {
            name,
            title: title.to_owned(),
            summary: summary.map(str::to_owned),
            made_by: existing.map_or_else(|| by.clone(), |known| known.made_by.clone()),
            held,
            created_at: existing.map_or(now, |known| known.created_at),
            updated_at: now,
        })
    }
}

/// One epic of the roadmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Epic {
    /// `R-<number>`, given by the team's service.
    pub id: EpicId,
    /// What the epic is, as one line.
    pub title: String,
    /// More about it. `None` when nothing was written.
    pub summary: Option<String>,
    /// The category it is in, when it is in one.
    pub category: Option<CategoryName>,
    /// The repository it is mostly about, when there is one.
    pub project: Option<Repo>,
    /// The areas it is in, each once, in the order of [`Area::ALL`].
    /// Empty when none were set: its area is then guessed from its
    /// project ([`Epic::effective_areas`]).
    #[serde(default)]
    pub areas: Vec<Area>,
    /// The version it is planned for, as people say it: "Platform
    /// v5.2.0". One line. `None` when none was set: its version is then
    /// guessed from the milestone of its GitHub issue
    /// ([`Epic::effective_release`]). Not the count of its changes, which
    /// is `version`.
    #[serde(default)]
    pub release: Option<String>,
    /// The GitHub issue that IS this epic, when it has one. No two epics
    /// have the same anchor.
    pub anchor: Option<IssueRef>,
    /// What belongs to it, in the order it was joined. No item twice.
    #[serde(default)]
    pub items: Vec<Join>,
    /// Items a person took out of this epic. Kept so that neither the
    /// import nor the automatic grouping joins them to it again.
    #[serde(default)]
    pub left_out: Vec<Item>,
    /// Where it stands: open, done or dropped.
    pub state: EpicState,
    /// Who made it: a person, the import, or the automatic grouping.
    pub made_by: Source,
    /// Which of its fields a person has set by hand.
    pub held: Held,
    /// What an app last saw of its anchor issue on GitHub. `None` until
    /// one has reported. Noting it does not raise the version.
    pub observed: Option<Observed>,
    /// Goes up by one with every change. A change names the version it
    /// was made against, so two changes cannot overwrite each other.
    pub version: u64,
    /// When it was made.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// An epic as it is made by hand: what its maker knows, and nothing a
/// store gives (the id, who made it, the state, the times).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewEpic {
    /// What the epic is, as one line of at most 120 characters.
    pub title: String,
    /// More about it. May be left out.
    #[serde(default)]
    pub summary: Option<String>,
    /// The category to put it in: one the register has. May be left out.
    #[serde(default)]
    pub category: Option<CategoryName>,
    /// The repository it is mostly about. May be left out.
    #[serde(default)]
    pub project: Option<Repo>,
    /// The GitHub issue that IS this epic, when it has one. May be left
    /// out. No other epic may have the same one.
    #[serde(default)]
    pub anchor: Option<IssueRef>,
    /// The areas it is in: `mobile`, `platform` or `core`, each at most
    /// once. May be left out: its area is then guessed from its project.
    #[serde(default)]
    pub areas: Vec<Area>,
    /// The version it is planned for, as people say it: "Platform
    /// v5.2.0". One line of at most 60 characters. May be left out: its
    /// version is then guessed from the milestone of its GitHub issue.
    #[serde(default)]
    pub release: Option<String>,
}

/// Requires `text` to be one line that is not empty and fits in `max`
/// characters.
pub(crate) fn one_line(problems: &mut Problems, field: &str, what: &str, text: &str, max: usize) {
    problems.text(field, what, text, max);
    if text.contains('\n') {
        problems.add(field, format!("{what} must be one line."));
    }
}

/// The first line of an issue's title, cut to what an epic's title holds.
fn title_from_issue(title: &str) -> String {
    title
        .trim()
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_EPIC_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Epic {
    /// Makes the stored epic from a new one made by `by`.
    ///
    /// It starts open at version 1 with nothing joined. When a person
    /// makes it, the title is held, and so are the summary, the category,
    /// the project, the GitHub issue, the areas and the version when the
    /// person gave them. Every problem is returned, not only the first.
    pub fn from_new(
        new: NewEpic,
        id: EpicId,
        by: Source,
        now: DateTime<Utc>,
    ) -> Result<Epic, Vec<Problem>> {
        let summary = new
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let areas = area_set(&new.areas);
        let release = new.release.as_deref().and_then(release::clean);
        let held = if by.is_person() {
            Held {
                title: true,
                summary: summary.is_some(),
                category: new.category.is_some(),
                state: false,
                project: new.project.is_some(),
                anchor: new.anchor.is_some(),
                areas: !areas.is_empty(),
                release: release.is_some(),
            }
        } else {
            Held::default()
        };
        let epic = Epic {
            id,
            title: new.title.trim().to_owned(),
            summary,
            category: new.category,
            project: new.project,
            areas,
            release,
            anchor: new.anchor,
            items: Vec::new(),
            left_out: Vec::new(),
            state: EpicState::Open,
            made_by: by,
            held,
            observed: None,
            version: 1,
            created_at: now,
            updated_at: now,
        };
        let problems = epic.problems();
        if problems.is_empty() {
            Ok(epic)
        } else {
            Err(problems)
        }
    }

    /// Makes the epic of a GitHub epic issue an app saw: the import.
    ///
    /// Its title is the issue's (the first line, cut to what a title
    /// holds), its project the issue's repository, its anchor the issue.
    /// It starts open, or done when the issue was already closed: that is
    /// where it starts, and from then on only a person changes its state
    /// (see [`Epic::see`]). It is in no area: its area is guessed from its
    /// project. It has no version of its own: its version is guessed from
    /// the issue's milestone. Nothing is held, so a person can still set
    /// every field.
    /// Every problem is returned.
    pub fn from_issue(
        anchor: IssueRef,
        seen: Observed,
        id: EpicId,
        now: DateTime<Utc>,
    ) -> Result<Epic, Vec<Problem>> {
        let mut problems = seen.problems("observed");
        if anchor.number == 0 {
            problems.push(Problem::new(
                "anchor.number",
                "The number must be above zero.",
            ));
        }
        let epic = Epic {
            id,
            title: title_from_issue(&seen.title),
            summary: None,
            category: None,
            project: Some(anchor.repo.clone()),
            areas: Vec::new(),
            release: None,
            anchor: Some(anchor),
            items: Vec::new(),
            left_out: Vec::new(),
            state: if seen.open {
                EpicState::Open
            } else {
                EpicState::Done { at: now }
            },
            made_by: Source::Import,
            held: Held::default(),
            observed: Some(seen),
            version: 1,
            created_at: now,
            updated_at: now,
        };
        if problems.is_empty() {
            problems = epic.problems();
        }
        if problems.is_empty() {
            Ok(epic)
        } else {
            Err(problems)
        }
    }

    /// True while the epic is open: not done and not dropped.
    pub fn is_open(&self) -> bool {
        matches!(self.state, EpicState::Open)
    }

    /// True when `item` belongs to this epic.
    pub fn has(&self, item: &Item) -> bool {
        self.items.iter().any(|join| &join.item == item)
    }

    /// The areas a screen shows for this epic, and whether they were
    /// guessed: the areas stored, or, when none are, the one its project
    /// says ([`Area::of_project`]), guessed.
    pub fn effective_areas(&self) -> (Vec<Area>, bool) {
        if self.areas.is_empty() {
            (vec![Area::of_project(self.project.as_ref())], true)
        } else {
            (area_set(&self.areas), false)
        }
    }

    /// True when the epic is in `area`, as a screen shows it
    /// ([`Epic::effective_areas`]).
    pub fn is_in(&self, area: Area) -> bool {
        self.effective_areas().0.contains(&area)
    }

    /// The version a screen shows for this epic, and whether it was
    /// guessed: the one stored, or, when there is none, the one the
    /// milestone of its GitHub issue says ([`release::guess`]), guessed.
    /// `None` when there is neither.
    pub fn effective_release(&self) -> (Option<String>, bool) {
        if let Some(release) = &self.release {
            return (Some(release.clone()), false);
        }
        let guessed = self
            .anchor
            .as_ref()
            .zip(self.observed.as_ref())
            .and_then(|(anchor, seen)| release::guess(&anchor.repo, seen.milestone.as_deref()?));
        let found = guessed.is_some();
        (guessed, found)
    }

    /// True when `issue` is this epic's anchor.
    pub fn is_anchored_to(&self, issue: &IssueRef) -> bool {
        self.anchor.as_ref() == Some(issue)
    }

    /// Everything wrong with the epic as it stands, not only the first
    /// thing: the title is one line that fits, the summary fits, the
    /// version is one line that fits, numbers
    /// are above zero, no item is there twice, and the epic's own issue is
    /// not one of its items.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Problems::default();
        one_line(
            &mut problems,
            "title",
            "The title",
            &self.title,
            MAX_EPIC_TITLE_CHARS,
        );
        problems.at_most(
            "summary",
            "The summary",
            self.summary.as_deref().unwrap_or_default(),
            MAX_EPIC_SUMMARY_CHARS,
        );
        if let Some(release) = &self.release {
            one_line(
                &mut problems,
                "release",
                "The version",
                release,
                MAX_EPIC_RELEASE_CHARS,
            );
        }
        if self
            .anchor
            .as_ref()
            .is_some_and(|anchor| anchor.number == 0)
        {
            problems.add("anchor.number", "The number must be above zero.");
        }
        problems.count("items", "items", self.items.len(), MAX_EPIC_ITEMS);
        for (index, join) in self.items.iter().enumerate() {
            let field = format!("items[{index}]");
            if join.item.number() == Some(0) {
                problems.add(format!("{field}.number"), "The number must be above zero.");
            }
            if let Some(seen) = &join.seen {
                for problem in seen.problems(&format!("{field}.seen"), &join.item) {
                    problems.add(problem.field, problem.message);
                }
            }
            if self.items[..index]
                .iter()
                .any(|earlier| earlier.item == join.item)
            {
                problems.add(
                    &field,
                    format!("The {} is listed twice.", join.item.describe()),
                );
            }
            if let (Item::Issue { repo, number }, Some(anchor)) = (&join.item, &self.anchor)
                && repo == &anchor.repo
                && *number == anchor.number
            {
                problems.add(
                    &field,
                    format!("Issue {anchor} is the epic itself, so it cannot also belong to it."),
                );
            }
        }
        problems.count(
            "leftOut",
            "items taken out",
            self.left_out.len(),
            MAX_EPIC_LEFT_OUT,
        );
        problems.into_vec()
    }
}

/// What is wrong with putting an epic in `category`, if anything: it has
/// to be one of `known`, the categories the register holds. A store asks
/// this before it makes an epic or changes one's category.
pub fn category_problem(category: Option<&CategoryName>, known: &[Category]) -> Option<Problem> {
    let category = category?;
    if known.iter().any(|held| &held.name == category) {
        None
    } else {
        Some(Problem::new(
            "category",
            format!("There is no category named {category}."),
        ))
    }
}

/// The epic among `epics` whose anchor is `issue`, other than `except`.
/// The check behind "at most one epic per anchor": a store asks it before
/// it gives an epic an anchor.
pub fn anchored_to<'a>(
    epics: &'a [Epic],
    issue: &IssueRef,
    except: Option<&EpicId>,
) -> Option<&'a Epic> {
    epics
        .iter()
        .find(|epic| Some(&epic.id) != except && epic.is_anchored_to(issue))
}

/// The epic among `epics`, other than `except`, that `item` already
/// belongs to, when `item` is one that belongs to one epic only (an issue
/// or a pull request). `None` for a decision, a question or an
/// expectation, which may be in several.
pub fn holder_of<'a>(epics: &'a [Epic], item: &Item, except: &EpicId) -> Option<&'a Epic> {
    if !item.in_one_epic_only() {
        return None;
    }
    epics
        .iter()
        .find(|epic| &epic.id != except && epic.has(item))
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;
    use crate::testing::{login, repo};

    /// Noon UTC on that day.
    pub(crate) fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
    }

    pub(crate) fn id(number: u64) -> EpicId {
        EpicId::numbered(number)
    }

    pub(crate) fn category(name: &str) -> CategoryName {
        CategoryName::parse(name).unwrap()
    }

    pub(crate) fn person(name: &str) -> Source {
        Source::person(login(name))
    }

    pub(crate) fn issue_ref(number: u64) -> IssueRef {
        IssueRef {
            repo: repo("dashpay/platform"),
            number,
        }
    }

    pub(crate) fn issue(number: u64) -> Item {
        Item::Issue {
            repo: repo("dashpay/platform"),
            number,
        }
    }

    pub(crate) fn pull_request(number: u64) -> Item {
        Item::PullRequest {
            repo: repo("dashpay/platform"),
            number,
        }
    }

    /// What an app saw of the epic issue `number`: open, in a milestone,
    /// with three of eight sub-issues done.
    pub(crate) fn seen(number: u64, title: &str, open: bool) -> Observed {
        Observed {
            title: title.to_owned(),
            open,
            milestone: Some("v5.2".to_owned()),
            sub_issues: Some(SubIssues { total: 8, done: 3 }),
            url: format!("https://github.com/dashpay/platform/issues/{number}"),
            observed_at: noon(2026, 12, 17),
        }
    }

    /// A new epic with a title and nothing else.
    pub(crate) fn new_epic(title: &str) -> NewEpic {
        NewEpic {
            title: title.to_owned(),
            summary: None,
            category: None,
            project: None,
            anchor: None,
            areas: Vec::new(),
            release: None,
        }
    }

    /// What an app saw of an issue or a pull request: in `state`, closed
    /// at noon on 2026-12-19 when it is closed, seen at noon on that
    /// `december` day.
    pub(crate) fn sighting(title: &str, state: GithubState, december: u32) -> Sighting {
        Sighting {
            title: title.to_owned(),
            state,
            closed_at: (state != GithubState::Open).then(|| noon(2026, 12, 19)),
            observed_at: noon(2026, 12, december),
        }
    }

    /// `R-<number>`, made by the person `by` at noon on 2026-12-17.
    pub(crate) fn epic(number: u64, by: &str) -> Epic {
        Epic::from_new(
            new_epic("Segwit"),
            id(number),
            person(by),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    /// `R-<number>`, imported from the open epic issue `issue` at noon on
    /// 2026-12-17.
    pub(crate) fn imported(number: u64, issue: u64) -> Epic {
        Epic::from_issue(
            issue_ref(issue),
            seen(issue, "Epic: post-quantum identity keys", true),
            id(number),
            noon(2026, 12, 17),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::*;
    use super::*;
    use crate::testing::{login, repo};

    fn fields(problems: &[Problem]) -> Vec<&str> {
        problems.iter().map(|p| p.field.as_str()).collect()
    }

    #[test]
    fn should_start_open_with_the_title_held_when_a_person_makes_it() {
        let made = epic(3, "sam");
        assert_eq!(made.id.as_str(), "R-3");
        assert_eq!(made.title, "Segwit");
        assert_eq!(made.state, EpicState::Open);
        assert_eq!(made.made_by, person("sam"));
        assert_eq!(
            made.held,
            Held {
                title: true,
                ..Held::default()
            }
        );
        assert_eq!(made.version, 1);
        assert!(made.items.is_empty() && made.left_out.is_empty());
        assert!(made.is_open());
        assert_eq!(made.observed, None);
    }

    #[test]
    fn should_hold_the_summary_and_the_category_a_person_gave() {
        let new = NewEpic {
            title: "  Segwit  ".to_owned(),
            summary: Some("  Smaller signatures on chain.\n".to_owned()),
            category: Some(category("pqai")),
            project: Some(repo("dashpay/platform")),
            anchor: Some(issue_ref(7005)),
            areas: vec![Area::Core, Area::Mobile, Area::Core],
            release: Some("  Core   v24 ".to_owned()),
        };
        let made = Epic::from_new(new.clone(), id(1), person("sam"), noon(2026, 12, 17)).unwrap();
        assert_eq!(made.title, "Segwit");
        assert_eq!(
            made.summary.as_deref(),
            Some("Smaller signatures on chain.")
        );
        assert_eq!(
            made.held,
            Held {
                title: true,
                summary: true,
                category: true,
                state: false,
                project: true,
                anchor: true,
                areas: true,
                release: true,
            }
        );
        // The areas are a set, in the listed order.
        assert_eq!(made.areas, vec![Area::Mobile, Area::Core]);
        // The version is kept with one space between its words.
        assert_eq!(made.release.as_deref(), Some("Core v24"));
        assert_eq!(
            made.effective_areas(),
            (vec![Area::Mobile, Area::Core], false)
        );
        // The machine holds nothing, whatever it gave.
        let by_machine = Epic::from_new(new, id(2), Source::Machine, noon(2026, 12, 17)).unwrap();
        assert_eq!(by_machine.held, Held::default());
        assert_eq!(by_machine.made_by, Source::Machine);
        // A summary of spaces is no summary.
        let mut blank = new_epic("Segwit");
        blank.summary = Some("  ".to_owned());
        let made = Epic::from_new(blank, id(3), person("sam"), noon(2026, 12, 17)).unwrap();
        assert_eq!(made.summary, None);
        assert!(!made.held.summary);
    }

    #[test]
    fn should_refuse_a_new_epic_and_name_every_problem() {
        let bad = NewEpic {
            title: format!("{}\nmore", "x".repeat(MAX_EPIC_TITLE_CHARS)),
            summary: Some("x".repeat(MAX_EPIC_SUMMARY_CHARS + 1)),
            category: None,
            project: None,
            anchor: Some(issue_ref(0)),
            areas: Vec::new(),
            release: Some("v".repeat(MAX_EPIC_RELEASE_CHARS + 1)),
        };
        let problems = Epic::from_new(bad, id(1), person("sam"), noon(2026, 12, 17)).unwrap_err();
        assert_eq!(
            fields(&problems),
            ["title", "title", "summary", "release", "anchor.number"]
        );
        assert_eq!(
            problems[0].message,
            "The title is 125 characters long; the most is 120."
        );
        assert_eq!(problems[1].message, "The title must be one line.");
        let empty =
            Epic::from_new(new_epic(" "), id(1), person("sam"), noon(2026, 12, 17)).unwrap_err();
        assert_eq!(empty[0].message, "The title is empty.");
    }

    #[test]
    fn should_make_the_epic_of_an_issue_an_app_saw() {
        let made = imported(4, 7005);
        assert_eq!(made.title, "Epic: post-quantum identity keys");
        assert_eq!(made.made_by, Source::Import);
        assert_eq!(made.project, Some(repo("dashpay/platform")));
        assert_eq!(made.anchor, Some(issue_ref(7005)));
        assert_eq!(made.state, EpicState::Open);
        assert_eq!(made.held, Held::default());
        assert_eq!(
            made.observed.as_ref().unwrap().milestone.as_deref(),
            Some("v5.2")
        );
        assert_eq!(made.version, 1);

        // A closed issue makes a done epic.
        let closed = Epic::from_issue(
            issue_ref(7006),
            seen(7006, "Epic: withdrawals", false),
            id(5),
            noon(2026, 12, 18),
        )
        .unwrap();
        assert_eq!(
            closed.state,
            EpicState::Done {
                at: noon(2026, 12, 18)
            }
        );
    }

    #[test]
    fn should_cut_a_long_issue_title_to_one_line_that_fits() {
        let long = format!("{} tail", "x".repeat(MAX_EPIC_TITLE_CHARS));
        let made = Epic::from_issue(
            issue_ref(7005),
            seen(7005, &long, true),
            id(1),
            noon(2026, 12, 17),
        )
        .unwrap();
        assert_eq!(made.title, "x".repeat(MAX_EPIC_TITLE_CHARS));
        // What was seen keeps the whole title.
        assert_eq!(made.observed.unwrap().title, long);
    }

    #[test]
    fn should_refuse_what_an_app_could_not_have_seen() {
        let mut odd = seen(7005, " ", true);
        odd.url = "https://example.org/issues/7005".to_owned();
        odd.milestone = Some("m".repeat(MAX_OBSERVED_TEXT_CHARS + 1));
        odd.sub_issues = Some(SubIssues { total: 2, done: 3 });
        let problems = Epic::from_issue(issue_ref(0), odd, id(1), noon(2026, 12, 17)).unwrap_err();
        assert_eq!(
            fields(&problems),
            [
                "observed.title",
                "observed.milestone",
                "observed.url",
                "observed.subIssues",
                "anchor.number"
            ]
        );
        assert_eq!(
            problems[2].message,
            "The issue's address must start with https://github.com/."
        );
        assert_eq!(problems[3].message, "3 sub-issues are done, of only 2.");
    }

    #[test]
    fn should_make_a_category_and_keep_who_made_it_when_it_is_edited() {
        let made = Category::put(
            None,
            category("pqai"),
            " PQAI ",
            Some(" Post-quantum and AI work. "),
            &person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap();
        assert_eq!(made.name.as_str(), "pqai");
        assert_eq!(made.title, "PQAI");
        assert_eq!(made.summary.as_deref(), Some("Post-quantum and AI work."));
        assert_eq!(made.made_by, person("sam"));

        let edited = Category::put(
            Some(&made),
            category("pqai"),
            "Post-quantum",
            Some("  "),
            &person("ana"),
            noon(2026, 12, 19),
        )
        .unwrap();
        assert_eq!(edited.title, "Post-quantum");
        assert_eq!(edited.summary, None);
        assert_eq!(edited.made_by, person("sam"));
        assert_eq!(edited.created_at, noon(2026, 12, 17));
        assert_eq!(edited.updated_at, noon(2026, 12, 19));
        // Ana removed the summary Sam wrote: that is her choice, and held.
        assert_eq!(
            edited.held,
            CategoryHeld {
                title: true,
                summary: true
            }
        );

        let long_title = "t".repeat(MAX_CATEGORY_TITLE_CHARS + 1);
        let long_summary = "s".repeat(MAX_CATEGORY_SUMMARY_CHARS + 1);
        let problems = Category::put(
            None,
            category("pqai"),
            &long_title,
            Some(&long_summary),
            &Source::Machine,
            noon(2026, 12, 17),
        )
        .unwrap_err();
        assert_eq!(fields(&problems), ["title", "summary"]);
        let empty = Category::put(
            None,
            category("pqai"),
            " ",
            None,
            &person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap_err();
        assert_eq!(empty[0].message, "The category's title is empty.");
    }

    #[test]
    fn should_hold_what_a_person_set_of_a_category_and_keep_it_from_the_machine() {
        let machine = Source::Machine;
        // Made by the machine: nothing is held, and the machine may change
        // it again.
        let made = Category::put(
            None,
            category("wallet"),
            "Wallet",
            Some("Wallet work."),
            &machine,
            noon(2026, 12, 17),
        )
        .unwrap();
        assert_eq!(made.made_by, machine);
        assert_eq!(made.held, CategoryHeld::default());
        let again = Category::put(
            Some(&made),
            category("wallet"),
            "Wallets",
            None,
            &machine,
            noon(2026, 12, 18),
        )
        .unwrap();
        assert_eq!(again.title, "Wallets");
        assert_eq!(again.summary, None);
        assert_eq!(again.held, CategoryHeld::default());

        // A person gives it a title and leaves the summary as it is: the
        // title is held, the summary is not.
        let titled = Category::put(
            Some(&made),
            category("wallet"),
            "Wallet apps",
            Some("Wallet work."),
            &person("sam"),
            noon(2026, 12, 18),
        )
        .unwrap();
        assert_eq!(
            titled.held,
            CategoryHeld {
                title: true,
                summary: false
            }
        );
        // The machine then asks for both: only the summary changes.
        let changed = Category::put(
            Some(&titled),
            category("wallet"),
            "Something else",
            Some("Everything about wallets."),
            &machine,
            noon(2026, 12, 19),
        )
        .unwrap();
        assert_eq!(changed.title, "Wallet apps");
        assert_eq!(
            changed.summary.as_deref(),
            Some("Everything about wallets.")
        );
        assert_eq!(changed.made_by, machine);

        // A person writes a summary: held too, and the machine changes
        // nothing from then on.
        let summed = Category::put(
            Some(&changed),
            category("wallet"),
            "Wallet apps",
            Some("The wallets people use."),
            &person("ana"),
            noon(2026, 12, 20),
        )
        .unwrap();
        assert_eq!(
            summed.held,
            CategoryHeld {
                title: true,
                summary: true
            }
        );
        let kept = Category::put(
            Some(&summed),
            category("wallet"),
            "Other",
            None,
            &machine,
            noon(2026, 12, 21),
        )
        .unwrap();
        assert_eq!(kept.title, "Wallet apps");
        assert_eq!(kept.summary.as_deref(), Some("The wallets people use."));

        // A new one a person makes: the title is held, the summary only
        // when they wrote one.
        let bare = Category::put(
            None,
            category("core"),
            "Core",
            None,
            &person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap();
        assert_eq!(
            bare.held,
            CategoryHeld {
                title: true,
                summary: false
            }
        );
        // A category stored before this was recorded holds nothing.
        let old: Category = serde_json::from_str(
            r#"{"name":"pqai","title":"PQAI","summary":null,"madeBy":{"kind":"import"},
                "createdAt":"2026-12-17T12:00:00Z","updatedAt":"2026-12-17T12:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(old.held, CategoryHeld::default());
    }

    #[test]
    fn should_refuse_a_category_the_register_does_not_have() {
        let pqai = Category::put(
            None,
            category("pqai"),
            "PQAI",
            None,
            &person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap();
        let known = [pqai];
        assert_eq!(category_problem(None, &known), None);
        assert_eq!(category_problem(Some(&category("pqai")), &known), None);
        assert_eq!(
            category_problem(Some(&category("core")), &known),
            Some(Problem::new("category", "There is no category named core."))
        );
    }

    #[test]
    fn should_describe_items_and_sources_in_words() {
        assert_eq!(issue(7100).describe(), "issue dashpay/platform#7100");
        assert_eq!(
            pull_request(6101).describe(),
            "pull request dashpay/platform#6101"
        );
        let decision = Item::Decision {
            decision: DecisionId::service(5),
        };
        assert_eq!(decision.describe(), "decision D-5");
        assert!(issue(1).in_one_epic_only());
        assert!(pull_request(1).in_one_epic_only());
        assert!(!decision.in_one_epic_only());
        assert_eq!(person("sam").describe(), "sam");
        assert_eq!(Source::Import.describe(), "the import from GitHub");
        assert_eq!(Source::Machine.describe(), "the automatic grouping");
        assert!(Source::person(login("sam")).is_person());
        assert!(!Source::Import.is_person() && !Source::Machine.is_person());
        assert_eq!(issue_ref(7005).to_string(), "dashpay/platform#7005");
        assert_eq!(
            IssueRef::parse("dashpay/platform#7005"),
            Some(issue_ref(7005))
        );
        for bad in [
            "dashpay/platform",
            "dashpay/platform#0",
            "#7",
            "not a repo#7",
            "",
        ] {
            assert_eq!(IssueRef::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn should_say_each_state_in_words() {
        let at = noon(2026, 12, 18);
        let labels: Vec<&str> = [
            EpicState::Open,
            EpicState::Done { at },
            EpicState::Dropped { at },
        ]
        .iter()
        .map(EpicState::label)
        .collect();
        assert_eq!(labels, ["Open", "Done", "Dropped"]);
        assert_eq!(EpicState::Dropped { at }.kind(), StateKind::Dropped);
    }

    #[test]
    fn should_find_the_epic_an_issue_anchors_and_the_one_an_item_is_in() {
        let mut first = imported(1, 7005);
        let second = imported(2, 7006);
        first.items.push(Join {
            item: issue(7100),
            by: person("sam"),
            at: noon(2026, 12, 17),
            seen: None,
        });
        first.items.push(Join {
            item: Item::Decision {
                decision: DecisionId::service(5),
            },
            by: person("sam"),
            at: noon(2026, 12, 17),
            seen: None,
        });
        let epics = [first, second];
        assert_eq!(
            anchored_to(&epics, &issue_ref(7006), None).map(|e| e.id.as_str()),
            Some("R-2")
        );
        // Repository names compare without regard to case.
        let shouted = IssueRef {
            repo: repo("DashPay/Platform"),
            number: 7006,
        };
        assert!(anchored_to(&epics, &shouted, None).is_some());
        assert!(anchored_to(&epics, &issue_ref(7006), Some(&id(2))).is_none());
        assert!(anchored_to(&epics, &issue_ref(7999), None).is_none());

        assert_eq!(
            holder_of(&epics, &issue(7100), &id(2)).map(|e| e.id.as_str()),
            Some("R-1")
        );
        assert!(holder_of(&epics, &issue(7100), &id(1)).is_none());
        // A decision may be in several epics, so it has no one holder.
        let decision = Item::Decision {
            decision: DecisionId::service(5),
        };
        assert!(holder_of(&epics, &decision, &id(2)).is_none());
    }
}
