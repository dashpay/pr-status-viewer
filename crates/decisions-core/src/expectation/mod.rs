//! Expectations: what one person expects of another person, or of a team,
//! by a date.
//!
//! "I expect post-quantum identity registration to be complete on iOS by 15
//! January." Whoever it is expected of answers: they agree, decline with a
//! reason, ask a follow-up, or counter with another date. Once agreed it is
//! a commitment with a date, and it ends as met or not met.
//!
//! An expectation can serve another one. Whoever agreed to deliver by the
//! 15th may expect something of a third person by the 6th; that is a
//! sub-expectation, and it names its parent. When an expectation is late or
//! was not met, [`Tree::trace`] follows those chains down to what slipped
//! first.
//!
//! - This module: the record ([`Expectation`]), who it is between
//!   ([`Party`], [`Team`]), what it is about ([`About`]), where it stands
//!   ([`State`], [`Standing`]) and how one is filed ([`NewExpectation`]).
//! - [`moves`]: every way an expectation changes, and who may make each
//!   move. Nothing changes one except [`Expectation::apply`].
//! - [`trace`]: the tree of sub-expectations, "at risk", and the trace.
//!
//! Unlike a decision, an expectation is never restricted to one computer:
//! it is always between two parties, so it lives only in the team's
//! service. And nothing here is graded. It is one person's statement to
//! another, and both answer for their own words.
//!
//! An agent may set one or make a move in its person's name. Each such
//! step says so, as does the record when an agent set it. [`crate::agent`]
//! holds what an agent's token may do and how many it may set in a day.

use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{DecisionId, ExpectationId, Login, Repo, TeamName, ThreadId};
use crate::limits::{
    EXPECTATION_DUE_SOON_DAYS, EXPECTATION_RESPONSE_DAYS, MAX_EXPECTATION_ABOUT,
    MAX_EXPECTATION_CHARS, MAX_EXPECTATION_TEXT_CHARS, MAX_NAME_CHARS, MAX_TEAM_MEMBERS,
};
use crate::validate::{Problem, Problems};

pub mod moves;
pub mod trace;
#[cfg(test)]
mod wire;

pub use moves::{Move, MoveContext, MoveError, MoveKind, Role};
pub use trace::{Explanation, Trace, TraceStep, Tree, Trouble};

/// One thing a person expects of another person or of a team, by a date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Expectation {
    /// `E-<number>`, given by the team's service.
    pub id: ExpectationId,
    /// What is expected, as one plain sentence, such as "Post-quantum
    /// identity registration is complete on iOS."
    pub what: String,
    /// Why, or what "complete" means here. May be empty.
    pub why: String,
    /// Who expects it.
    pub expected_by: Login,
    /// The agent that set it in that person's name, when one did. Absent
    /// when the person set it themselves, and on every expectation kept
    /// before agents could set one. The register fills it in from the
    /// call: nothing a caller sends can leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_by_agent: Option<SetByAgent>,
    /// Who it is expected of.
    pub expected_of: Party,
    /// The date in force: the one asked for until the two agree, then the
    /// one they agreed on. A whole day; the expectation is late once that
    /// day is over in UTC.
    pub due: NaiveDate,
    /// The date first asked for, kept so that a date which moved shows by
    /// how much.
    pub first_due: NaiveDate,
    /// The expectation this one serves, when it is a sub-expectation: one
    /// that whoever the parent is expected of needs from someone else.
    pub parent: Option<ExpectationId>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
    /// The roadmap epics, issues, pull requests and decisions it is about.
    #[serde(default)]
    pub about: Vec<About>,
    /// Where it stands between the two.
    pub state: State,
    /// Everything the two have said to each other about it, oldest first.
    /// The first step is always the proposal.
    pub exchange: Vec<Step>,
    /// Goes up by one with every move. A move names the version it was
    /// made against, so two moves cannot overwrite each other.
    pub version: u64,
    /// When it was filed.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// The agent that set an expectation, or made a move on one, in a person's
/// name. The person may not have seen the words before they were sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetByAgent {
    /// The name of the device whose token made the call, for people to read, such
    /// as "decide on Sam's Mac". `None` when the call came without one.
    pub computer: Option<String>,
    /// The T3 Code thread the agent ran in, when it said. The register
    /// takes the agent's word for it.
    pub thread: Option<ThreadId>,
}

impl SetByAgent {
    /// Who a step is from when an agent made it.
    pub fn through(by: &Login) -> String {
        format!("{by}, through an agent")
    }

    /// The mark in words, for whoever reads the expectation: "Set by an
    /// agent for sam".
    pub fn label(expected_by: &Login) -> String {
        format!("Set by an agent for {expected_by}")
    }

    /// Where it came from, after the mark: " on decide on Sam's Mac", or
    /// nothing without a computer.
    pub fn suffix(&self) -> String {
        match &self.computer {
            Some(computer) => format!(" on {computer}"),
            None => String::new(),
        }
    }
}

