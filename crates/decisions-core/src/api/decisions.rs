//! Calls about decisions themselves: filing, finding, reading, editing,
//! grading, answering and closing.

use std::cmp::Ordering;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::action::{Action, ActionPlan};
use crate::api::error::sentence;
use crate::decision::{Decision, DecisionOption, Level, ReadAt, Visibility};
use crate::edit::FieldChange;
use crate::filing::NewDecision;
use crate::grading::{GradingEffort, GradingReport, Letter, PickAgreement, StaleReason};
use crate::ids::{DecisionId, IdempotencyKey, LinkId, Login, OptionId, Repo, ThreadId};
use crate::importance::{Frees, Ranked, Register, compare_ranked};
use crate::job::GradingJob;
use crate::link::NewLink;
use crate::moving::MovedFrom;
use crate::outcome::Answer;
use crate::status::{DeferUntil, StatusKind, next_statuses};
use crate::together::{TogetherError, TogetherState, TogetherStep};

/// A decision with everything that is worked out from it and from the
/// other decisions, so that a screen needs no rules of its own. Every call
/// that answers with a decision answers with this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionView {
    /// The stored record.
    pub decision: Decision,
    /// The level to show now: the override when set, otherwise the rules'.
    pub level: Level,
    /// The level the rules give now, to show beside an override.
    pub computed_level: Level,
    /// What answering it frees, as numbers.
    pub frees: Frees,
    /// The same as one line: "Frees: 3 pull requests, 1 epic".
    pub frees_text: String,
    /// The letter of each graded option, worked out from its scores.
    /// Empty when there is no grading.
    pub letters: Vec<OptionLetter>,
    /// How the author's pick and the grader's pick compare.
    pub picks: PickAgreement,
    /// Why the grading may be out of date. Empty when it holds, and when
    /// there is none.
    pub stale: Vec<StaleReason>,
    /// The statuses it can move to from here, whoever asks.
    pub next_statuses: Vec<StatusKind>,
    /// Where deciding together stands. Only while colleagues are involved
    /// and it waits for its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub together: Option<TogetherView>,
}

/// Where a decision that is taken together stands, worked out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TogetherView {
    /// Where it stands.
    pub state: TogetherState,
    /// The parties who have not chosen yet.
    pub waiting_for: Vec<Login>,
    /// What making the final decision would record now. `None` while no
    /// party can.
    pub final_answer: Option<Answer>,
    /// The option an override can be asked for now: the grader's pick,
    /// when a party chose it and the grading holds. Only on a deadlock.
    pub can_override: Option<OptionId>,
    /// On a deadlock with no such option, why not, as one sentence.
    pub override_blocked: Option<String>,
}

impl TogetherView {
    /// The view of `decision` among the decisions in `register`.
    fn of(decision: &Decision, register: &Register<'_>) -> Option<Self> {
        let state = decision.together_state(decision.grading_holds(register))?;
        let (mut can_override, mut override_blocked) = (None, None);
        if state == TogetherState::Deadlock {
            let checked = match &decision.grading {
                None => Err(TogetherError::NotGraded),
                Some(grading) => {
                    let option = &grading.report.pick.option;
                    decision
                        .check_override(option, register)
                        .map(|()| option.clone())
                }
            };
            match checked {
                Ok(option) => can_override = Some(option),
                Err(why) => override_blocked = Some(sentence(&why)),
            }
        }
        Some(Self {
            state,
            waiting_for: decision.still_to_choose().into_iter().cloned().collect(),
            final_answer: decision.final_answer(state),
            can_override,
            override_blocked,
        })
    }
}

/// The letter of one option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionLetter {
    /// The option.
    pub option: OptionId,
    /// Its grade, A to F.
    pub letter: Letter,
}

