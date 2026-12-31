//! Grading: what a grader returns about a decision, how it is kept, and the
//! rules around it (the letter, the effort, staleness, and what the grader
//! is allowed to see).
//!
//! [`GradingReport`] is what the grading agent itself returns, and
//! `schemas/grading.schema.json` is generated from it. Its doc comments are
//! the agent's instructions, so they are written to the agent. It holds
//! nothing the agent cannot know: no ids of its own, no times. Every field
//! is required and no object takes unknown fields, so the tools that hold a
//! model to a schema can enforce it.

use std::borrow::Cow;
use std::fmt;

use chrono::{DateTime, Utc};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::decision::{Decision, DecisionOption, Level, OptionEffort, OptionSource, Pick, ReadAt};
use crate::ids::{CommitSha, DecisionId, Login, OptionId, Repo, ThreadId};
use crate::importance::Register;
use crate::limits::{
    MAX_FACT_LINKS, MAX_OPTIONS, MAX_REASON_CHARS, MAX_REPORT_ITEM_CHARS, MAX_REPORT_ITEMS,
    MAX_URL_CHARS,
};
use crate::link::{Link, LinkTarget};
use crate::outcome::Answer;
use crate::status::StatusKind;
use crate::validate::{Problem, Problems, option_problems, points};

/// One score: a whole number from 0 to 10. A value outside that range is
/// refused when JSON is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Score(u8);

/// A score outside 0 to 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a score is a whole number from 0 to 10, not {0}")]
pub struct ScoreError(pub u8);

impl Score {
    /// The highest score.
    pub const MAX: u8 = 10;

    /// A score, or an error when `value` is above 10.
    pub fn new(value: u8) -> Result<Self, ScoreError> {
        if value <= Self::MAX {
            Ok(Self(value))
        } else {
            Err(ScoreError(value))
        }
    }

    /// The number, 0 to 10.
    pub fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for Score {
    type Error = ScoreError;

    fn try_from(value: u8) -> Result<Self, ScoreError> {
        Self::new(value)
    }
}

impl From<Score> for u8 {
    fn from(score: Score) -> u8 {
        score.0
    }
}

impl JsonSchema for Score {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Score".into()
    }

    fn schema_id() -> Cow<'static, str> {
        "decisions_core::grading::Score".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "minimum": 0,
            "maximum": 10,
        })
    }
}

/// The seven scores of one option. Each is a whole number from 0 to 10,
/// and in every one of them 10 is the good end.
///
/// They do not count the same. `fit` and `longTerm` count the most.
/// `safety` and `rules` count a little less. `undo`, `effort` and `speed`
/// count far less: give them honestly, they are shown to the decider, but
/// an option that is quick, cheap and easy to undo is not a better option
/// for that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scores {
    /// Fit to the goal: how well the option does what the question is
    /// really after. A whole number from 0 to 10; 10 is a complete fit.
    pub fit: Score,
    /// Long term value: what the option is worth to the project in a year
    /// and later, once the work is done and the blocked work has long been
    /// freed. A whole number from 0 to 10; 10 is the result the project
    /// would still choose then and 0 leaves a lasting cost.
    // A grading made before this score existed has none, so it is read as
    // absent; the schema a grader is held to still requires it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Score")]
    pub long_term: Option<Score>,
    /// Risk to consensus and security. A whole number from 0 to 10; 10 is
    /// the safest (no risk you can find) and 0 the most dangerous.
    pub safety: Score,
    /// How easily it is undone later. A whole number from 0 to 10; 10 is
    /// undone at no cost and 0 cannot be undone at all.
    pub undo: Score,
    /// The work it takes. A whole number from 0 to 10; 10 is the least
    /// effort (nothing to do) and 0 the most.
    pub effort: Score,
    /// How fast it frees the blocked work. A whole number from 0 to 10; 10
    /// frees it at once and 0 leaves it blocked.
    pub speed: Score,
    /// Agreement with the project's rules: its CLAUDE.md, its coding
    /// conventions and earlier decisions. A whole number from 0 to 10; 10
    /// agrees with all of them and 0 breaks a rule outright.
    pub rules: Score,
}

/// How much a score counts towards the letter.
///
/// What an option is worth counts in full. What it risks counts a little
/// less. What it costs to take and to take back counts far less: those
/// scores are still given and shown, but they hardly move the letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weight {
    /// `undo`, `effort` and `speed`: a quarter of the full weight.
    Least,
    /// `safety` and `rules`: three quarters of the full weight.
    Less,
    /// `fit` and `longTerm`: the full weight.
    Most,
}

impl Weight {
    /// The weight as a number: 4, 3 or 1.
    pub fn get(self) -> u16 {
        match self {
            Weight::Most => 4,
            Weight::Less => 3,
            Weight::Least => 1,
        }
    }
}

impl Scores {
    /// The seven scores with their weights, the heaviest first. `None`
    /// for a grading made before the long term value existed: it has six
    /// scores and keeps the rule it was graded under (see
    /// [`Scores::letter`]).
    pub fn weighted(&self) -> Option<[(Score, Weight); 7]> {
        Some([
            (self.fit, Weight::Most),
            (self.long_term?, Weight::Most),
            (self.safety, Weight::Less),
            (self.rules, Weight::Less),
            (self.undo, Weight::Least),
            (self.effort, Weight::Least),
            (self.speed, Weight::Least),
        ])
    }

    /// The seven scores added up, each times its weight: 0 to 170, since
    /// the weights add up to [`Scores::WEIGHTS`]. `None` without a long
    /// term value.
    pub fn weighted_total(&self) -> Option<u16> {
        Some(
            self.weighted()?
                .into_iter()
                .map(|(score, weight)| u16::from(score.get()) * weight.get())
                .sum(),
        )
    }

    /// The weights of the seven scores added up: two of 4, two of 3 and
    /// three of 1.
    pub const WEIGHTS: u16 = 17;

    /// The letter for these scores. This is the one rule that makes it, and
    /// the letter is never stored, so it cannot disagree with the scores.
    ///
    /// Take the mean of the seven scores, each counted by its [`Weight`]:
    /// `fit` and `longTerm` four times, `safety` and `rules` three times,
    /// `undo`, `effort` and `speed` once. A mean of 8.5 or more is A, 7.0
    /// or more is B, 5.5 or more is C, 4.0 or more is D, and anything
    /// lower is F. Then the cap for risk: an option whose safety score or
    /// rules score is 5 or lower can be no better than C, and one whose
    /// safety score or rules score is 3 or lower can be no better than D,
    /// whatever its other scores.
    ///
    /// A grading made before the long term value existed keeps the letter
    /// it was shown with: the plain mean of its six scores against the
    /// same four marks, and the same cap. Its grader chose under that
    /// rule, so its letters do not move until someone asks for a new
    /// grading.
    pub fn letter(&self) -> Letter {
        // (total, how many tens a full score is): the mean is their ratio.
        let (total, weights) = match self.weighted_total() {
            Some(total) => (total, Self::WEIGHTS),
            None => (
                [
                    self.fit,
                    self.safety,
                    self.undo,
                    self.effort,
                    self.speed,
                    self.rules,
                ]
                .into_iter()
                .map(|score| u16::from(score.get()))
                .sum(),
                6,
            ),
        };
        // The mean against 8.5, 7.0, 5.5 and 4.0, in tenths, without
        // dividing.
        let at_least = |tenths: u16| total * 10 >= tenths * weights;
        let by_mean = if at_least(85) {
            Letter::A
        } else if at_least(70) {
            Letter::B
        } else if at_least(55) {
            Letter::C
        } else if at_least(40) {
            Letter::D
        } else {
            Letter::F
        };
        let cap = match self.safety.get().min(self.rules.get()) {
            0..=3 => Letter::D,
            4..=5 => Letter::C,
            _ => Letter::A,
        };
        by_mean.max(cap)
    }
}