/// Who an expectation is of. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Party {
    /// One person.
    Person {
        /// Their GitHub login.
        login: Login,
    },
    /// A team. One person answers for it, so that an expectation always
    /// waits on someone with a name.
    Team {
        /// The team.
        team: TeamName,
        /// Who answers for the team: its lead when the expectation was
        /// filed.
        answers: Login,
    },
}

impl Party {
    /// The person who answers: the person themselves, or whoever answers
    /// for the team.
    pub fn answers(&self) -> &Login {
        match self {
            Party::Person { login } => login,
            Party::Team { answers, .. } => answers,
        }
    }

    /// The team, when it is expected of one.
    pub fn team(&self) -> Option<&TeamName> {
        match self {
            Party::Person { .. } => None,
            Party::Team { team, .. } => Some(team),
        }
    }

    /// The party in words: `berenice`, or `the mobile team (bruno)`.
    pub fn describe(&self) -> String {
        match self {
            Party::Person { login } => login.to_string(),
            Party::Team { team, answers } => format!("the {team} team ({answers})"),
        }
    }
}

/// A team in the register: a name to expect things of, and who answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    /// Its short name, such as `mobile`. Never changes.
    pub name: TeamName,
    /// Its name as people write it, such as "Mobile".
    pub title: String,
    /// Who answers for the team when something is expected of it.
    pub lead: Login,
    /// The other people on it. The lead need not be listed.
    #[serde(default)]
    pub members: Vec<Login>,
}

impl Team {
    /// True when `who` leads the team or is one of its members.
    pub fn has(&self, who: &Login) -> bool {
        &self.lead == who || self.members.contains(who)
    }

    /// Everything wrong with the team as it is written.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Problems::default();
        problems.text("title", "The team's title", &self.title, MAX_NAME_CHARS);
        problems.count("members", "members", self.members.len(), MAX_TEAM_MEMBERS);
        for (index, member) in self.members.iter().enumerate() {
            if self.members[..index].contains(member) {
                problems.add(
                    format!("members[{index}]"),
                    format!("{member} is listed twice."),
                );
            }
        }
        problems.into_vec()
    }
}

/// Something an expectation is about. In JSON it is an object tagged by
/// `kind`. Tasks stay on GitHub: an expectation points at them and never
/// copies them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum About {
    /// A roadmap epic (an issue that tracks a larger piece of work).
    Epic {
        /// The repository.
        repo: Repo,
        /// The epic's issue number.
        number: u64,
    },
    /// An issue.
    Issue {
        /// The repository.
        repo: Repo,
        /// The issue's number.
        number: u64,
    },
    /// A pull request.
    PullRequest {
        /// The repository.
        repo: Repo,
        /// The pull request's number.
        number: u64,
    },
    /// A decision in the team's register that the expectation depends on.
    Decision {
        /// That decision.
        decision: DecisionId,
    },
}

impl About {
    /// The thing in words, such as `epic dashpay/platform#7012` or
    /// `decision D-5`.
    pub fn describe(&self) -> String {
        match self {
            About::Epic { repo, number } => format!("epic {repo}#{number}"),
            About::Issue { repo, number } => format!("issue {repo}#{number}"),
            About::PullRequest { repo, number } => format!("pull request {repo}#{number}"),
            About::Decision { decision } => format!("decision {decision}"),
        }
    }

    /// Checks a list of these as it is filed, at `field`: at most `max`
    /// entries (`what` names them in the sentence), every number above
    /// zero, and nothing listed twice. An expectation's `about` and a
    /// question's `blocks` are held to the same checks.
    pub(crate) fn check_list(
        list: &[About],
        field: &str,
        what: &str,
        max: usize,
        problems: &mut Problems,
    ) {
        problems.count(field, what, list.len(), max);
        for (index, about) in list.iter().enumerate() {
            let number = match about {
                About::Epic { number, .. }
                | About::Issue { number, .. }
                | About::PullRequest { number, .. } => Some(*number),
                About::Decision { .. } => None,
            };
            if number == Some(0) {
                problems.add(
                    format!("{field}[{index}].number"),
                    "The number must be above zero.",
                );
            }
            if list[..index].contains(about) {
                problems.add(
                    format!("{field}[{index}]"),
                    format!("The {} is listed twice.", about.describe()),
                );
            }
        }
    }
}