impl DecisionView {
    /// Builds the view of `decision` among the decisions in `register`, as
    /// of `now`. Both stores build every view this way.
    pub fn of(decision: &Decision, register: &Register<'_>, now: DateTime<Utc>) -> Self {
        let frees = register.frees(&decision.id);
        let computed_level = register.computed_level(&decision.id, now);
        let level = decision
            .importance
            .overridden
            .as_ref()
            .map_or(computed_level, |overridden| overridden.level);
        let letters = decision.grading.as_ref().map_or_else(Vec::new, |grading| {
            grading
                .report
                .grades
                .iter()
                .map(|grade| OptionLetter {
                    option: grade.option.clone(),
                    letter: grade.letter(),
                })
                .collect()
        });
        // Nothing grades a decision again by itself, so an answer it must
        // agree with is shown here, with the decision's own reasons.
        let mut stale = decision.grading_stale_reasons();
        if let Some(grading) = &decision.grading {
            stale.extend(
                grading
                    .linked_answers_since(decision, register)
                    .into_iter()
                    .map(|decision| StaleReason::LinkedDecisionAnswered { decision }),
            );
        }
        Self {
            level,
            computed_level,
            frees_text: frees.sentence(),
            frees,
            letters,
            picks: decision.pick_agreement(),
            stale,
            next_statuses: next_statuses(&decision.status),
            together: TogetherView::of(decision, register),
            decision: decision.clone(),
        }
    }

    /// The decision with its place in an ordering, as this view holds it:
    /// the level and what it frees were worked out by the store that made
    /// the view. A program that holds views from two stores orders them
    /// together with [`compare_ranked`] through this.
    pub fn ranked(&self) -> Ranked<'_> {
        Ranked {
            decision: &self.decision,
            level: self.level,
            frees: self.frees,
        }
    }
}

/// The answer of every call that changes or reads one decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionResponse {
    /// The decision as it is now.
    pub decision: DecisionView,
}

/// Files a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDecisionRequest {
    /// Made up once per filing and sent again with every retry of it, so a
    /// retry never files a second decision.
    pub key: IdempotencyKey,
    /// The decision to file.
    pub filing: NewDecision,
    /// The T3 Code thread that files it for the caller, when an agent does.
    pub thread: Option<ThreadId>,
    /// Set when it is a copy of a decision that an agent moves here from
    /// its decider's computer. Kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<MovedFrom>,
}

/// The answer to a filing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDecisionResponse {
    /// The decision that was filed, or the one this key filed before.
    pub decision: DecisionView,
    /// True when this key had already filed it: nothing new was made.
    pub already_existed: bool,
}

/// Looks for decisions like the one about to be filed, so the same
/// question is not filed twice. Sent as a query string.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindDecisionsQuery {
    /// Words to look for in questions, options and reasons.
    pub text: String,
    /// Only decisions about this repository.
    pub project: Option<Repo>,
    /// Only decisions for this decider.
    pub decider: Option<Login>,
    /// Also look among decisions that are answered or closed. Defaults to
    /// true: a question answered last month should not be asked again.
    pub include_closed: Option<bool>,
    /// The most matches to return.
    pub limit: Option<u32>,
}

/// The decisions that match, best match first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindDecisionsResponse {
    /// The matches.
    pub decisions: Vec<DecisionView>,
}

/// Lists decisions. Sent as a query string. Answers with a
/// [`crate::api::Page`] of [`DecisionView`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDecisionsQuery {
    /// Only decisions for this decider.
    pub decider: Option<Login>,
    /// Only decisions that wait on this person now, as decider or not
    /// ([`Decision::waits_on`]): "Needs me". A service from before
    /// colleagues could be involved does not know it and answers as if it
    /// were not there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_on: Option<Login>,
    /// Only decisions in one of these statuses, written with commas:
    /// `needsYou,grading`.
    pub status: Option<StatusFilter>,
    /// Only decisions about this repository.
    pub project: Option<Repo>,
    /// Only decisions whose text has these words.
    pub text: Option<String>,
    /// The order of the rows. Importance order when not given.
    pub order: Option<ListOrder>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// The order of a list of decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListOrder {
    /// As "Needs me" orders them: the team's decisions before the
    /// local ones, then the higher level, then the lower number.
    #[default]
    Importance,
    /// Most recently changed first.
    Recent,
    /// The ones that free the most first: the most work items held up
    /// ([`crate::importance::Frees::work_items`]), then as "Needs me"
    /// orders them. "Decide these first" on the Goals screen is the first
    /// few open decisions in this order.
    Frees,
}