/// A grade from A (best) to F (worst). There is no E. Worked out from the
/// scores by [`Scores::letter`]; never sent or stored by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Letter {
    /// The best grade.
    A,
    /// Good.
    B,
    /// Middling.
    C,
    /// Poor.
    D,
    /// The worst grade.
    F,
}

impl Letter {
    /// The letter as text.
    pub fn as_str(self) -> &'static str {
        match self {
            Letter::A => "A",
            Letter::B => "B",
            Letter::C => "C",
            Letter::D => "D",
            Letter::F => "F",
        }
    }
}

impl fmt::Display for Letter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Your grade of one option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionGrade {
    /// The id of the option this grades: one of the decision's options, or
    /// one you added in `addedOptions`.
    pub option: OptionId,
    /// The seven scores. A letter from A to F is worked out from them
    /// later; do not give one yourself.
    pub scores: Scores,
    /// Reasons for this option, each one plain sentence. At least one.
    /// Write your own after checking the code; do not copy the author's.
    pub pros: Vec<String>,
    /// Reasons against this option, each one plain sentence. At least one.
    pub cons: Vec<String>,
}

impl OptionGrade {
    /// The letter for this grade's scores (see [`Scores::letter`]).
    pub fn letter(&self) -> Letter {
        self.scores.letter()
    }
}

/// An option you add because the author missed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedOption {
    /// A short id that no existing option uses, such as the next free
    /// letter. 1 to 12 letters, digits, `_` or `-`.
    pub id: OptionId,
    /// A few words naming the option.
    pub title: String,
    /// What choosing it means, in plain words for someone who has not read
    /// the code.
    pub what_it_means: String,
    /// What happens next if it is chosen.
    pub what_happens_next: String,
    /// How much work it is: `none` (nothing to do), `small` (hours),
    /// `medium` (days) or `large` (weeks or more).
    pub effort: OptionEffort,
    /// Whether choosing it can be undone later.
    pub can_be_undone: bool,
}

impl ProposedOption {
    /// The option as it goes onto the decision, marked as the grader's. Its
    /// pros and cons stay in the grade.
    pub fn into_option(self) -> DecisionOption {
        DecisionOption {
            id: self.id,
            title: self.title,
            what_it_means: self.what_it_means,
            pros: Vec::new(),
            cons: Vec::new(),
            what_happens_next: self.what_happens_next,
            effort: self.effort,
            can_be_undone: self.can_be_undone,
            source: OptionSource::Grader,
        }
    }
}

/// A stated fact that you checked and found true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerifiedFact {
    /// The fact, as one plain sentence.
    pub fact: String,
    /// Where you saw it: links to the code at the commit you read (a file
    /// and line on GitHub), or to the pull request or issue. At least one.
    pub links: Vec<String>,
}

/// A linked decision that your pick would not agree with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickConflict {
    /// The id of the linked decision, such as `D-12`.
    pub decision: DecisionId,
    /// What does not agree, and which of the two would have to change.
    pub explanation: String,
}

/// How sure you are of your pick: `low`, `medium` or `high`.
// No doc comments on the variants: see `crate::decision::Level`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// The graded record of one decision. This is all you return.
///
/// You are given a decision: its question, its options, what it blocks, and
/// the commits to read the code at. Check each stated fact in the code at
/// those commits, grade every option, and choose one. You were not told
/// which option the author prefers; do not try to find out. Your work is
/// read-only: no pushes, pull requests, comments or messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GradingReport {
    /// One grade for every option: each option of the decision, and each
    /// option you add in `addedOptions`. No option twice, none left out.
    pub grades: Vec<OptionGrade>,
    /// Options the author missed, if any. Always consider "do nothing" and
    /// "decide later"; add them if they are real choices and not listed.
    /// Empty when the list was complete.
    pub added_options: Vec<ProposedOption>,
    /// The option you would choose and why. It must be one you graded.
    /// Choose for the long run: what fits the goal and is worth the most
    /// to the project later comes first, risk to consensus and security
    /// and agreement with the rules a little after that, and how little
    /// work it is, how easily it is undone and how fast it frees the
    /// blocked work only between options that are otherwise close. Give
    /// the reason in a few plain sentences that someone who has not read
    /// the code can follow.
    pub pick: Pick,
    /// How sure you are of your pick: `low`, `medium` or `high`.
    pub confidence: Confidence,
    /// The stated facts you checked in the code and found true, each with
    /// where you saw it.
    pub verified: Vec<VerifiedFact>,
    /// The stated facts you could not check, or found to be wrong, each as
    /// one plain sentence that says which it is. Empty when there are none.
    pub unverified: Vec<String>,
    /// What would change your mind: the findings or events that would make
    /// you choose another option, each as one plain sentence.
    pub would_change_mind: Vec<String>,
    /// The linked decisions, open or already answered, that your pick does
    /// not agree with. Empty when it agrees with all of them.
    pub conflicts: Vec<PickConflict>,
    /// The importance you would give it: `critical` (it holds up a release
    /// epic, or five or more pull requests or threads, or has a date within
    /// seven days), `high` (two or more pull requests or threads, or the
    /// next step of an epic), `medium` (one thing) or `low` (nothing right
    /// now).
    pub proposed_level: Level,
    /// True when the decision cannot be undone once taken: it sets a
    /// consensus rule, touches anything a shipped protocol version selects,
    /// or fixes a public interface, cryptography or fees.
    pub proposed_cannot_be_undone: bool,
}

impl GradingReport {
    /// The grade of the option with this id, if the report has one.
    pub fn grade(&self, option: &OptionId) -> Option<&OptionGrade> {
        self.grades.iter().find(|grade| &grade.option == option)
    }

    /// True when every grade has all seven scores. A grader is held to
    /// that by the schema; a report read from plain text is not, and one
    /// handed in by an app from before the long term value has six.
    pub fn has_every_score(&self) -> bool {
        self.grades
            .iter()
            .all(|grade| grade.scores.long_term.is_some())
    }

    /// The letter of the option the grader picked, if it graded it.
    pub fn pick_letter(&self) -> Option<Letter> {
        self.grade(&self.pick.option).map(OptionGrade::letter)
    }