/// Where an expectation stands between the two parties. In JSON it is an
/// object tagged by `state`, for example `{"state":"agreed"}` or
/// `{"state":"countered","due":"2027-01-20","agreed":false}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum State {
    /// Asked for, and waiting for whoever it is expected of to answer.
    Proposed,
    /// Whoever it is expected of asked a follow-up. It waits for whoever
    /// expects it to reply.
    Asked,
    /// Whoever it is expected of offered another date. It waits for
    /// whoever expects it to accept that date or keep the one in force.
    Countered {
        /// The date offered.
        due: NaiveDate,
        /// True when the two had already agreed and this asks to move the
        /// agreed date. Keeping the date then leaves the agreement as it
        /// was.
        agreed: bool,
    },
    /// Both agreed: it is a commitment for the date in force.
    Agreed,
    /// Whoever it is expected of says it is done. It waits for whoever
    /// expects it to confirm.
    Delivered,
    /// Confirmed as met. Final.
    Met {
        /// The day it was delivered, or the day it was confirmed when
        /// nobody reported it first.
        on: NaiveDate,
    },
    /// The date passed and whoever expects it closed it as not met. Final,
    /// though whoever it was expected of can still say why.
    NotMet,
    /// Whoever it is expected of disagreed. It stays so unless whoever
    /// expects it asks again with another date or withdraws it.
    Declined,
    /// Taken back by whoever expected it. Final.
    Withdrawn,
}

impl State {
    /// The state in words, as in "an expectation that is agreed".
    pub fn label(&self) -> &'static str {
        match self {
            State::Proposed => "waiting for an answer",
            State::Asked => "waiting for a reply to a follow-up",
            State::Countered { .. } => "waiting on another date that was offered",
            State::Agreed => "agreed",
            State::Delivered => "reported done",
            State::Met { .. } => "met",
            State::NotMet => "not met",
            State::Declined => "declined",
            State::Withdrawn => "withdrawn",
        }
    }
}

/// How an expectation is doing, worked out from its state, its date and
/// the day it is. Never stored.
// No doc comments on the variants: see `Level`. The meaning of each is in
// `Standing::label` and in the functions that return one.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    Unanswered,
    OnTrack,
    AtRisk,
    Late,
    Met,
    MetLate,
    NotMet,
    Declined,
    Withdrawn,
}

impl Standing {
    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Standing::Unanswered => "Not agreed yet",
            Standing::OnTrack => "On track",
            Standing::AtRisk => "At risk",
            Standing::Late => "Late",
            Standing::Met => "Met",
            Standing::MetLate => "Met late",
            Standing::NotMet => "Not met",
            Standing::Declined => "Declined",
            Standing::Withdrawn => "Withdrawn",
        }
    }
}

/// One thing either party said or did, kept in the exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// What was done.
    pub kind: StepKind,
    /// Who did it.
    pub by: Login,
    /// When it was done.
    pub at: DateTime<Utc>,
    /// The date the step names: the one proposed, agreed, offered or kept.
    pub due: Option<NaiveDate>,
    /// What they wrote: a reason, a follow-up, a reply or a note.
    pub note: Option<String>,
    /// What an explanation points at as the cause, when it names one.
    pub because: Option<Cause>,
    /// The agent that made this step in that person's name, when one did.
    /// Absent when the person made it themselves, and on every step kept
    /// before agents could make one. The register fills it in from the
    /// call: nothing a caller sends can leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_by_agent: Option<SetByAgent>,
}

/// What a step of the exchange was.
// No doc comments on the variants: see `Level`. Each is the record of the
// move of the same name in `moves::Move`; `Proposed` is also the filing.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Proposed,
    Agreed,
    Declined,
    Countered,
    Asked,
    Answered,
    Accepted,
    Held,
    Delivered,
    Confirmed,
    NotYet,
    Missed,
    Explained,
    Withdrawn,
}

/// What whoever an expectation was expected of names as the reason it is
/// late or was not met. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Cause {
    /// One of its sub-expectations.
    Expectation {
        /// That sub-expectation.
        expectation: ExpectationId,
    },
    /// A decision that was not answered in time, or was answered another
    /// way than the work assumed.
    Decision {
        /// That decision.
        decision: DecisionId,
    },
}

/// An expectation as it is filed: what the person who expects it knows,
/// and nothing a store gives (the id, who filed it, the state, the times).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewExpectation {
    /// What is expected, as one plain sentence.
    pub what: String,
    /// Why, or what "complete" means here. May be left out.
    #[serde(default)]
    pub why: String,
    /// Who it is expected of.
    pub expected_of: NewParty,
    /// The date asked for.
    pub due: NaiveDate,
    /// The expectation this one serves. Only whoever that one is expected
    /// of can add a sub-expectation to it.
    pub parent: Option<ExpectationId>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
    /// The roadmap epics, issues, pull requests and decisions it is about.
    #[serde(default)]
    pub about: Vec<About>,
}

/// Who a new expectation is of. In JSON it is an object tagged by `kind`.
/// For a team the store fills in who answers: the team's lead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NewParty {
    /// One person.
    Person {
        /// Their GitHub login.
        login: Login,
    },
    /// A team in the register.
    Team {
        /// The team's short name.
        team: TeamName,
    },
}