impl ListOrder {
    /// Compares two views as a list in this order holds them: for
    /// importance, exactly as "Needs me" does ([`compare_ranked`]: the
    /// team's before the local ones, then the level, then the
    /// number); for recent, the one changed last first; for frees, the one
    /// that frees more work first, then as importance. The id settles what
    /// is still equal. A program that merges lists from two stores uses this, so
    /// the merged list has the order each store's own list has.
    pub fn compare(self, a: &DecisionView, b: &DecisionView) -> Ordering {
        match self {
            ListOrder::Importance => compare_ranked(&a.ranked(), &b.ranked()),
            ListOrder::Frees => b
                .frees
                .work_items()
                .cmp(&a.frees.work_items())
                .then_with(|| compare_ranked(&a.ranked(), &b.ranked())),
            ListOrder::Recent => b
                .decision
                .updated_at
                .cmp(&a.decision.updated_at)
                .then_with(|| b.decision.id.number().cmp(&a.decision.id.number()))
                .then_with(|| a.decision.id.cmp(&b.decision.id)),
        }
    }
}

/// A set of statuses, written as one string with commas so that it fits in
/// a query string: `needsYou,grading`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusFilter(pub Vec<StatusKind>);

impl StatusFilter {
    /// The statuses in which a decision still waits for its answer.
    pub fn open() -> Self {
        Self(
            StatusKind::ALL
                .into_iter()
                .filter(|kind| kind.is_open())
                .collect(),
        )
    }

    /// True when a decision in a status of this kind passes the filter.
    pub fn allows(&self, kind: StatusKind) -> bool {
        self.0.contains(&kind)
    }

    /// Reads the comma form. Spaces around names are ignored, and so are
    /// empty names. An unknown name is an error that says which.
    pub fn parse(text: &str) -> Result<Self, String> {
        text.split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| {
                StatusKind::from_key(name).ok_or_else(|| format!("\"{name}\" is not a status"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }
}

impl fmt::Display for StatusFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, kind) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(",")?;
            }
            f.write_str(kind.key())?;
        }
        Ok(())
    }
}

impl Serialize for StatusFilter {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for StatusFilter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(D::Error::custom)
    }
}

/// Changes fields of a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDecisionRequest {
    /// The version the changes were made against.
    pub expected_version: u64,
    /// The fields to set. All are applied, or none.
    pub changes: Vec<FieldChange>,
}

/// Adds an option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddOptionRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// The option to add. Who added it is set by the store.
    pub option: DecisionOption,
}

/// Replaces an option. Its id must be the one in the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditOptionRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// The option as it should be.
    pub option: DecisionOption,
}

/// The version an edit was made against, for calls that send nothing
/// else. Sent as a query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionQuery {
    /// The version the change was made against.
    pub expected_version: u64,
}

/// Adds a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddLinkRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// The link to add.
    pub link: NewLink,
}

/// The answer to adding a link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddLinkResponse {
    /// The decision as it is now.
    pub decision: DecisionView,
    /// The id the new link got.
    pub link: LinkId,
}

/// Hands in a grading that did not come from a job (a job hands its
/// grading in by completing: see [`crate::api::CompleteJobRequest`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitGradingRequest {
    /// What the grader returned.
    pub report: GradingReport,
    /// The model that graded.
    pub model: String,
    /// How hard it worked.
    pub effort: GradingEffort,
    /// The "read at" list the grader was given.
    pub read_at: Vec<ReadAt>,
    /// The T3 Code thread that produced it.
    pub thread: ThreadId,
}