    /// Checks a report against the decision it is for. Empty when it can be
    /// kept.
    ///
    /// Every option of the decision and every added option needs exactly
    /// one grade with a pro and a con; added options need ids of their own
    /// and must leave the decision within its option limit; the pick must
    /// name a graded option; a conflict must name a decision this one is
    /// linked to; and every text and list must fit its limit.
    pub fn problems(&self, decision: &Decision) -> Vec<Problem> {
        let mut problems = Problems::default();

        for (index, added) in self.added_options.iter().enumerate() {
            let field = format!("addedOptions[{index}]");
            let clashes = decision.options.iter().map(|option| &option.id).chain(
                self.added_options[..index]
                    .iter()
                    .map(|earlier| &earlier.id),
            );
            if clashes
                .into_iter()
                .any(|id| id.as_str().eq_ignore_ascii_case(added.id.as_str()))
            {
                problems.add(
                    format!("{field}.id"),
                    format!("There is already an option {}.", added.id),
                );
            }
            problems.extend(option_problems(&added.clone().into_option(), &field));
        }
        let total = decision.options.len() + self.added_options.len();
        if total > MAX_OPTIONS {
            problems.add(
                "addedOptions",
                format!(
                    "With the added options there would be {total}; the most is {MAX_OPTIONS}."
                ),
            );
        }

        let known = |id: &OptionId| {
            decision.option(id).is_some() || self.added_options.iter().any(|added| &added.id == id)
        };
        for (index, grade) in self.grades.iter().enumerate() {
            let field = format!("grades[{index}]");
            if !known(&grade.option) {
                problems.add(
                    format!("{field}.option"),
                    format!("There is no option {}.", grade.option),
                );
            }
            if self.grades[..index]
                .iter()
                .any(|earlier| earlier.option == grade.option)
            {
                problems.add(
                    format!("{field}.option"),
                    format!("Option {} is graded twice.", grade.option),
                );
            }
            for (name, list) in [("pros", &grade.pros), ("cons", &grade.cons)] {
                if list.is_empty() {
                    problems.add(
                        format!("{field}.{name}"),
                        format!("Option {} needs at least one entry here.", grade.option),
                    );
                }
                points(&mut problems, &format!("{field}.{name}"), name, list);
            }
        }
        let ungraded = decision
            .options
            .iter()
            .map(|option| &option.id)
            .chain(self.added_options.iter().map(|added| &added.id))
            .filter(|id| self.grade(id).is_none());
        for id in ungraded {
            problems.add("grades", format!("Option {id} has no grade."));
        }

        if self.grade(&self.pick.option).is_none() {
            problems.add(
                "pick.option",
                format!(
                    "The pick names option {}, which is not graded.",
                    self.pick.option
                ),
            );
        }
        problems.text(
            "pick.reason",
            "The reason for the pick",
            &self.pick.reason,
            MAX_REASON_CHARS,
        );

        problems.count(
            "verified",
            "verified facts",
            self.verified.len(),
            MAX_REPORT_ITEMS,
        );
        for (index, fact) in self.verified.iter().enumerate() {
            let field = format!("verified[{index}]");
            problems.text(
                &format!("{field}.fact"),
                "The fact",
                &fact.fact,
                MAX_REPORT_ITEM_CHARS,
            );
            if fact.links.is_empty() {
                problems.add(
                    format!("{field}.links"),
                    "A verified fact needs at least one link to where it was seen.",
                );
            }
            problems.count(
                &format!("{field}.links"),
                "links",
                fact.links.len(),
                MAX_FACT_LINKS,
            );
            for (link_index, link) in fact.links.iter().enumerate() {
                let link_field = format!("{field}.links[{link_index}]");
                if !link.starts_with("https://") || link.chars().any(char::is_whitespace) {
                    problems.add(&link_field, "A link must be an https address.");
                }
                problems.at_most(&link_field, "The link", link, MAX_URL_CHARS);
            }
        }
        for (name, what, list) in [
            ("unverified", "facts not verified", &self.unverified),
            ("wouldChangeMind", "entries", &self.would_change_mind),
        ] {
            problems.count(name, what, list.len(), MAX_REPORT_ITEMS);
            for (index, entry) in list.iter().enumerate() {
                problems.text(
                    &format!("{name}[{index}]"),
                    "This entry",
                    entry,
                    MAX_REPORT_ITEM_CHARS,
                );
            }
        }
        problems.count(
            "conflicts",
            "conflicts",
            self.conflicts.len(),
            MAX_REPORT_ITEMS,
        );
        for (index, conflict) in self.conflicts.iter().enumerate() {
            let field = format!("conflicts[{index}]");
            if !decision.linked_decisions.contains(&conflict.decision) {
                problems.add(
                    format!("{field}.decision"),
                    format!("{} is not linked to this decision.", conflict.decision),
                );
            }
            problems.text(
                &format!("{field}.explanation"),
                "The explanation",
                &conflict.explanation,
                MAX_REPORT_ITEM_CHARS,
            );
        }

        problems.into_vec()
    }
}

/// How hard the grading model works: medium, high or xhigh. There is no
/// higher level, on purpose, and no lower one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GradingEffort {
    /// For a decision that needs no thought to grade.
    Medium,
    /// For a decision that is simple to grade, and for a High one that
    /// can be undone.
    High,
    /// For every other decision.
    Xhigh,
}

impl GradingEffort {
    /// The value T3 Code's `effort` option takes: `medium`, `high` or
    /// `xhigh`.
    pub fn as_str(self) -> &'static str {
        match self {
            GradingEffort::Medium => "medium",
            GradingEffort::High => "high",
            GradingEffort::Xhigh => "xhigh",
        }
    }
}

/// How much thought grading a decision needs, as whoever filed it said. A
/// person can change it later. `full` is the default: the grader and the
/// effort follow the decision's level. `simple`: the facts are few and the
/// options are clear-cut. `trivial`: no thought is needed. It only changes
/// how the grading is run, never whether the decision is graded.
// No doc comments on the variants: see `Level`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GradingDepth {
    #[default]
    Full,
    Simple,
    Trivial,
}

impl GradingDepth {
    /// True for `full`, the default.
    pub fn is_full(self) -> bool {
        self == GradingDepth::Full
    }

    /// The word a filing and a screen use: `full`, `simple` or `trivial`.
    pub fn as_str(self) -> &'static str {
        match self {
            GradingDepth::Full => "full",
            GradingDepth::Simple => "simple",
            GradingDepth::Trivial => "trivial",
        }
    }
}

/// Which of a computer's two grading models grades a decision. Each
/// computer says which model each one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GraderTier {
    /// The top model, for a High or Critical decision. A job stored before
    /// there were two graders says nothing, and means this one.
    #[default]
    Top,
    /// The standard model, for everything else.
    Standard,
}

impl GraderTier {
    /// The word for the log: `top` or `standard`.
    pub fn as_str(self) -> &'static str {
        match self {
            GraderTier::Top => "top",
            GraderTier::Standard => "standard",
        }
    }
}

/// How one grading is run: which grader, and how hard it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GradingPlan {
    /// Which model grades.
    pub grader: GraderTier,
    /// How hard it works.
    pub effort: GradingEffort,
}

/// How a grading is run, from the decision's "cannot be undone" mark, its
/// level and how much thought whoever filed it said grading needs.
///
/// A `trivial` decision goes to the standard model at medium and a `simple`
/// one to the standard model at high, whatever the level. Otherwise the
/// level says: Low and Medium go to the standard model at xhigh, High to
/// the top model at high (xhigh when it cannot be undone), and Critical to
/// the top model at xhigh.
pub fn needed_grading(cannot_be_undone: bool, level: Level, depth: GradingDepth) -> GradingPlan {
    let (grader, effort) = match (depth, level) {
        (GradingDepth::Trivial, _) => (GraderTier::Standard, GradingEffort::Medium),
        (GradingDepth::Simple, _) => (GraderTier::Standard, GradingEffort::High),
        (GradingDepth::Full, Level::Low | Level::Medium) => {
            (GraderTier::Standard, GradingEffort::Xhigh)
        }
        (GradingDepth::Full, Level::High) if cannot_be_undone => {
            (GraderTier::Top, GradingEffort::Xhigh)
        }
        (GradingDepth::Full, Level::High) => (GraderTier::Top, GradingEffort::High),
        (GradingDepth::Full, Level::Critical) => (GraderTier::Top, GradingEffort::Xhigh),
    };
    GradingPlan { grader, effort }
}