/// What a store looked up for a filing before it asks whether the filing
/// is good: the parent it names and the team it is of, when it names one
/// and the store has it.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilingContext<'a> {
    /// The expectation the filing names as its parent, when the store has
    /// it.
    pub parent: Option<&'a Expectation>,
    /// The team the filing is of, when the store has it.
    pub team: Option<&'a Team>,
}

impl NewExpectation {
    /// Everything wrong with the filing, not only the first thing: it must
    /// say what is expected in one line, be of someone other than `by`,
    /// name a team the register has, carry a date that has not passed, and
    /// name as parent only an open expectation that is expected of `by`.
    pub fn problems(
        &self,
        by: &Login,
        context: &FilingContext<'_>,
        now: DateTime<Utc>,
    ) -> Vec<Problem> {
        let mut problems = Problems::default();

        let what = self.what.trim();
        if what.is_empty() {
            problems.add("what", "What is expected is empty.");
        } else {
            if what.contains('\n') {
                problems.add("what", "What is expected must be one line.");
            }
            problems.at_most("what", "What is expected", what, MAX_EXPECTATION_CHARS);
        }
        problems.at_most("why", "The context", &self.why, MAX_EXPECTATION_TEXT_CHARS);

        match (&self.expected_of, context.team) {
            (NewParty::Person { login }, _) if login == by => {
                problems.add(
                    "expectedOf",
                    "An expectation is of someone else. Name another person or a team.",
                );
            }
            (NewParty::Person { .. }, _) => {}
            (NewParty::Team { team }, Some(found)) if &found.name == team => {
                if &found.lead == by {
                    problems.add(
                        "expectedOf",
                        format!(
                            "You answer for the {team} team yourself. Name the person you \
                             expect it of."
                        ),
                    );
                }
            }
            (NewParty::Team { team }, _) => {
                problems.add("expectedOf", format!("There is no team named {team}."));
            }
        }

        if self.due < now.date_naive() {
            problems.add("due", "The date has already passed.");
        }

        if let Some(parent) = &self.parent {
            match context.parent.filter(|found| &found.id == parent) {
                None => problems.add("parent", format!("There is no expectation {parent}.")),
                Some(found) if !found.is_open() => problems.add(
                    "parent",
                    format!(
                        "{parent} is {} and takes no sub-expectation.",
                        found.state.label()
                    ),
                ),
                Some(found) if found.expected_of.answers() != by => problems.add(
                    "parent",
                    format!(
                        "Only {}, whom {parent} is expected of, can add a sub-expectation to it.",
                        found.expected_of.answers()
                    ),
                ),
                Some(_) => {}
            }
        }

        About::check_list(
            &self.about,
            "about",
            "things it is about",
            MAX_EXPECTATION_ABOUT,
            &mut problems,
        );

        problems.into_vec()
    }
}

impl Expectation {
    /// Makes the stored expectation from a filing by `by`.
    ///
    /// It starts as proposed at version 1, with the proposal as the first
    /// step of its exchange. An expectation of a team is addressed to the
    /// team's lead. Every problem with the filing is returned, not only
    /// the first.
    pub fn from_filing(
        filing: NewExpectation,
        id: ExpectationId,
        by: Login,
        context: &FilingContext<'_>,
        now: DateTime<Utc>,
    ) -> Result<Expectation, Vec<Problem>> {
        let problems = filing.problems(&by, context, now);
        if !problems.is_empty() {
            return Err(problems);
        }
        let expected_of = match (filing.expected_of, context.team) {
            (NewParty::Person { login }, _) => Party::Person { login },
            (NewParty::Team { team }, Some(found)) => Party::Team {
                team,
                answers: found.lead.clone(),
            },
            // `problems` has already refused a team the store does not have.
            (NewParty::Team { team }, None) => {
                return Err(vec![Problem::new(
                    "expectedOf",
                    format!("There is no team named {team}."),
                )]);
            }
        };
        Ok(Expectation {
            id,
            what: filing.what.trim().to_owned(),
            why: filing.why.trim().to_owned(),
            expected_by: by.clone(),
            set_by_agent: None,
            expected_of,
            due: filing.due,
            first_due: filing.due,
            parent: filing.parent,
            project: filing.project,
            about: filing.about,
            state: State::Proposed,
            exchange: vec![Step {
                kind: StepKind::Proposed,
                by,
                at: now,
                due: Some(filing.due),
                note: None,
                because: None,
                set_by_agent: None,
            }],
            version: 1,
            created_at: now,
            updated_at: now,
        })
    }

    /// The first step of an expectation an agent set can lack a mark of
    /// its own in older records. The record's mark stands for it.
    pub fn agent_at(&self, at: usize) -> Option<&SetByAgent> {
        let step = self.exchange.get(at)?;
        step.set_by_agent.as_ref().or_else(|| {
            if at == 0 {
                self.set_by_agent.as_ref()
            } else {
                None
            }
        })
    }