/// Asks for a decision to be graded again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegradeRequest {
    /// Why, for the history.
    pub reason: Option<String>,
}

/// The answer to asking for a regrade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegradeResponse {
    /// The decision, now back in grading.
    pub decision: DecisionView,
    /// The job that was queued for it.
    pub job: GradingJob,
}

/// Cancels the grading that waits for a computer, so that no computer
/// takes it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelGradingRequest {
    /// Why, for the history.
    pub reason: Option<String>,
}

/// Asks what an answer would run, without recording anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPlanRequest {
    /// The answer being considered.
    pub answer: Answer,
    /// The note that would go with it.
    pub note: Option<String>,
}

/// What an answer would run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanResponse {
    /// The actions.
    pub plan: ActionPlan,
    /// The one line to show: "Choosing B messages 1 thread and starts 2
    /// new threads."
    pub summary: String,
}

/// Records the decider's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordOutcomeRequest {
    /// The version the decider was looking at.
    pub expected_version: u64,
    /// The answer.
    pub answer: Answer,
    /// The decider's note.
    pub note: Option<String>,
    /// What the decider wrote that gave this answer, when an agent records
    /// it for them. An agent has to give it, and it is kept only for a call
    /// from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_said: Option<String>,
    /// The T3 Code thread that records it for the caller, when an agent
    /// does. It is kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// True for "not sure, trusting AI grading": `answer` must then be
    /// the option the decision's grader picked, and the outcome keeps the
    /// mark. A program from before this does not send it.
    #[serde(default)]
    pub trusted_grading: bool,
}

/// The answer to recording an outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordOutcomeResponse {
    /// The decision, now decided.
    pub decision: DecisionView,
    /// The actions the answer planned. Each awaits confirmation; nothing
    /// runs until the decider confirms.
    pub actions: Vec<Action>,
    /// The one line that describes them.
    pub summary: String,
}

/// Makes one step of deciding with colleagues. In JSON the step's own
/// fields sit beside `expectedVersion`:
/// `{"expectedVersion":4,"step":"involve","login":"ana"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideTogetherRequest {
    /// The version the caller was looking at.
    pub expected_version: u64,
    /// The step.
    #[serde(flatten)]
    pub step: TogetherStep,
}

/// The answer to one step of deciding with colleagues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideTogetherResponse {
    /// The decision as it is now.
    pub decision: DecisionView,
    /// The actions the final decision planned, awaiting confirmation.
    /// Empty after any other step.
    pub actions: Vec<Action>,
    /// The one line that describes them. `None` after any other step.
    pub summary: Option<String>,
}

/// Puts a decision aside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// What it waits for.
    pub until: DeferUntil,
}

/// Brings a deferred decision back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeRequest {
    /// The version the change was made against.
    pub expected_version: u64,
}

/// Withdraws a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// Why, for the history. An agent has to give one.
    pub reason: Option<String>,
    /// The T3 Code thread that closes it for the caller, when an agent
    /// does. It is kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// Says another decision took this one's place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// The decision that replaces it.
    pub by: DecisionId,
    /// Why, for the history. An agent has to give one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The T3 Code thread that closes it for the caller, when an agent
    /// does. It is kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// Changes who can read a decision of the team's register: the whole team,
/// or its readers only. Only its decider may, and never an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeTypeRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// Who can read it from now on: `team` or `restricted`.
    pub visibility: Visibility,
}