/// A grading as it is kept: the grader's report, and what only the computer
/// that ran it knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Grading {
    /// What the grader returned.
    pub report: GradingReport,
    /// The model that graded, such as `claude-fable-5-2`.
    pub model: String,
    /// How hard it worked.
    pub effort: GradingEffort,
    /// The references the facts were read at: the decision's "read at"
    /// list when the grading ran.
    pub read_at: Vec<ReadAt>,
    /// The T3 Code thread that produced it. A follow-up question goes to
    /// this thread.
    pub thread: ThreadId,
    /// When the grading was received.
    pub graded_at: DateTime<Utc>,
    /// Who handed it in, and from which computer. The register fills it in
    /// from the call itself, so a grading cannot name someone else. A
    /// grading kept before this was recorded says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graded_by: Option<GradedBy>,
    /// When the job it came from was queued, so no later than when its
    /// grader read the decision. Absent on one handed in without a job and
    /// on every grading from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<DateTime<Utc>>,
}

/// Who handed a grading in: the person, and the computer that made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GradedBy {
    /// The person whose computer graded.
    pub login: Login,
    /// That computer's name, for people to read ("Sam's Mac Studio").
    /// `None` when it was handed in without a computer.
    pub computer: Option<String>,
}

impl GradedBy {
    /// What follows "Graded by <model> at <effort> effort" to say where the
    /// grading came from: " on Ana's Mac (ana)", or ", handed in by ana"
    /// without a computer.
    pub fn suffix(&self) -> String {
        match &self.computer {
            Some(computer) => format!(" on {computer} ({})", self.login),
            None => format!(", handed in by {}", self.login),
        }
    }
}

/// Why a grading no longer matches its decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "reason",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StaleReason {
    /// The decision's "read at" list is not the one the grading read.
    ReadAtChanged,
    /// A pull request the grading read has a new head commit.
    PullRequestMoved {
        /// The repository.
        repo: Repo,
        /// The pull request's number.
        number: u64,
        /// Its head commit now.
        head: CommitSha,
    },
    /// The decision has an option the grading did not grade.
    OptionNotGraded {
        /// The option.
        option: OptionId,
    },
    /// The grading graded an option the decision no longer has.
    OptionGone {
        /// The option.
        option: OptionId,
    },
    /// A decision this one must agree with was answered after the grading.
    /// Only a view sees it, since it reads the other decisions: see
    /// [`crate::api::DecisionView::of`].
    LinkedDecisionAnswered {
        /// The decision that was answered.
        decision: DecisionId,
    },
}

impl StaleReason {
    /// The reason as one plain sentence, for the "may be out of date" mark.
    pub fn describe(&self) -> String {
        match self {
            StaleReason::ReadAtChanged => {
                "The decision now names other commits than the ones the grading read.".to_owned()
            }
            StaleReason::PullRequestMoved { repo, number, .. } => {
                format!("Pull request {repo}#{number} has new commits since the grading.")
            }
            StaleReason::OptionNotGraded { option } => {
                format!("Option {option} has no grade: it was added after the grading.")
            }
            StaleReason::OptionGone { option } => {
                format!("The grading covers option {option}, which the decision no longer has.")
            }
            StaleReason::LinkedDecisionAnswered { decision } => {
                format!(
                    "{decision}, which this one must agree with, was answered after the grading."
                )
            }
        }
    }
}

impl Grading {
    /// Why this grading is out of date for a decision with these "read at"
    /// references, options and links. Empty when it still holds.
    ///
    /// It is out of date when the "read at" list has changed, when a pull
    /// request it read has been seen with another head commit, when an
    /// option has been added since, or when an option it graded is gone. A
    /// pull request that merged, and a linked decision that was answered,
    /// are not counted here (see [`Grading::linked_answers_since`] for the
    /// second). None of them queues a grading: one is only ever asked for.
    pub fn stale_reasons(
        &self,
        read_at: &[ReadAt],
        options: &[DecisionOption],
        links: &[Link],
    ) -> Vec<StaleReason> {
        let mut reasons = Vec::new();
        let same_list = read_at.iter().all(|entry| self.read_at.contains(entry))
            && self.read_at.iter().all(|entry| read_at.contains(entry));
        if !same_list {
            reasons.push(StaleReason::ReadAtChanged);
        }
        for entry in &self.read_at {
            let ReadAt::PullRequest { repo, number, head } = entry else {
                continue;
            };
            let seen = links.iter().find_map(|link| match &link.target {
                LinkTarget::PullRequest {
                    repo: linked,
                    number: linked_number,
                    observed: Some(observed),
                } if linked == repo && linked_number == number => observed.head.as_ref(),
                _ => None,
            });
            if let Some(seen) = seen
                && !seen.same_commit(head)
            {
                reasons.push(StaleReason::PullRequestMoved {
                    repo: repo.clone(),
                    number: *number,
                    head: seen.clone(),
                });
            }
        }
        for option in options {
            if self.report.grade(&option.id).is_none() {
                reasons.push(StaleReason::OptionNotGraded {
                    option: option.id.clone(),
                });
            }
        }
        for grade in &self.report.grades {
            if !options.iter().any(|option| option.id == grade.option) {
                reasons.push(StaleReason::OptionGone {
                    option: grade.option.clone(),
                });
            }
        }
        reasons
    }

    /// The decisions that must agree with `decision` and were answered
    /// after this grading. Each is a reason to ask for another grading.
    pub fn linked_answers_since(
        &self,
        decision: &Decision,
        register: &Register<'_>,
    ) -> Vec<DecisionId> {
        register
            .must_agree_with(&decision.id)
            .into_iter()
            .filter(|other| {
                other
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| outcome.decided_at > self.graded_at)
            })
            .map(|other| other.id.clone())
            .collect()
    }
}

/// How the author's pick and the grader's pick compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickAgreement {
    /// Both chose the same option.
    Agree,
    /// They chose different options. Shown, never hidden.
    Disagree,
    /// The decision was filed without a pick.
    NoAuthorPick,
    /// There is no grading yet.
    NotGraded,
}

impl Decision {
    /// Why this decision's latest grading is out of date. Empty when it
    /// still holds, and when there is no grading.
    pub fn grading_stale_reasons(&self) -> Vec<StaleReason> {
        self.grading.as_ref().map_or_else(Vec::new, |grading| {
            grading.stale_reasons(&self.read_at, &self.options, &self.links)
        })
    }

    /// True when the card should say "may be out of date": there is a
    /// grading and it no longer matches the decision.
    pub fn grading_is_stale(&self) -> bool {
        !self.grading_stale_reasons().is_empty()
    }

    /// How a grading of this decision is run: the grader and the effort,
    /// from its "cannot be undone" mark, its level as last stored (the
    /// override wins) and how much thought grading it needs.
    pub fn grading_plan(&self) -> GradingPlan {
        needed_grading(
            self.cannot_be_undone,
            self.importance.effective(),
            self.grading_depth,
        )
    }

    /// How the author's pick and the grader's pick compare.
    pub fn pick_agreement(&self) -> PickAgreement {
        match (&self.grading, &self.author_pick) {
            (None, _) => PickAgreement::NotGraded,
            (Some(_), None) => PickAgreement::NoAuthorPick,
            (Some(grading), Some(author)) if grading.report.pick.option == author.option => {
                PickAgreement::Agree
            }
            _ => PickAgreement::Disagree,
        }
    }

    /// True only when both picks exist and name different options.
    pub fn picks_disagree(&self) -> bool {
        self.pick_agreement() == PickAgreement::Disagree
    }
}