    /// Makes the stored expectation from a filing an agent sent in `by`'s
    /// name. It is [`Expectation::from_filing`] in every way, and carries
    /// the mark of the agent that set it.
    pub fn from_filing_by_agent(
        filing: NewExpectation,
        id: ExpectationId,
        by: Login,
        agent: SetByAgent,
        context: &FilingContext<'_>,
        now: DateTime<Utc>,
    ) -> Result<Expectation, Vec<Problem>> {
        let mut made = Self::from_filing(filing, id, by, context, now)?;
        made.exchange[0].set_by_agent = Some(agent.clone());
        made.set_by_agent = Some(agent);
        Ok(made)
    }

    /// True while the expectation is still between the two: asked for,
    /// being answered, agreed or reported done. A declined one is not
    /// open, though whoever expects it can ask again.
    pub fn is_open(&self) -> bool {
        matches!(
            self.state,
            State::Proposed
                | State::Asked
                | State::Countered { .. }
                | State::Agreed
                | State::Delivered
        )
    }

    /// When it stopped being open: the last step that declined, confirmed,
    /// missed or withdrew it. A later "say why" leaves this as it was.
    /// `None` while it is open.
    pub fn closed_at(&self) -> Option<DateTime<Utc>> {
        if self.is_open() {
            return None;
        }
        let closing = self.exchange.iter().rev().find(|step| {
            matches!(
                step.kind,
                StepKind::Declined | StepKind::Confirmed | StepKind::Missed | StepKind::Withdrawn
            )
        });
        Some(closing.map_or(self.updated_at, |step| step.at))
    }

    /// True once the two have agreed on it, whatever happened after.
    pub fn is_commitment(&self) -> bool {
        matches!(
            self.state,
            State::Agreed
                | State::Delivered
                | State::Countered { agreed: true, .. }
                | State::Met { .. }
                | State::NotMet
        )
    }

    /// True when `other` is a sub-expectation of this one.
    pub fn is_parent_of(&self, other: &Expectation) -> bool {
        other.parent.as_ref() == Some(&self.id)
    }

    /// Whose answer it waits on, when it waits on one: whoever it is
    /// expected of while it is proposed, whoever expects it after a
    /// follow-up, another date or a report that it is done. An agreed
    /// expectation waits on nobody's answer, only on the work.
    pub fn waits_on(&self) -> Option<&Login> {
        match self.state {
            State::Proposed => Some(self.expected_of.answers()),
            State::Asked | State::Countered { .. } | State::Delivered => Some(&self.expected_by),
            State::Agreed
            | State::Met { .. }
            | State::NotMet
            | State::Declined
            | State::Withdrawn => None,
        }
    }

    /// Since when it has waited on [`Expectation::waits_on`]: the time of
    /// the last step.
    pub fn waiting_since(&self) -> DateTime<Utc> {
        self.exchange.last().map_or(self.created_at, |step| step.at)
    }

    /// True when it waits on someone's answer and has for longer than
    /// [`EXPECTATION_RESPONSE_DAYS`].
    pub fn response_overdue(&self, now: DateTime<Utc>) -> bool {
        self.waits_on().is_some()
            && (now - self.waiting_since()).num_days() >= EXPECTATION_RESPONSE_DAYS
    }

    /// True when `who` should see it at the very top of what needs them,
    /// above every decision: it waits on their answer, or they agreed to
    /// it and it is late or due within [`EXPECTATION_DUE_SOON_DAYS`].
    /// Someone else's plan waits on an expectation, which is why it comes
    /// first.
    pub fn is_critical_for(&self, who: &Login, now: DateTime<Utc>) -> bool {
        if self.waits_on() == Some(who) {
            return true;
        }
        let today = now.date_naive();
        self.expected_of.answers() == who
            && matches!(
                self.state,
                State::Agreed | State::Countered { agreed: true, .. }
            )
            && (self.due - today).num_days() <= EXPECTATION_DUE_SOON_DAYS
    }

    /// The day it was last reported done, when it was.
    pub fn delivered_on(&self) -> Option<NaiveDate> {
        self.exchange
            .iter()
            .rev()
            .find(|step| step.kind == StepKind::Delivered)
            .map(|step| step.at.date_naive())
    }

    /// How it is doing on `today`, by itself: its sub-expectations are not
    /// looked at, so this never answers "at risk". [`Tree::standing`]
    /// does.
    pub fn standing(&self, today: NaiveDate) -> Standing {
        match &self.state {
            State::Proposed | State::Asked | State::Countered { agreed: false, .. } => {
                Standing::Unanswered
            }
            State::Agreed | State::Countered { agreed: true, .. } => {
                if today > self.due {
                    Standing::Late
                } else {
                    Standing::OnTrack
                }
            }
            // Reported done: what counts is the day of the report.
            State::Delivered => {
                if self.delivered_on().unwrap_or(today) > self.due {
                    Standing::Late
                } else {
                    Standing::OnTrack
                }
            }
            State::Met { on } if *on > self.due => Standing::MetLate,
            State::Met { .. } => Standing::Met,
            State::NotMet => Standing::NotMet,
            State::Declined => Standing::Declined,
            State::Withdrawn => Standing::Withdrawn,
        }
    }