/// Marks a decision as one an agent should have taken itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotADecisionRequest {
    /// The version the change was made against.
    pub expected_version: u64,
    /// Why. Kept as guidance for agents and the sweeper. An agent has to
    /// give one.
    pub reason: Option<String>,
    /// The T3 Code thread that closes it for the caller, when an agent
    /// does. It is kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::LevelOverride;
    use crate::link::LinkTarget;
    use crate::status::Status;
    use crate::testing::{at, decision, graded, link_id, login, option, repo};

    #[test]
    fn should_build_a_view_with_everything_worked_out() {
        let mut record = graded(decision(1));
        record.status = Status::NeedsYou;
        for number in [5, 6] {
            let id = record.next_link_id();
            record.links.push(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), number))
                    .into_link(id, login("ana")),
            );
        }
        let all = [record.clone()];
        let view = DecisionView::of(&record, &Register::new(&all), at(0));
        assert_eq!(view.decision, record);
        assert_eq!(view.level, Level::High);
        assert_eq!(view.computed_level, Level::High);
        assert_eq!(view.frees.pull_requests, 2);
        assert_eq!(view.frees_text, "Frees: 2 pull requests");
        assert_eq!(view.picks, PickAgreement::Disagree);
        assert_eq!(view.stale, Vec::new());
        assert_eq!(view.letters.len(), 2);
        assert_eq!(
            view.letters[0].letter,
            record.grading.as_ref().unwrap().report.grades[0].letter()
        );
        assert!(view.next_statuses.contains(&StatusKind::Decided));
    }

    #[test]
    fn should_show_the_override_and_keep_the_rules_level_beside_it() {
        let mut record = decision(1);
        record.importance.overridden = Some(LevelOverride {
            level: Level::Critical,
            by: login("sam"),
            at: at(0),
        });
        let all = [record.clone()];
        let view = DecisionView::of(&record, &Register::new(&all), at(0));
        assert_eq!(view.level, Level::Critical);
        assert_eq!(view.computed_level, Level::Low);
        assert_eq!(view.picks, PickAgreement::NotGraded);
        assert!(view.letters.is_empty());
    }

    #[test]
    fn should_say_when_the_grading_is_out_of_date() {
        let mut record = graded(decision(1));
        record.options.push(option("C"));
        let all = [record.clone()];
        let view = DecisionView::of(&record, &Register::new(&all), at(0));
        assert_eq!(
            view.stale,
            vec![StaleReason::OptionNotGraded {
                option: crate::testing::option_id("C")
            }]
        );
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["stale"][0]["reason"], "optionNotGraded");
        assert_eq!(json["letters"][0]["option"], "A");
        assert!(json["freesText"].is_string());
        assert!(json["nextStatuses"].is_array());
    }

    #[test]
    fn should_say_when_a_decision_it_must_agree_with_was_answered_after_the_grading() {
        // Graded at minute 10; the decision it must agree with is answered
        // before that, then after.
        let mut record = graded(decision(1));
        record.status = Status::NeedsYou;
        let mut other = decision(2);
        other.linked_decisions = vec![record.id.clone()];
        other.status = Status::Decided;
        let answered = |minute| crate::outcome::Outcome {
            answer: Answer::option(crate::testing::option_id("A")),
            note: None,
            decided_by: login("sam"),
            decided_at: at(minute),
            recorded_by_agent: None,
            trusted_grading: false,
        };
        other.outcome = Some(answered(5));
        let all = [record.clone(), other.clone()];
        assert!(
            DecisionView::of(&record, &Register::new(&all), at(20))
                .stale
                .is_empty()
        );

        other.outcome = Some(answered(15));
        let all = [record.clone(), other.clone()];
        let view = DecisionView::of(&record, &Register::new(&all), at(20));
        assert_eq!(
            view.stale,
            vec![StaleReason::LinkedDecisionAnswered {
                decision: other.id.clone()
            }]
        );
        assert_eq!(
            view.stale[0].describe(),
            format!(
                "{}, which this one must agree with, was answered after the grading.",
                other.id
            )
        );
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["stale"][0]["reason"], "linkedDecisionAnswered");
        assert_eq!(json["stale"][0]["decision"], other.id.as_str());
    }

    #[test]
    fn should_order_views_from_two_stores_as_each_store_orders_its_own() {
        // A team decision that frees two pull requests, and a local
        // one that frees nothing, has the lower number and was filed first.
        let mut team = decision(2);
        team.status = Status::NeedsYou;
        for number in [5, 6] {
            let id = team.next_link_id();
            team.links.push(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), number))
                    .into_link(id, login("ana")),
            );
        }
        team.updated_at = at(10);
        let mut kept_local = decision(1);
        kept_local.id = DecisionId::local(1);
        kept_local.visibility = crate::decision::Visibility::Local;
        kept_local.status = Status::NeedsYou;
        kept_local.updated_at = at(20);
        let team_store = [team.clone()];
        let local_store = [kept_local.clone()];
        let team_view = DecisionView::of(&team, &Register::new(&team_store), at(30));
        let local_view = DecisionView::of(&kept_local, &Register::new(&local_store), at(30));

        assert_eq!(team_view.ranked().level, Level::High);
        assert_eq!(team_view.ranked().frees.pull_requests, 2);
        // Importance: the team's first.
        assert_eq!(
            ListOrder::Importance.compare(&team_view, &local_view),
            Ordering::Less
        );
        assert_eq!(
            ListOrder::Importance.compare(&local_view, &team_view),
            Ordering::Greater
        );
        // And still so when the local one has the higher level.
        let mut raised = local_view.clone();
        raised.level = Level::Critical;
        assert_eq!(
            ListOrder::Importance.compare(&team_view, &raised),
            Ordering::Less
        );
        // Frees: what frees more first, in whichever store it is.
        let mut freeing = local_view.clone();
        freeing.frees.pull_requests = 3;
        assert_eq!(
            ListOrder::Frees.compare(&freeing, &team_view),
            Ordering::Less
        );
        // Recent: the one changed last first.
        assert_eq!(
            ListOrder::Recent.compare(&local_view, &team_view),
            Ordering::Less
        );
        // Never equal for two different decisions, so a merge is stable.
        let mut twin = local_view.clone();
        twin.decision.id = DecisionId::service(1);
        assert_ne!(
            ListOrder::Recent.compare(&local_view, &twin),
            Ordering::Equal
        );
        assert_ne!(
            ListOrder::Importance.compare(&local_view, &twin),
            Ordering::Equal
        );
        assert_eq!(
            ListOrder::Importance.compare(&local_view, &local_view),
            Ordering::Equal
        );
        assert_ne!(
            ListOrder::Frees.compare(&local_view, &twin),
            Ordering::Equal
        );
    }

    #[test]
    fn should_put_what_frees_the_most_first_then_the_order_of_needs_me() {
        // One due tomorrow (critical, frees nothing) and one that holds up
        // three pull requests (high).
        let mut soon = decision(1);
        soon.status = Status::NeedsYou;
        soon.due_at = Some(at(30) + chrono::Duration::days(1));
        let mut blocking = decision(2);
        blocking.status = Status::NeedsYou;
        for number in [5, 6, 7] {
            let id = blocking.next_link_id();
            blocking.links.push(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), number))
                    .into_link(id, login("ana")),
            );
        }
        let mut quiet = decision(3);
        quiet.status = Status::NeedsYou;
        let store = [soon.clone(), blocking.clone(), quiet.clone()];
        let register = Register::new(&store);
        let mut views: Vec<DecisionView> = store
            .iter()
            .map(|d| DecisionView::of(d, &register, at(30)))
            .collect();
        views.sort_by(|a, b| ListOrder::Importance.compare(a, b));
        let ids = |views: &[DecisionView]| -> Vec<String> {
            views.iter().map(|v| v.decision.id.to_string()).collect()
        };
        assert_eq!(ids(&views), ["D-1", "D-2", "D-3"]);
        views.sort_by(|a, b| ListOrder::Frees.compare(a, b));
        // What frees the most first; the rest as Needs me orders them.
        assert_eq!(ids(&views), ["D-2", "D-1", "D-3"]);
        assert_eq!(
            serde_json::to_string(&ListOrder::Frees).unwrap(),
            "\"frees\""
        );
    }

    #[test]
    fn should_write_a_status_filter_with_commas() {
        let filter = StatusFilter(vec![StatusKind::NeedsYou, StatusKind::Grading]);
        assert_eq!(
            serde_json::to_string(&filter).unwrap(),
            "\"needsYou,grading\""
        );
        assert_eq!(
            serde_json::from_str::<StatusFilter>("\"needsYou, grading,\"").unwrap(),
            filter
        );
        assert_eq!(
            serde_json::from_str::<StatusFilter>("\"\"").unwrap(),
            StatusFilter(Vec::new())
        );
        let error = serde_json::from_str::<StatusFilter>("\"needsYou,soon\"").unwrap_err();
        assert!(error.to_string().contains("\"soon\" is not a status"));
        assert!(filter.allows(StatusKind::Grading));
        assert!(!filter.allows(StatusKind::Done));
    }

    #[test]
    fn should_know_the_open_statuses() {
        assert_eq!(
            StatusFilter::open().to_string(),
            "draft,grading,needsYou,deferred"
        );
    }

    #[test]
    fn should_read_a_filing_request() {
        let request: FileDecisionRequest = serde_json::from_value(serde_json::json!({
            "key": "filing-2026-12-16-001",
            "thread": "thr_1",
            "filing": serde_json::to_value(crate::testing::filing()).unwrap(),
        }))
        .unwrap();
        assert_eq!(request.filing, crate::testing::filing());
        assert_eq!(request.thread.unwrap().as_str(), "thr_1");
        // A key that is too short is refused when the request is read.
        assert!(
            serde_json::from_value::<FileDecisionRequest>(serde_json::json!({
                "key": "short",
                "filing": serde_json::to_value(crate::testing::filing()).unwrap(),
            }))
            .is_err()
        );
    }

    #[test]
    fn should_write_an_update_as_a_version_and_a_list_of_changes() {
        let request = UpdateDecisionRequest {
            expected_version: 4,
            changes: vec![
                FieldChange::Question("Which host?".to_owned()),
                FieldChange::DueAt(None),
            ],
        };
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            serde_json::json!({
                "expectedVersion": 4,
                "changes": [
                    {"field": "question", "value": "Which host?"},
                    {"field": "dueAt", "value": null}
                ]
            })
        );
    }

    #[test]
    fn should_keep_the_answer_to_adding_a_link_complete() {
        let record = decision(1);
        let all = [record.clone()];
        let response = AddLinkResponse {
            decision: DecisionView::of(&record, &Register::new(&all), at(0)),
            link: link_id("3"),
        };
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["link"], "3");
        assert_eq!(json["decision"]["decision"]["id"], "D-1");
        assert_eq!(
            serde_json::from_value::<AddLinkResponse>(json).unwrap(),
            response
        );
    }

    #[test]
    fn should_read_a_close_from_before_agents_could_send_one() {
        // What an app from before sends: no thread, and no reason for a
        // replacement.
        let withdraw: WithdrawRequest =
            serde_json::from_str(r#"{"expectedVersion":3,"reason":null}"#).unwrap();
        assert_eq!(withdraw.thread, None);
        let marked: NotADecisionRequest =
            serde_json::from_str(r#"{"expectedVersion":3,"reason":"Its own call."}"#).unwrap();
        assert_eq!(marked.thread, None);
        let replace: ReplaceRequest =
            serde_json::from_str(r#"{"expectedVersion":3,"by":"D-7"}"#).unwrap();
        assert_eq!(
            (replace.reason.clone(), replace.thread.clone()),
            (None, None)
        );
        // And what is not given is not sent, so an older service reads it.
        assert_eq!(
            serde_json::to_string(&replace).unwrap(),
            r#"{"expectedVersion":3,"by":"D-7"}"#
        );
        // The version is never optional.
        assert!(serde_json::from_str::<WithdrawRequest>(r#"{"reason":"Old."}"#).is_err());
    }
}