/// What a grader is shown of a decision. The author's pick and its reason
/// are left out, and so is any earlier grading: a reviewer who is handed a
/// conclusion tends to confirm it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraderInput {
    /// The decision's id.
    pub id: DecisionId,
    /// The question.
    pub question: String,
    /// Why it matters.
    pub why_it_matters: String,
    /// The repository it is about.
    pub project: Option<Repo>,
    /// The part of the project.
    pub area: Option<String>,
    /// Whether whoever filed it marked it "cannot be undone".
    pub cannot_be_undone: bool,
    /// When an answer is needed by.
    pub due_at: Option<DateTime<Utc>>,
    /// The options, with the pros and cons they were filed with.
    pub options: Vec<DecisionOption>,
    /// What the decision blocks and what blocks it.
    pub links: Vec<Link>,
    /// Where to read the code.
    pub read_at: Vec<ReadAt>,
    /// The decisions its answer must agree with, as far as they are known.
    pub linked_decisions: Vec<LinkedDecision>,
}

/// A linked decision as a grader sees it: enough to check agreement, and
/// again without anybody's pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedDecision {
    /// Its id.
    pub id: DecisionId,
    /// Its question.
    pub question: String,
    /// Where it stands.
    pub status: StatusKind,
    /// Its options, by id and title.
    pub options: Vec<LinkedOption>,
    /// Its answer, once it has one.
    pub answer: Option<Answer>,
}

/// An option of a linked decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedOption {
    /// Its id.
    pub id: OptionId,
    /// Its title.
    pub title: String,
}