    /// By how many days it is, or was, late on `today`. `None` when it is
    /// not late: a commitment still within its date, one met in time, or
    /// one never agreed.
    pub fn days_late(&self, today: NaiveDate) -> Option<i64> {
        let end = match self.standing(today) {
            Standing::Late => match self.state {
                State::Delivered => self.delivered_on().unwrap_or(today),
                _ => today,
            },
            Standing::MetLate => match self.state {
                State::Met { on } => on,
                _ => today,
            },
            // Not met: it ran from its date to the day it was closed.
            Standing::NotMet => self
                .exchange
                .iter()
                .rev()
                .find(|step| step.kind == StepKind::Missed)
                .map_or(today, |step| step.at.date_naive()),
            _ => return None,
        };
        Some((end - self.due).num_days().max(0))
    }

    /// What whoever it is expected of has said about why it is late or was
    /// not met, oldest first.
    pub fn explanations(&self) -> impl Iterator<Item = &Step> {
        self.exchange
            .iter()
            .filter(|step| step.kind == StepKind::Explained)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, NaiveDate, TimeZone, Utc};

    use super::*;
    use crate::testing::login;

    pub(crate) fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    /// Noon UTC on that day.
    pub(crate) fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
    }

    pub(crate) fn id(number: u64) -> ExpectationId {
        ExpectationId::numbered(number)
    }

    pub(crate) fn team(name: &str, lead: &str) -> Team {
        Team {
            name: TeamName::parse(name).unwrap(),
            title: name.to_owned(),
            lead: login(lead),
            members: Vec::new(),
        }
    }

    pub(crate) fn filing(of: &str, due: NaiveDate) -> NewExpectation {
        NewExpectation {
            what: "Post-quantum identity registration is complete on iOS.".to_owned(),
            why: String::new(),
            expected_of: NewParty::Person { login: login(of) },
            due,
            parent: None,
            project: None,
            about: Vec::new(),
        }
    }

    /// `E-<number>`, expected by `by` of the person `of`, filed at noon on
    /// 2026-12-17 for `due`.
    pub(crate) fn expectation(number: u64, by: &str, of: &str, due: NaiveDate) -> Expectation {
        Expectation::from_filing(
            filing(of, due),
            id(number),
            login(by),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    /// A sub-expectation of `parent`, filed by whoever `parent` is
    /// expected of.
    pub(crate) fn sub(parent: &Expectation, number: u64, of: &str, due: NaiveDate) -> Expectation {
        let mut filing = filing(of, due);
        filing.parent = Some(parent.id.clone());
        Expectation::from_filing(
            filing,
            id(number),
            parent.expected_of.answers().clone(),
            &FilingContext {
                parent: Some(parent),
                team: None,
            },
            noon(2026, 12, 18),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::{day, expectation, filing, id, noon, sub, team};
    use super::*;
    use crate::testing::{login, repo};

    fn fields(problems: &[Problem]) -> Vec<&str> {
        problems.iter().map(|p| p.field.as_str()).collect()
    }

    #[test]
    fn should_start_proposed_with_the_proposal_as_its_first_step() {
        let made = expectation(1, "sam", "bruno", day(2027, 1, 15));
        assert_eq!(made.state, State::Proposed);
        assert_eq!(made.version, 1);
        assert_eq!(made.due, day(2027, 1, 15));
        assert_eq!(made.first_due, day(2027, 1, 15));
        assert_eq!(made.exchange.len(), 1);
        assert_eq!(made.exchange[0].kind, StepKind::Proposed);
        assert_eq!(made.exchange[0].by, login("sam"));
        assert_eq!(made.exchange[0].due, Some(day(2027, 1, 15)));
        assert_eq!(made.waits_on(), Some(&login("bruno")));
        assert!(made.is_open());
        assert!(!made.is_commitment());
    }

    #[test]
    fn should_carry_the_mark_of_the_agent_that_set_it_and_none_otherwise() {
        let by_sam = expectation(1, "sam", "bruno", day(2027, 1, 15));
        assert_eq!(by_sam.set_by_agent, None);
        // One a person set is written as it always was.
        assert!(
            !serde_json::to_string(&by_sam)
                .unwrap()
                .contains("setByAgent")
        );

        let agent = SetByAgent {
            computer: Some("decide on Sam's Mac".to_owned()),
            thread: Some(ThreadId::parse("thread-7").unwrap()),
        };
        let by_agent = Expectation::from_filing_by_agent(
            filing("bruno", day(2027, 1, 15)),
            id(2),
            login("sam"),
            agent.clone(),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap();
        // The same expectation in every other way: it is sam's, and it
        // waits on bruno.
        assert_eq!(by_agent.expected_by, login("sam"));
        assert_eq!(by_agent.exchange[0].by, login("sam"));
        assert_eq!(by_agent.exchange[0].set_by_agent, Some(agent.clone()));
        assert_eq!(by_agent.state, State::Proposed);
        assert_eq!(by_agent.waits_on(), Some(&login("bruno")));
        assert_eq!(by_agent.set_by_agent, Some(agent.clone()));
        assert_eq!(
            SetByAgent::label(&by_agent.expected_by),
            "Set by an agent for sam"
        );
        assert_eq!(agent.suffix(), " on decide on Sam's Mac");
        assert_eq!(
            SetByAgent {
                computer: None,
                thread: None
            }
            .suffix(),
            ""
        );

        let json = serde_json::to_value(&by_agent).unwrap();
        assert_eq!(json["setByAgent"]["computer"], "decide on Sam's Mac");
        assert_eq!(json["setByAgent"]["thread"], "thread-7");
        let read: Expectation = serde_json::from_value(json).unwrap();
        assert_eq!(read, by_agent);

        // A filing an agent could not have made as a person is refused the
        // same way.
        assert!(
            Expectation::from_filing_by_agent(
                filing("sam", day(2027, 1, 15)),
                id(3),
                login("sam"),
                agent,
                &FilingContext::default(),
                noon(2026, 12, 17),
            )
            .is_err()
        );
    }

    #[test]
    fn should_read_the_agent_behind_a_first_step_kept_without_a_mark() {
        let mut old = expectation(1, "sam", "bruno", day(2027, 1, 15));
        old.set_by_agent = Some(SetByAgent {
            computer: None,
            thread: None,
        });
        let wire = serde_json::to_value(&old).unwrap();
        assert!(wire["exchange"][0].get("setByAgent").is_none());
        let read: Expectation = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read.exchange[0].set_by_agent, None);
        assert_eq!(serde_json::to_value(&read).unwrap(), wire);
        assert_eq!(read.agent_at(0), old.set_by_agent.as_ref());
        assert_eq!(read.agent_at(1), None);
    }

    #[test]
    fn should_address_a_team_expectation_to_its_lead() {
        let mobile = team("mobile", "bruno");
        let mut of_team = filing("bruno", day(2027, 1, 15));
        of_team.expected_of = NewParty::Team {
            team: mobile.name.clone(),
        };
        let context = FilingContext {
            parent: None,
            team: Some(&mobile),
        };
        let made =
            Expectation::from_filing(of_team, id(1), login("sam"), &context, noon(2026, 12, 17))
                .unwrap();
        assert_eq!(made.expected_of.answers(), &login("bruno"));
        assert_eq!(made.expected_of.team(), Some(&mobile.name));
        assert_eq!(made.expected_of.describe(), "the mobile team (bruno)");
        assert_eq!(made.waits_on(), Some(&login("bruno")));
    }

    #[test]
    fn should_refuse_a_filing_and_name_every_problem() {
        let mut bad = filing("sam", day(2026, 12, 1));
        bad.what = "  ".to_owned();
        bad.parent = Some(id(9));
        bad.about = vec![
            About::Epic {
                repo: repo("dashpay/platform"),
                number: 0,
            },
            About::Issue {
                repo: repo("dashpay/platform"),
                number: 7041,
            },
            About::Issue {
                repo: repo("DashPay/Platform"),
                number: 7041,
            },
        ];
        let problems = bad.problems(&login("Sam"), &FilingContext::default(), noon(2026, 12, 17));
        assert_eq!(
            fields(&problems),
            [
                "what",
                "expectedOf",
                "due",
                "parent",
                "about[0].number",
                "about[2]"
            ]
        );
    }

    #[test]
    fn should_refuse_a_team_the_register_does_not_have_and_one_the_filer_leads() {
        let mobile = team("mobile", "bruno");
        let mut of_team = filing("bruno", day(2027, 1, 15));
        of_team.expected_of = NewParty::Team {
            team: TeamName::parse("core").unwrap(),
        };
        let with_mobile = FilingContext {
            parent: None,
            team: Some(&mobile),
        };
        let now = noon(2026, 12, 17);
        // The store handed in another team than the one named.
        assert_eq!(
            of_team.problems(&login("sam"), &with_mobile, now)[0].message,
            "There is no team named core."
        );
        of_team.expected_of = NewParty::Team {
            team: mobile.name.clone(),
        };
        assert!(
            of_team
                .problems(&login("sam"), &with_mobile, now)
                .is_empty()
        );
        assert_eq!(
            fields(&of_team.problems(&login("bruno"), &with_mobile, now)),
            ["expectedOf"]
        );
    }

    #[test]
    fn should_accept_a_date_of_today_and_refuse_yesterday() {
        let now = noon(2026, 12, 17);
        let context = FilingContext::default();
        assert!(
            filing("bruno", day(2026, 12, 17))
                .problems(&login("sam"), &context, now)
                .is_empty()
        );
        assert_eq!(
            fields(&filing("bruno", day(2026, 12, 16)).problems(&login("sam"), &context, now)),
            ["due"]
        );
    }

    #[test]
    fn should_let_only_whoever_it_is_expected_of_add_a_sub_expectation() {
        let parent = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let child = sub(&parent, 2, "berenice", day(2027, 1, 6));
        assert_eq!(child.parent, Some(id(1)));
        assert_eq!(child.expected_by, login("bruno"));
        assert!(parent.is_parent_of(&child));
        assert!(!child.is_parent_of(&parent));

        let mut by_sam = filing("berenice", day(2027, 1, 6));
        by_sam.parent = Some(id(1));
        let context = FilingContext {
            parent: Some(&parent),
            team: None,
        };
        let problems = by_sam.problems(&login("sam"), &context, noon(2026, 12, 18));
        assert_eq!(
            problems[0].message,
            "Only bruno, whom E-1 is expected of, can add a sub-expectation to it."
        );
    }

    #[test]
    fn should_refuse_a_sub_expectation_of_a_closed_parent() {
        let mut parent = expectation(1, "sam", "bruno", day(2027, 1, 15));
        parent.state = State::Withdrawn;
        let mut under = filing("berenice", day(2027, 1, 6));
        under.parent = Some(id(1));
        let context = FilingContext {
            parent: Some(&parent),
            team: None,
        };
        assert_eq!(
            under.problems(&login("bruno"), &context, noon(2026, 12, 18))[0].message,
            "E-1 is withdrawn and takes no sub-expectation."
        );
    }

    #[test]
    fn should_say_how_it_stands_by_its_date() {
        let mut made = expectation(1, "sam", "bruno", day(2027, 1, 15));
        assert_eq!(made.standing(day(2027, 2, 1)), Standing::Unanswered);
        assert_eq!(made.days_late(day(2027, 2, 1)), None);
        made.state = State::Agreed;
        assert_eq!(made.standing(day(2027, 1, 15)), Standing::OnTrack);
        assert_eq!(made.standing(day(2027, 1, 16)), Standing::Late);
        assert_eq!(made.days_late(day(2027, 1, 19)), Some(4));
        made.state = State::Met {
            on: day(2027, 1, 15),
        };
        assert_eq!(made.standing(day(2027, 3, 1)), Standing::Met);
        made.state = State::Met {
            on: day(2027, 1, 18),
        };
        assert_eq!(made.standing(day(2027, 3, 1)), Standing::MetLate);
        assert_eq!(made.days_late(day(2027, 3, 1)), Some(3));
    }

    #[test]
    fn should_put_an_expectation_first_for_whoever_it_waits_on() {
        let mut made = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let filed = noon(2026, 12, 17);
        assert!(made.is_critical_for(&login("bruno"), filed));
        assert!(!made.is_critical_for(&login("sam"), filed));
        assert!(!made.response_overdue(noon(2026, 12, 18)));
        assert!(made.response_overdue(noon(2026, 12, 19)));

        // Agreed: it waits on no answer, and comes first again for whoever
        // agreed once the date is three days off.
        made.state = State::Agreed;
        assert_eq!(made.waits_on(), None);
        assert!(!made.response_overdue(noon(2027, 1, 1)));
        assert!(!made.is_critical_for(&login("bruno"), noon(2027, 1, 11)));
        assert!(made.is_critical_for(&login("bruno"), noon(2027, 1, 12)));
        assert!(made.is_critical_for(&login("bruno"), noon(2027, 1, 20)));
        assert!(!made.is_critical_for(&login("sam"), noon(2027, 1, 20)));
    }

    #[test]
    fn should_describe_what_it_is_about() {
        assert_eq!(
            About::Epic {
                repo: repo("dashpay/platform"),
                number: 7012
            }
            .describe(),
            "epic dashpay/platform#7012"
        );
        assert_eq!(
            About::Decision {
                decision: DecisionId::service(5)
            }
            .describe(),
            "decision D-5"
        );
    }

    #[test]
    fn should_find_what_is_wrong_with_a_team() {
        let mut mobile = team("mobile", "bruno");
        assert!(mobile.problems().is_empty());
        assert!(mobile.has(&login("Bruno")));
        assert!(!mobile.has(&login("berenice")));
        mobile.title = String::new();
        mobile.members = vec![login("berenice"), login("BERENICE")];
        assert_eq!(fields(&mobile.problems()), ["title", "members[1]"]);
        assert!(mobile.has(&login("berenice")));
    }
}