/// The grader's view of `decision`. `register` supplies the decisions it
/// must agree with; the ones it does not hold are left out.
pub fn grader_input(decision: &Decision, register: &Register<'_>) -> GraderInput {
    let linked_decisions = register
        .must_agree_with(&decision.id)
        .into_iter()
        .map(|other| LinkedDecision {
            id: other.id.clone(),
            question: other.question.clone(),
            status: other.status.kind(),
            options: other
                .options
                .iter()
                .map(|option| LinkedOption {
                    id: option.id.clone(),
                    title: option.title.clone(),
                })
                .collect(),
            answer: other.outcome.as_ref().map(|outcome| outcome.answer.clone()),
        })
        .collect();
    GraderInput {
        id: decision.id.clone(),
        question: decision.question.clone(),
        why_it_matters: decision.why_it_matters.clone(),
        project: decision.project.clone(),
        area: decision.area.clone(),
        cannot_be_undone: decision.cannot_be_undone,
        due_at: decision.due_at,
        options: decision.options.clone(),
        links: decision.links.clone(),
        read_at: decision.read_at.clone(),
        linked_decisions,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::LevelOverride;
    use crate::link::{NewLink, PullRequestObserved, PullRequestState};
    use crate::outcome::Outcome;
    use crate::testing::{
        at, decision, graded, link_id, login, older_scores, option, option_id, repo, report_for,
        scores, sha,
    };

    fn fields(problems: &[Problem]) -> Vec<&str> {
        problems
            .iter()
            .map(|problem| problem.field.as_str())
            .collect()
    }

    #[test]
    fn should_say_where_a_grading_came_from_and_read_one_kept_before_that_was_recorded() {
        let on_a_computer = GradedBy {
            login: crate::testing::login("ana"),
            computer: Some("Ana's Mac".to_owned()),
        };
        assert_eq!(on_a_computer.suffix(), " on Ana's Mac (ana)");
        let by_hand = GradedBy {
            login: crate::testing::login("ana"),
            computer: None,
        };
        assert_eq!(by_hand.suffix(), ", handed in by ana");

        // An older grading has no such field: it reads, and says nothing.
        let record = crate::testing::graded(crate::testing::decision(1));
        let mut json = serde_json::to_value(record.grading.as_ref().unwrap()).unwrap();
        assert_eq!(json["gradedBy"]["computer"], "Ana's Mac");
        json.as_object_mut().unwrap().remove("gradedBy");
        let older: Grading = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(older.graded_by, None);
        assert_eq!(serde_json::to_value(&older).unwrap(), json);
    }

    #[test]
    fn should_refuse_a_score_above_ten() {
        assert_eq!(Score::new(10).map(Score::get), Ok(10));
        assert_eq!(Score::new(0).map(Score::get), Ok(0));
        assert_eq!(Score::new(11), Err(ScoreError(11)));
        assert!(serde_json::from_str::<Score>("11").is_err());
        assert!(serde_json::from_str::<Score>("-1").is_err());
        assert!(serde_json::from_str::<Score>("7.5").is_err());
        assert_eq!(serde_json::from_str::<Score>("7").unwrap().get(), 7);
        assert_eq!(serde_json::to_string(&Score::new(7).unwrap()).unwrap(), "7");
    }

    #[test]
    fn should_derive_the_letter_from_the_weighted_mean() {
        // (fit, long term, safety, undo, effort, speed, rules) -> weighted
        // total of 170 -> letter. 144.5, 119, 93.5 and 68 are the marks.
        let cases = [
            ([10, 10, 10, 10, 10, 10, 10], 170, Letter::A),
            ([9, 9, 9, 0, 0, 0, 9], 126, Letter::B),
            ([9, 9, 9, 7, 6, 6, 9], 145, Letter::A),
            ([9, 9, 9, 6, 6, 6, 9], 144, Letter::B),
            ([7, 7, 7, 7, 7, 7, 7], 119, Letter::B),
            ([7, 7, 7, 7, 7, 6, 7], 118, Letter::C),
            ([6, 6, 6, 3, 3, 4, 6], 94, Letter::C),
            ([6, 6, 6, 3, 3, 3, 6], 93, Letter::D),
            ([4, 4, 4, 4, 4, 4, 4], 68, Letter::D),
            ([4, 4, 4, 4, 4, 3, 4], 67, Letter::F),
            ([0, 0, 0, 0, 0, 0, 0], 0, Letter::F),
        ];
        for (values, total, letter) in cases {
            let scores = scores(values);
            assert_eq!(scores.weighted_total(), Some(total), "{values:?}");
            assert_eq!(scores.letter(), letter, "{values:?}");
        }
        let weights: u16 = scores([0; 7])
            .weighted()
            .unwrap()
            .into_iter()
            .map(|(_, weight)| weight.get())
            .sum();
        assert_eq!(weights, Scores::WEIGHTS);
    }

    #[test]
    fn should_hardly_count_what_is_quick_cheap_and_easy_to_undo() {
        // Quick, free and undone at no cost, but a poor fit that is worth
        // little later: a D. Counted evenly, as before the long term value,
        // the same scores made a B.
        assert_eq!(scores([3, 2, 6, 10, 10, 10, 6]).letter(), Letter::D);
        assert_eq!(older_scores([3, 6, 10, 10, 10, 6]).letter(), Letter::B);
        // Weeks of work that cannot be undone and frees nothing soon, but
        // the right result for the long run: a B, where it made a D.
        assert_eq!(scores([10, 10, 9, 0, 0, 0, 9]).letter(), Letter::B);
        assert_eq!(older_scores([10, 9, 0, 0, 0, 9]).letter(), Letter::D);
        // One point of fit or of long term value moves the letter as far
        // as four points of effort.
        let base = scores([7, 7, 7, 5, 5, 5, 7]);
        let more_fit = scores([8, 7, 7, 5, 5, 5, 7]);
        let less_work = scores([7, 7, 7, 5, 9, 5, 7]);
        assert_eq!(
            more_fit.weighted_total().unwrap() - base.weighted_total().unwrap(),
            less_work.weighted_total().unwrap() - base.weighted_total().unwrap()
        );
        // Safety and the rules count a little less than fit, and far more
        // than the work.
        assert!(Weight::Most > Weight::Less && Weight::Less > Weight::Least);
        assert_eq!(
            [Weight::Most, Weight::Less, Weight::Least].map(Weight::get),
            [4, 3, 1]
        );
    }

    #[test]
    fn should_cap_the_letter_of_a_risky_option() {
        // Everything else perfect: the mean alone would say A.
        assert_eq!(scores([10, 10, 6, 10, 10, 10, 10]).letter(), Letter::A);
        assert_eq!(scores([10, 10, 5, 10, 10, 10, 10]).letter(), Letter::C);
        assert_eq!(scores([10, 10, 4, 10, 10, 10, 10]).letter(), Letter::C);
        assert_eq!(scores([10, 10, 3, 10, 10, 10, 10]).letter(), Letter::D);
        assert_eq!(scores([10, 10, 0, 10, 10, 10, 10]).letter(), Letter::D);
        // The rules score caps the same way.
        assert_eq!(scores([10, 10, 10, 10, 10, 10, 5]).letter(), Letter::C);
        assert_eq!(scores([10, 10, 10, 10, 10, 10, 3]).letter(), Letter::D);
        // The other scores do not cap.
        assert_eq!(scores([10, 10, 10, 3, 10, 10, 10]).letter(), Letter::A);
        assert_eq!(scores([10, 3, 10, 10, 10, 10, 10]).letter(), Letter::B);
        // The cap never raises a letter.
        assert_eq!(scores([0, 0, 5, 0, 0, 0, 5]).letter(), Letter::F);
    }

    #[test]
    fn should_keep_the_letters_of_a_grading_from_before_the_long_term_value() {
        // (fit, safety, undo, effort, speed, rules) -> letter, as they
        // were worked out then: 51, 42, 33 and 24 of 60.
        let cases = [
            ([10, 10, 10, 10, 10, 10], Letter::A),
            ([9, 9, 9, 8, 8, 8], Letter::A),
            ([9, 9, 8, 8, 8, 8], Letter::B),
            ([7, 7, 7, 7, 7, 7], Letter::B),
            ([7, 7, 7, 7, 7, 6], Letter::C),
            ([5, 6, 6, 5, 5, 6], Letter::C),
            ([4, 6, 6, 5, 5, 6], Letter::D),
            ([4, 4, 4, 4, 4, 4], Letter::D),
            ([4, 4, 4, 4, 4, 3], Letter::F),
            ([10, 5, 10, 10, 10, 10], Letter::C),
            ([10, 10, 10, 10, 10, 3], Letter::D),
        ];
        for (values, letter) in cases {
            let older = older_scores(values);
            assert_eq!(older.weighted(), None, "{values:?}");
            assert_eq!(older.letter(), letter, "{values:?}");
        }
    }

    #[test]
    fn should_read_scores_from_before_the_long_term_value_and_write_them_back_unchanged() {
        let json = serde_json::json!({
            "fit": 9, "safety": 8, "undo": 7, "effort": 7, "speed": 9, "rules": 9
        });
        let older: Scores = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(older, older_scores([9, 8, 7, 7, 9, 9]));
        assert_eq!(serde_json::to_value(older).unwrap(), json);

        let now = serde_json::to_value(scores([9, 8, 8, 7, 7, 9, 9])).unwrap();
        assert_eq!(now["longTerm"], 8);
        assert_eq!(now.as_object().unwrap().len(), 7);
        assert_eq!(
            serde_json::from_value::<Scores>(now).unwrap(),
            scores([9, 8, 8, 7, 7, 9, 9])
        );
    }

    #[test]
    fn should_say_whether_a_report_has_every_score() {
        let mut report = report_for(&decision(1));
        assert!(report.has_every_score());
        report.grades[1].scores.long_term = None;
        assert!(!report.has_every_score());
        // It is still a report the register keeps: an app from before the
        // long term value hands in six scores.
        assert_eq!(report.problems(&decision(1)), Vec::new());
    }

    #[test]
    fn should_keep_the_letter_out_of_the_stored_grade() {
        let report = report_for(&decision(1));
        let json = serde_json::to_value(&report.grades[0]).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys.len(), 4);
        for key in ["option", "scores", "pros", "cons"] {
            assert!(keys.contains(&key));
        }
        assert_eq!(report.grades[0].letter(), report.grades[0].scores.letter());
        assert_eq!(report.pick_letter(), Some(report.grades[1].letter()));
    }

    #[test]
    fn should_refuse_a_report_with_fields_it_does_not_know() {
        let mut json = serde_json::to_value(report_for(&decision(1))).unwrap();
        assert!(serde_json::from_value::<GradingReport>(json.clone()).is_ok());
        json["grades"][0]["letter"] = serde_json::json!("A");
        assert!(serde_json::from_value::<GradingReport>(json).is_err());

        let mut json = serde_json::to_value(report_for(&decision(1))).unwrap();
        json.as_object_mut().unwrap().remove("unverified");
        assert!(serde_json::from_value::<GradingReport>(json).is_err());
    }

    #[test]
    fn should_accept_a_report_that_covers_the_decision() {
        let record = decision(1);
        assert_eq!(report_for(&record).problems(&record), Vec::new());
    }

    #[test]
    fn should_ask_for_one_grade_per_option() {
        let record = decision(1);
        let mut report = report_for(&record);
        report.grades.push(report.grades[0].clone());
        report.grades[1].option = option_id("Z");
        let problems = report.problems(&record);
        assert_eq!(
            fields(&problems),
            vec![
                "grades[1].option",
                "grades[2].option",
                "grades",
                "pick.option"
            ]
        );
        assert!(problems[2].message.contains("Option B has no grade"));
    }

    #[test]
    fn should_ask_each_grade_for_a_pro_and_a_con() {
        let record = decision(1);
        let mut report = report_for(&record);
        report.grades[0].pros.clear();
        report.grades[1].cons = vec![String::new()];
        assert_eq!(
            fields(&report.problems(&record)),
            vec!["grades[0].pros", "grades[1].cons[0]"]
        );
    }

    #[test]
    fn should_check_added_options() {
        let record = decision(1);
        let mut report = report_for(&record);
        let proposed = |id: &str| ProposedOption {
            id: option_id(id),
            title: "Decide later".to_owned(),
            what_it_means: "Leave it open.".to_owned(),
            what_happens_next: "Nothing until then.".to_owned(),
            effort: OptionEffort::None,
            can_be_undone: true,
        };
        report.added_options = vec![proposed("C"), proposed("b"), proposed("c")];
        let problems = report.problems(&record);
        assert_eq!(
            fields(&problems),
            vec![
                "addedOptions[1].id",
                "addedOptions[2].id",
                "grades",
                "grades",
                "grades"
            ]
        );

        // Added and graded: fine.
        let mut report = report_for(&record);
        report.added_options = vec![proposed("C")];
        let mut grade = report.grades[0].clone();
        grade.option = option_id("C");
        report.grades.push(grade);
        report.pick.option = option_id("C");
        assert_eq!(report.problems(&record), Vec::new());
    }

    #[test]
    fn should_refuse_more_options_than_a_decision_can_hold() {
        let mut record = decision(1);
        record.options = (0..MAX_OPTIONS).map(|n| option(&format!("o{n}"))).collect();
        let mut report = report_for(&record);
        report.added_options = vec![ProposedOption {
            id: option_id("extra"),
            title: "One more".to_owned(),
            what_it_means: "Too many.".to_owned(),
            what_happens_next: "Nothing.".to_owned(),
            effort: OptionEffort::Small,
            can_be_undone: true,
        }];
        let mut grade = report.grades[0].clone();
        grade.option = option_id("extra");
        report.grades.push(grade);
        assert_eq!(fields(&report.problems(&record)), vec!["addedOptions"]);
    }

    #[test]
    fn should_check_facts_links_and_conflicts() {
        let mut record = decision(1);
        record.linked_decisions = vec![DecisionId::service(2)];
        let mut report = report_for(&record);
        report.verified = vec![
            VerifiedFact {
                fact: "The cap is 65,535 bytes.".to_owned(),
                links: vec!["https://github.com/dashpay/platform/blob/abc/x.rs#L1".to_owned()],
            },
            VerifiedFact {
                fact: String::new(),
                links: Vec::new(),
            },
            VerifiedFact {
                fact: "It is checked in validation.".to_owned(),
                links: vec!["x.rs line 4".to_owned()],
            },
        ];
        report.unverified = vec![" ".to_owned()];
        report.conflicts = vec![
            PickConflict {
                decision: DecisionId::service(2),
                explanation: "It assumes the other answer.".to_owned(),
            },
            PickConflict {
                decision: DecisionId::service(3),
                explanation: String::new(),
            },
        ];
        assert_eq!(
            fields(&report.problems(&record)),
            vec![
                "verified[1].fact",
                "verified[1].links",
                "verified[2].links[0]",
                "unverified[0]",
                "conflicts[1].decision",
                "conflicts[1].explanation"
            ]
        );
    }

    fn plan(grader: GraderTier, effort: GradingEffort) -> GradingPlan {
        GradingPlan { grader, effort }
    }

    #[test]
    fn should_follow_the_table_of_graders_and_efforts() {
        use GraderTier::{Standard, Top};
        use GradingDepth::{Full, Simple, Trivial};
        use GradingEffort::{High, Medium, Xhigh};

        let levels = [Level::Low, Level::Medium, Level::High, Level::Critical];
        // Trivial and simple do not look at the level or the mark.
        for level in levels {
            for cannot_be_undone in [false, true] {
                assert_eq!(
                    needed_grading(cannot_be_undone, level, Trivial),
                    plan(Standard, Medium),
                    "trivial, {level:?}, {cannot_be_undone}"
                );
                assert_eq!(
                    needed_grading(cannot_be_undone, level, Simple),
                    plan(Standard, High),
                    "simple, {level:?}, {cannot_be_undone}"
                );
            }
        }
        // Full: the level says, and the mark only matters at High.
        let full = [
            (Level::Low, false, plan(Standard, Xhigh)),
            (Level::Low, true, plan(Standard, Xhigh)),
            (Level::Medium, false, plan(Standard, Xhigh)),
            (Level::Medium, true, plan(Standard, Xhigh)),
            (Level::High, false, plan(Top, High)),
            (Level::High, true, plan(Top, Xhigh)),
            (Level::Critical, false, plan(Top, Xhigh)),
            (Level::Critical, true, plan(Top, Xhigh)),
        ];
        for (level, cannot_be_undone, expected) in full {
            assert_eq!(
                needed_grading(cannot_be_undone, level, Full),
                expected,
                "full, {level:?}, {cannot_be_undone}"
            );
        }
    }

    #[test]
    fn should_have_no_effort_above_xhigh_and_none_below_medium() {
        assert_eq!(GradingEffort::Medium.as_str(), "medium");
        assert_eq!(GradingEffort::High.as_str(), "high");
        assert_eq!(GradingEffort::Xhigh.as_str(), "xhigh");
        for effort in [
            GradingEffort::Medium,
            GradingEffort::High,
            GradingEffort::Xhigh,
        ] {
            // The wire value is the one T3 Code takes.
            assert_eq!(
                serde_json::to_value(effort).unwrap(),
                serde_json::json!(effort.as_str())
            );
        }
        assert!(serde_json::from_str::<GradingEffort>("\"max\"").is_err());
        assert!(serde_json::from_str::<GradingEffort>("\"low\"").is_err());
    }

    #[test]
    fn should_write_the_depth_and_the_grader_as_one_word() {
        for (depth, word) in [
            (GradingDepth::Full, "full"),
            (GradingDepth::Simple, "simple"),
            (GradingDepth::Trivial, "trivial"),
        ] {
            assert_eq!(
                serde_json::to_value(depth).unwrap(),
                serde_json::json!(word)
            );
            assert_eq!(depth.as_str(), word);
            assert_eq!(depth.is_full(), word == "full");
        }
        assert_eq!(GradingDepth::default(), GradingDepth::Full);
        assert!(serde_json::from_str::<GradingDepth>("\"none\"").is_err());
        for (grader, word) in [(GraderTier::Top, "top"), (GraderTier::Standard, "standard")] {
            assert_eq!(
                serde_json::to_value(grader).unwrap(),
                serde_json::json!(word)
            );
            assert_eq!(grader.as_str(), word);
        }
        // A job stored before there were two graders means the top one.
        assert_eq!(GraderTier::default(), GraderTier::Top);
    }

    #[test]
    fn should_read_the_plan_from_the_decision_with_the_override_winning() {
        use GraderTier::{Standard, Top};

        let mut record = decision(1);
        // Low, and nothing said about the depth.
        assert_eq!(record.grading_plan(), plan(Standard, GradingEffort::Xhigh));
        record.importance.level = Level::High;
        assert_eq!(record.grading_plan(), plan(Top, GradingEffort::High));
        record.cannot_be_undone = true;
        assert_eq!(record.grading_plan(), plan(Top, GradingEffort::Xhigh));
        record.cannot_be_undone = false;
        record.importance.level = Level::Critical;
        assert_eq!(record.grading_plan(), plan(Top, GradingEffort::Xhigh));
        record.importance.overridden = Some(LevelOverride {
            level: Level::Medium,
            by: login("sam"),
            at: at(0),
        });
        assert_eq!(record.grading_plan(), plan(Standard, GradingEffort::Xhigh));
        // The override wins upwards too.
        record.importance.level = Level::Low;
        record.importance.overridden = Some(LevelOverride {
            level: Level::High,
            by: login("sam"),
            at: at(0),
        });
        assert_eq!(record.grading_plan(), plan(Top, GradingEffort::High));
        record.grading_depth = GradingDepth::Simple;
        assert_eq!(record.grading_plan(), plan(Standard, GradingEffort::High));
        record.grading_depth = GradingDepth::Trivial;
        assert_eq!(record.grading_plan(), plan(Standard, GradingEffort::Medium));
    }

    fn with_pull_request(mut record: Decision, head: char) -> Decision {
        record.read_at = vec![ReadAt::PullRequest {
            repo: repo("dashpay/platform"),
            number: 7,
            head: sha(head),
        }];
        record.links = vec![
            NewLink::blocks(LinkTarget::PullRequest {
                repo: repo("dashpay/platform"),
                number: 7,
                observed: Some(PullRequestObserved {
                    state: PullRequestState::Open,
                    head: Some(sha(head)),
                    observed_at: at(0),
                }),
            })
            .into_link(link_id("1"), login("ana")),
        ];
        record
    }

    fn move_head(record: &mut Decision, head: char) {
        if let LinkTarget::PullRequest {
            observed: Some(observed),
            ..
        } = &mut record.links[0].target
        {
            observed.head = Some(sha(head));
        }
    }

    #[test]
    fn should_hold_while_nothing_it_read_has_moved() {
        let record = graded(with_pull_request(decision(1), 'a'));
        assert_eq!(record.grading_stale_reasons(), Vec::new());
        assert!(!record.grading_is_stale());
        assert!(!decision(2).grading_is_stale());
    }

    #[test]
    fn should_go_stale_when_a_pull_request_head_moves() {
        let mut record = graded(with_pull_request(decision(1), 'a'));
        move_head(&mut record, 'b');
        assert_eq!(
            record.grading_stale_reasons(),
            vec![StaleReason::PullRequestMoved {
                repo: repo("dashpay/platform"),
                number: 7,
                head: sha('b')
            }]
        );
        assert!(record.grading_is_stale());
    }

    #[test]
    fn should_not_go_stale_over_a_shortened_commit_id() {
        let mut record = graded(with_pull_request(decision(1), 'a'));
        if let LinkTarget::PullRequest {
            observed: Some(observed),
            ..
        } = &mut record.links[0].target
        {
            observed.head = Some(CommitSha::parse("aaaaaaa").unwrap());
        }
        assert!(!record.grading_is_stale());
    }

    #[test]
    fn should_go_stale_when_the_read_at_list_changes() {
        let mut record = graded(with_pull_request(decision(1), 'a'));
        record.read_at.push(ReadAt::Commit {
            repo: repo("dashpay/platform"),
            commit: sha('c'),
        });
        assert_eq!(
            record.grading_stale_reasons(),
            vec![StaleReason::ReadAtChanged]
        );

        let mut record = graded(with_pull_request(decision(1), 'a'));
        record.read_at.clear();
        assert_eq!(
            record.grading_stale_reasons(),
            vec![StaleReason::ReadAtChanged]
        );
    }

    #[test]
    fn should_not_mind_the_order_of_the_read_at_list() {
        let mut record = with_pull_request(decision(1), 'a');
        record.read_at.push(ReadAt::Commit {
            repo: repo("dashpay/platform"),
            commit: sha('c'),
        });
        let mut record = graded(record);
        record.read_at.reverse();
        assert!(!record.grading_is_stale());
    }

    #[test]
    fn should_go_stale_when_an_option_is_added_or_removed() {
        let mut record = graded(decision(1));
        record.options.push(option("C"));
        assert_eq!(
            record.grading_stale_reasons(),
            vec![StaleReason::OptionNotGraded {
                option: option_id("C")
            }]
        );
        record.options.retain(|option| option.id != option_id("A"));
        assert_eq!(
            record.grading_stale_reasons(),
            vec![
                StaleReason::OptionNotGraded {
                    option: option_id("C")
                },
                StaleReason::OptionGone {
                    option: option_id("A")
                }
            ]
        );
    }

    #[test]
    fn should_say_why_a_grading_is_out_of_date() {
        assert_eq!(
            StaleReason::PullRequestMoved {
                repo: repo("dashpay/platform"),
                number: 7,
                head: sha('b')
            }
            .describe(),
            "Pull request dashpay/platform#7 has new commits since the grading."
        );
        assert_eq!(
            StaleReason::OptionNotGraded {
                option: option_id("C")
            }
            .describe(),
            "Option C has no grade: it was added after the grading."
        );
        assert!(StaleReason::ReadAtChanged.describe().ends_with('.'));
        assert!(
            StaleReason::OptionGone {
                option: option_id("A")
            }
            .describe()
            .contains("option A")
        );
    }

    #[test]
    fn should_notice_a_linked_decision_answered_after_the_grading() {
        let mut record = graded(decision(1));
        record.linked_decisions = vec![DecisionId::service(2), DecisionId::service(3)];
        let answered = |id: u64, minutes: i64| {
            let mut other = decision(id);
            other.outcome = Some(Outcome {
                answer: Answer::option(option_id("A")),
                note: None,
                decided_by: login("sam"),
                decided_at: at(minutes),
                recorded_by_agent: None,
                trusted_grading: false,
            });
            other
        };
        let graded_at = record.grading.as_ref().unwrap().graded_at;
        assert_eq!(graded_at, at(10));
        let all = [record.clone(), answered(2, 5), answered(3, 20), decision(4)];
        let register = Register::new(&all);
        assert_eq!(
            record
                .grading
                .as_ref()
                .unwrap()
                .linked_answers_since(&record, &register),
            vec![DecisionId::service(3)]
        );
    }

    #[test]
    fn should_compare_the_two_picks() {
        let mut record = decision(1);
        assert_eq!(record.pick_agreement(), PickAgreement::NotGraded);
        assert!(!record.picks_disagree());

        let mut record_graded = graded(record.clone());
        // The fixture's author picks A and its grader picks B.
        assert_eq!(record_graded.pick_agreement(), PickAgreement::Disagree);
        assert!(record_graded.picks_disagree());

        if let Some(pick) = &mut record_graded.author_pick {
            pick.option = option_id("B");
        }
        assert_eq!(record_graded.pick_agreement(), PickAgreement::Agree);
        assert!(!record_graded.picks_disagree());

        record_graded.author_pick = None;
        assert_eq!(record_graded.pick_agreement(), PickAgreement::NoAuthorPick);
        assert!(!record_graded.picks_disagree());

        record.author_pick = None;
        assert_eq!(record.pick_agreement(), PickAgreement::NotGraded);
    }

    #[test]
    fn should_hide_the_authors_pick_and_any_earlier_grading_from_the_grader() {
        let mut record = graded(decision(1));
        record.author_pick = Some(Pick {
            option: option_id("A"),
            reason: "SECRET-AUTHOR-REASON".to_owned(),
        });
        if let Some(grading) = &mut record.grading {
            grading.report.pick.reason = "SECRET-EARLIER-GRADER-REASON".to_owned();
        }
        let all = [record.clone()];
        let input = grader_input(&record, &Register::new(&all));
        let json = serde_json::to_string(&input).unwrap();
        assert!(!json.contains("SECRET"));
        assert!(!json.contains("authorPick"));
        assert!(!json.contains("grading"));
        assert!(!json.contains("decider"));
        assert_eq!(input.question, record.question);
        assert_eq!(input.options, record.options);
        assert_eq!(input.read_at, record.read_at);
    }

    #[test]
    fn should_show_the_grader_linked_decisions_without_their_picks() {
        let mut record = decision(1);
        record.linked_decisions = vec![DecisionId::service(2), DecisionId::service(9)];
        let mut other = graded(decision(2));
        other.outcome = Some(Outcome {
            answer: Answer::option(option_id("B")),
            note: Some("SECRET-NOTE".to_owned()),
            decided_by: login("sam"),
            decided_at: at(3),
            recorded_by_agent: None,
            trusted_grading: false,
        });
        other.status = crate::status::Status::Decided;
        let all = [record.clone(), other];
        let input = grader_input(&record, &Register::new(&all));
        assert_eq!(
            input.linked_decisions,
            vec![LinkedDecision {
                id: DecisionId::service(2),
                question: all[1].question.clone(),
                status: StatusKind::Decided,
                options: vec![
                    LinkedOption {
                        id: option_id("A"),
                        title: "Option A".to_owned()
                    },
                    LinkedOption {
                        id: option_id("B"),
                        title: "Option B".to_owned()
                    }
                ],
                answer: Some(Answer::option(option_id("B"))),
            }]
        );
        assert!(!serde_json::to_string(&input).unwrap().contains("SECRET"));
    }

    #[test]
    fn should_turn_a_proposed_option_into_one_marked_as_the_graders() {
        let option = ProposedOption {
            id: option_id("C"),
            title: "Decide later".to_owned(),
            what_it_means: "Leave it open.".to_owned(),
            what_happens_next: "Nothing until then.".to_owned(),
            effort: OptionEffort::None,
            can_be_undone: true,
        }
        .into_option();
        assert_eq!(option.source, OptionSource::Grader);
        assert!(option.pros.is_empty());
        assert_eq!(option.id, option_id("C"));
    }
}
