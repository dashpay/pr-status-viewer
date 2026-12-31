//! Why an epic slipped: what is tied to it that was missed, is at risk or
//! held it up, and what happened, in time order. Worked out from the
//! records and the time each time, never stored.
//!
//! What is tied to an epic is what [`super::way`] counts, open or not: the
//! decisions, questions and expectations joined to it or naming its GitHub
//! issue. A withdrawn expectation is left out. Beneath each expectation
//! tied to it are its sub-expectations, followed as
//! [`Tree::trace`](crate::expectation::Tree::trace) follows them.
//!
//! - The level ([`SlipLevel`]): how the epic stands by those expectations.
//! - The causes ([`SlipCause`]), the earliest first: where it slipped
//!   first (the bottom of each trace), and the decisions that held it up
//!   (named as a cause, answered after the day they were needed by, or
//!   still open past it). A date the two agreed to move is never a cause.
//! - Who waits on whose answer now ([`SlipWait`]), the longest wait first.
//! - What happened ([`SlipEvent`]), oldest first: every date that moved,
//!   by how much and who moved it, every date that passed before it was
//!   met, deliveries, refusals and what was said about why, and the
//!   decisions that were needed and answered.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

use super::way::{decision_is_tied, expectation_is_tied, question_is_tied};
use super::{Epic, Item};
use crate::decision::Decision;
use crate::expectation::{
    About, Cause, Expectation, Party, Standing, State, StepKind, TraceStep, Tree, Trouble,
};
use crate::ids::{DecisionId, ExpectationId, Login};
use crate::limits::{MAX_SLIP_EVENTS, MAX_TRACE_DEPTH};
use crate::question::Question;

/// How an epic stands by the expectations tied to it.
// No doc comments on the variants: see `Level`. `SlipLevel::label` and
// `SlipLevel::sentence` say what each means.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SlipLevel {
    Late,
    AtRisk,
    MetLate,
    OnTrack,
    NoDates,
}

impl SlipLevel {
    /// The words on the pill.
    pub fn label(self) -> &'static str {
        match self {
            SlipLevel::Late => "Late",
            SlipLevel::AtRisk => "At risk",
            SlipLevel::MetLate => "Met late",
            SlipLevel::OnTrack => "On track",
            SlipLevel::NoDates => "No dates",
        }
    }

    /// What the level means, as one sentence beside the pill.
    pub fn sentence(self) -> &'static str {
        match self {
            SlipLevel::Late => "Something tied to it is late or was not met.",
            SlipLevel::AtRisk => "Something it depends on is in trouble.",
            SlipLevel::MetLate => "Something tied to it slipped, and was met or answered late.",
            SlipLevel::OnTrack => "Nothing tied to it is late or at risk.",
            SlipLevel::NoDates => "No expectation with a date is tied to it.",
        }
    }
}

/// Why an epic is late or at risk, to be read in a minute: the causes
/// first, then who waits on whom, then what happened in time order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicSlip {
    /// How the epic stands by the expectations tied to it.
    pub level: SlipLevel,
    /// Where it slipped first and what held it up, the earliest first.
    pub causes: Vec<SlipCause>,
    /// Who waits on whose answer now, the longest wait first.
    pub waits: Vec<SlipWait>,
    /// What happened, oldest first.
    pub events: Vec<SlipEvent>,
    /// Every expectation the causes, the waits and the events name: those
    /// tied to the epic in the order filed, each followed by the
    /// sub-expectations in trouble beneath it as its trace lists them,
    /// then those that are here only because they wait on an answer.
    pub expectations: Vec<SlipExpectation>,
    /// The decisions in its way or that held it up, in the order filed.
    pub decisions: Vec<SlipDecision>,
    /// True when a chain goes deeper than the trace follows, or when the
    /// oldest events were left out because there were more than
    /// [`MAX_SLIP_EVENTS`].
    pub truncated: bool,
}

/// One cause of the slip. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SlipCause {
    /// An expectation where it slipped first: in trouble, with nothing in
    /// trouble beneath it.
    Expectation {
        /// That expectation.
        expectation: ExpectationId,
        /// When it slipped: the start of the day after its date (UTC), the
        /// time it was declined, or the time its date went past the one it
        /// serves.
        at: DateTime<Utc>,
        /// From the expectation tied to the epic down to this one, each
        /// one served by the next: who waited on whom.
        chain: Vec<ExpectationId>,
    },
    /// A decision that held it up: named as a cause, answered after the
    /// day it was needed by, or still open past it.
    Decision {
        /// That decision.
        decision: DecisionId,
        /// When it held it up: the start of the day after it was needed by
        /// (UTC), or when it was first named as a cause.
        at: DateTime<Utc>,
    },
}

impl SlipCause {
    /// When it slipped.
    pub fn at(&self) -> DateTime<Utc> {
        match self {
            SlipCause::Expectation { at, .. } | SlipCause::Decision { at, .. } => *at,
        }
    }

    /// Expectations before decisions at the same time, then by number.
    fn rank(&self) -> (u8, u64) {
        match self {
            SlipCause::Expectation { expectation, .. } => (0, expectation.number()),
            SlipCause::Decision { decision, .. } => (1, decision.number()),
        }
    }
}

/// One expectation, as the story of a slip names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlipExpectation {
    /// The expectation.
    pub id: ExpectationId,
    /// What is expected.
    pub what: String,
    /// Who expects it.
    pub expected_by: Login,
    /// Who it is expected of.
    pub expected_of: Party,
    /// The expectation it serves, when it is a sub-expectation.
    pub parent: Option<ExpectationId>,
    /// True when it is tied to the epic itself, not only beneath one that
    /// is.
    pub tied: bool,
    /// The date in force.
    pub due: NaiveDate,
    /// The date first asked for.
    pub first_due: NaiveDate,
    /// How it is doing today, its sub-expectations taken into account.
    pub standing: Standing,
    /// By how many days it is or was late, when it is.
    pub days_late: Option<i64>,
    /// What is wrong with it, seen from the expectation it serves; for
    /// one tied to the epic, by itself.
    pub troubles: Vec<Trouble>,
}

/// One decision in an epic's way or that held it up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlipDecision {
    /// The decision.
    pub id: DecisionId,
    /// Its question.
    pub question: String,
    /// The one person whose call it is.
    pub decider: Login,
    /// True while it still waits for its answer.
    pub open: bool,
    /// True when it is in the epic's way now: open, and joined to the
    /// epic or blocking its GitHub issue.
    pub in_the_way: bool,
    /// The expectations whose explanation named it as the cause, in the
    /// order they are listed.
    pub named_by: Vec<ExpectationId>,
    /// When an answer was needed by, when there is a date.
    pub needed_by: Option<DateTime<Utc>>,
    /// When it was answered, once it was.
    pub decided_at: Option<DateTime<Utc>>,
    /// By how many days it was answered after the day it was needed by,
    /// or has been open past it. `None` when it was not late.
    pub days_late: Option<i64>,
}

/// Someone who waits on someone else's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlipWait {
    /// What waits: an expectation, a question or a decision.
    pub about: Item,
    /// What it says: the expectation's sentence, the question, or the
    /// decision's question.
    pub what: String,
    /// Whose answer it waits on.
    pub on: Login,
    /// Who waits for it: the other side of the expectation or the
    /// question. `None` for a decision, which the epic waits on.
    pub by: Option<Login>,
    /// Since when.
    pub since: DateTime<Utc>,
    /// True when the answer is overdue: an expectation or a question that
    /// has waited longer than its side has to respond, a decision past the
    /// day it was needed by.
    pub overdue: bool,
}

/// One thing that happened. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SlipEvent {
    /// The date in force of an expectation moved.
    DateMoved {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who put the new date in force: whoever accepted the date that
        /// was offered, or asked again with another.
        by: Login,
        /// Who offered the new date, when the other side offered it.
        offered_by: Option<Login>,
        /// The date before.
        from: NaiveDate,
        /// The date after.
        to: NaiveDate,
        /// By how many days: above zero when it moved later.
        days: i64,
        /// True when the two had agreed on the date before.
        agreed: bool,
        /// Why, as whoever offered or asked for the new date wrote it.
        reason: Option<String>,
    },
    /// The date of an expectation passed before it was met.
    DatePassed {
        /// The expectation.
        expectation: ExpectationId,
        /// The start of the day after its date (UTC).
        at: DateTime<Utc>,
        /// The date that passed.
        due: NaiveDate,
        /// True when the two had agreed on it.
        agreed: bool,
    },
    /// Whoever an expectation was asked of declined it.
    Declined {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who declined.
        by: Login,
        /// Why.
        reason: Option<String>,
    },
    /// An expectation was reported done.
    Delivered {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who reported it.
        by: Login,
        /// By how many days after the date then in force, when after it.
        days_late: Option<i64>,
    },
    /// A report that it was done was turned down.
    NotYet {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who turned it down.
        by: Login,
        /// What was missing.
        reason: Option<String>,
    },
    /// An expectation was confirmed as met.
    Met {
        /// The expectation.
        expectation: ExpectationId,
        /// When it was confirmed.
        at: DateTime<Utc>,
        /// Who confirmed it.
        by: Login,
        /// The day it counts as met.
        on: NaiveDate,
        /// By how many days after its date, when after it.
        days_late: Option<i64>,
    },
    /// An expectation was closed as not met.
    NotMet {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who closed it.
        by: Login,
        /// What they wrote.
        note: Option<String>,
    },
    /// Whoever an expectation is expected of said why it is late.
    Explained {
        /// The expectation.
        expectation: ExpectationId,
        /// When.
        at: DateTime<Utc>,
        /// Who said it.
        by: Login,
        /// What they said.
        note: String,
        /// What they named as the cause, when they named one.
        because: Option<Cause>,
    },
    /// The day a decision was needed by passed with no answer.
    DecisionLate {
        /// The decision.
        decision: DecisionId,
        /// The start of the day after it was needed by (UTC).
        at: DateTime<Utc>,
        /// When an answer was needed by.
        needed_by: DateTime<Utc>,
    },
    /// A decision was answered.
    Decided {
        /// The decision.
        decision: DecisionId,
        /// When.
        at: DateTime<Utc>,
        /// Who decided.
        by: Login,
        /// By how many days after the day it was needed by, when after it.
        days_late: Option<i64>,
    },
}

impl SlipEvent {
    /// When it happened.
    pub fn at(&self) -> DateTime<Utc> {
        match self {
            SlipEvent::DateMoved { at, .. }
            | SlipEvent::DatePassed { at, .. }
            | SlipEvent::Declined { at, .. }
            | SlipEvent::Delivered { at, .. }
            | SlipEvent::NotYet { at, .. }
            | SlipEvent::Met { at, .. }
            | SlipEvent::NotMet { at, .. }
            | SlipEvent::Explained { at, .. }
            | SlipEvent::DecisionLate { at, .. }
            | SlipEvent::Decided { at, .. } => *at,
        }
    }
}

/// The start of the day after `day`, in UTC: when something due that day
/// is late.
fn day_after(day: NaiveDate) -> DateTime<Utc> {
    day.succ_opt()
        .unwrap_or(day)
        .and_time(NaiveTime::MIN)
        .and_utc()
}

/// By how many whole days `day` is after `due`, when it is.
fn late_by(due: NaiveDate, day: NaiveDate) -> Option<i64> {
    let days = (day - due).num_days();
    (days >= 1).then_some(days)
}

/// When the date in force of `expectation` was last set: by the
/// proposal, by asking again, or by accepting a date that was offered.
fn date_set_at(expectation: &Expectation) -> DateTime<Utc> {
    expectation
        .exchange
        .iter()
        .rev()
        .find(|step| matches!(step.kind, StepKind::Proposed | StepKind::Accepted))
        .map_or(expectation.created_at, |step| step.at)
}

/// When `expectation` slipped, by the troubles that are a risk: the
/// earliest of them. `first_passed` is the first of its dates that passed
/// before it was met (`expectation_events`): one that is late now slipped
/// when its first date went by, though that date was moved since.
fn slipped_at(
    expectation: &Expectation,
    troubles: &[Trouble],
    parent: Option<&Expectation>,
    first_passed: Option<NaiveDate>,
) -> DateTime<Utc> {
    troubles
        .iter()
        .filter_map(|trouble| match trouble {
            Trouble::Late | Trouble::NotMet | Trouble::MetLate | Trouble::NeverAgreed => Some(
                day_after(first_passed.map_or(expectation.due, |day| day.min(expectation.due))),
            ),
            Trouble::Declined => Some(
                expectation
                    .exchange
                    .iter()
                    .rev()
                    .find(|step| step.kind == StepKind::Declined)
                    .map_or(expectation.updated_at, |step| step.at),
            ),
            Trouble::DueAfterParent => {
                parent.map(|parent| date_set_at(expectation).max(date_set_at(parent)))
            }
            Trouble::DateMoved => None,
        })
        .min()
        .unwrap_or(expectation.updated_at)
}

/// True when an expectation above `expectation` is tied to the epic too.
fn has_tied_ancestor(
    expectation: &Expectation,
    tree: &Tree<'_>,
    tied: &HashSet<&ExpectationId>,
) -> bool {
    let mut depth = 0;
    let mut at = expectation.parent.as_ref();
    while let Some(parent) = at
        && depth < MAX_TRACE_DEPTH
    {
        if tied.contains(parent) {
            return true;
        }
        at = tree.get(parent).and_then(|above| above.parent.as_ref());
        depth += 1;
    }
    false
}

/// From `root` down to `cause`, following the parents up from `cause`.
fn chain(tree: &Tree<'_>, root: &ExpectationId, cause: &ExpectationId) -> Vec<ExpectationId> {
    let mut chain = vec![cause.clone()];
    let mut at = cause.clone();
    while &at != root && chain.len() <= MAX_TRACE_DEPTH {
        let Some(parent) = tree.get(&at).and_then(|e| e.parent.clone()) else {
            break;
        };
        chain.push(parent.clone());
        at = parent;
    }
    chain.reverse();
    chain
}

/// Everything below `root`, down to the depth a trace follows, `root`
/// first. A withdrawn one is walked through, as the trace walks through
/// it: what was asked beneath it may still be open. It waits on nobody,
/// so it adds no wait itself.
fn below<'a>(tree: &Tree<'a>, root: &'a Expectation) -> Vec<&'a Expectation> {
    let mut found = vec![root];
    let mut seen: HashSet<&ExpectationId> = HashSet::from([&root.id]);
    let mut next = 0;
    while next < found.len() {
        let at = found[next];
        next += 1;
        if tree.depth(&at.id).saturating_sub(tree.depth(&root.id)) + 1 >= MAX_TRACE_DEPTH {
            continue;
        }
        for child in tree.children(&at.id) {
            if seen.insert(&child.id) {
                found.push(child);
            }
        }
    }
    found
}

/// What happened to `expectation`, read from its exchange: every date
/// that moved, every date that passed before it was met, and every
/// delivery, refusal and explanation. `troubles` are its troubles today.
/// Returns the first of its dates that passed before it was met.
fn expectation_events(
    expectation: &Expectation,
    troubles: &[Trouble],
    events: &mut Vec<SlipEvent>,
) -> Option<NaiveDate> {
    let id = &expectation.id;
    let mut due: Option<NaiveDate> = None;
    let mut agreed = false;
    // The date in force when its day ended, and whether it was agreed then.
    let mut ended: Option<(NaiveDate, bool)> = None;
    let mut offer: Option<(&Login, Option<&String>)> = None;
    let mut delivered: Option<NaiveDate> = None;
    let mut passed: Vec<NaiveDate> = Vec::new();
    let agreed_when_it_ended = |day: NaiveDate, ended: Option<(NaiveDate, bool)>, now: bool| {
        ended
            .filter(|(ended_day, _)| *ended_day == day)
            .map_or(now, |(_, agreed)| agreed)
    };

    // A date that is replaced after its day is over passed before it was
    // met, agreed or not as it was when its day ended.
    let mut moved = |from: NaiveDate,
                     to: NaiveDate,
                     at: DateTime<Utc>,
                     by: &Login,
                     offered_by: Option<&Login>,
                     reason: Option<&String>,
                     (agreed, agreed_then): (bool, bool),
                     events: &mut Vec<SlipEvent>| {
        if at.date_naive() > from && !passed.contains(&from) {
            passed.push(from);
            events.push(SlipEvent::DatePassed {
                expectation: id.clone(),
                at: day_after(from),
                due: from,
                agreed: agreed_then,
            });
        }
        events.push(SlipEvent::DateMoved {
            expectation: id.clone(),
            at,
            by: by.clone(),
            offered_by: offered_by.cloned(),
            from,
            to,
            days: (to - from).num_days(),
            agreed,
            reason: reason.cloned(),
        });
    };

    for step in &expectation.exchange {
        if let Some(day) = due
            && step.at.date_naive() > day
            && ended.is_none_or(|(ended_day, _)| ended_day != day)
        {
            ended = Some((day, agreed));
        }
        match step.kind {
            StepKind::Proposed => {
                let asked = step.due.unwrap_or(expectation.first_due);
                if let Some(from) = due
                    && from != asked
                {
                    moved(
                        from,
                        asked,
                        step.at,
                        &step.by,
                        None,
                        step.note.as_ref(),
                        (agreed, agreed_when_it_ended(from, ended, agreed)),
                        events,
                    );
                }
                due = Some(asked);
                agreed = false;
                offer = None;
            }
            StepKind::Countered => offer = Some((&step.by, step.note.as_ref())),
            StepKind::Accepted => {
                let to = step.due.or(due).unwrap_or(expectation.due);
                if let Some(from) = due
                    && from != to
                {
                    moved(
                        from,
                        to,
                        step.at,
                        &step.by,
                        offer.map(|(by, _)| by),
                        offer.and_then(|(_, reason)| reason),
                        (agreed, agreed_when_it_ended(from, ended, agreed)),
                        events,
                    );
                }
                due = Some(to);
                agreed = true;
                offer = None;
            }
            StepKind::Agreed => agreed = true,
            StepKind::Held => offer = None,
            StepKind::Declined => {
                agreed = false;
                events.push(SlipEvent::Declined {
                    expectation: id.clone(),
                    at: step.at,
                    by: step.by.clone(),
                    reason: step.note.clone(),
                });
            }
            StepKind::Delivered => {
                let day = step.at.date_naive();
                delivered = Some(day);
                events.push(SlipEvent::Delivered {
                    expectation: id.clone(),
                    at: step.at,
                    by: step.by.clone(),
                    days_late: due.and_then(|due| late_by(due, day)),
                });
            }
            StepKind::NotYet => {
                delivered = None;
                events.push(SlipEvent::NotYet {
                    expectation: id.clone(),
                    at: step.at,
                    by: step.by.clone(),
                    reason: step.note.clone(),
                });
            }
            StepKind::Confirmed => {
                let on = delivered.unwrap_or_else(|| step.at.date_naive());
                events.push(SlipEvent::Met {
                    expectation: id.clone(),
                    at: step.at,
                    by: step.by.clone(),
                    on,
                    days_late: due.and_then(|due| late_by(due, on)),
                });
            }
            StepKind::Missed => events.push(SlipEvent::NotMet {
                expectation: id.clone(),
                at: step.at,
                by: step.by.clone(),
                note: step.note.clone(),
            }),
            StepKind::Explained => events.push(SlipEvent::Explained {
                expectation: id.clone(),
                at: step.at,
                by: step.by.clone(),
                note: step.note.clone().unwrap_or_default(),
                because: step.because.clone(),
            }),
            StepKind::Asked | StepKind::Answered | StepKind::Withdrawn => {}
        }
    }

    // The date in force passed before it was met.
    let past_due = troubles.iter().any(|trouble| {
        matches!(
            trouble,
            Trouble::Late | Trouble::NotMet | Trouble::MetLate | Trouble::NeverAgreed
        )
    });
    if past_due && !passed.contains(&expectation.due) {
        passed.push(expectation.due);
        events.push(SlipEvent::DatePassed {
            expectation: id.clone(),
            at: day_after(expectation.due),
            due: expectation.due,
            agreed: agreed_when_it_ended(expectation.due, ended, agreed),
        });
    }
    passed.into_iter().min()
}

impl SlipExpectation {
    fn of_step(step: TraceStep, parent: Option<ExpectationId>, tied: bool) -> Self {
        Self {
            id: step.expectation,
            what: step.what,
            expected_by: step.expected_by,
            expected_of: step.expected_of,
            parent,
            tied,
            due: step.due,
            first_due: step.first_due,
            standing: step.standing,
            days_late: step.days_late,
            troubles: step.troubles,
        }
    }
}

impl EpicSlip {
    /// Why `epic` slipped, among these decisions, questions and
    /// expectations, at `now`. `tree` is the tree of `expectations`. Pass
    /// every record the register holds: closed ones count here.
    pub fn of(
        epic: &Epic,
        decisions: &[Decision],
        questions: &[Question],
        expectations: &[Expectation],
        tree: &Tree<'_>,
        now: DateTime<Utc>,
    ) -> Self {
        let today = now.date_naive();
        let mut tied: Vec<&Expectation> = expectations
            .iter()
            .filter(|e| e.state != State::Withdrawn && expectation_is_tied(epic, e))
            .collect();
        tied.sort_by_key(|e| e.id.number());
        let tied_ids: HashSet<&ExpectationId> = tied.iter().map(|e| &e.id).collect();
        // A tied expectation beneath another tied one is in that one's
        // trace already.
        let roots: Vec<&Expectation> = tied
            .iter()
            .copied()
            .filter(|e| !has_tied_ancestor(e, tree, &tied_ids))
            .collect();

        let mut truncated = false;
        let mut listed: Vec<SlipExpectation> = Vec::new();
        let mut listed_ids: HashSet<ExpectationId> = HashSet::new();
        let mut causes: Vec<SlipCause> = Vec::new();
        // The decisions explanations named as the cause: which, by which
        // expectation, and when.
        let mut named: Vec<(DecisionId, ExpectationId, DateTime<Utc>)> = Vec::new();
        let mut events: Vec<SlipEvent> = Vec::new();

        for root in &roots {
            let Some(trace) = tree.trace(&root.id, today) else {
                continue;
            };
            truncated |= trace.truncated;
            for step in trace.steps {
                if !listed_ids.insert(step.expectation.clone()) {
                    continue;
                }
                let Some(record) = tree.get(&step.expectation) else {
                    continue;
                };
                for explanation in &step.explanations {
                    if let Some(Cause::Decision { decision }) = &explanation.because {
                        named.push((decision.clone(), record.id.clone(), explanation.at));
                    }
                }
                let first_passed = expectation_events(record, &step.troubles, &mut events);
                let is_cause = trace.causes.contains(&step.expectation);
                let parent_record = if step.depth == 0 {
                    None
                } else {
                    record.parent.as_ref().and_then(|parent| tree.get(parent))
                };
                if is_cause {
                    causes.push(SlipCause::Expectation {
                        expectation: record.id.clone(),
                        at: slipped_at(record, &step.troubles, parent_record, first_passed),
                        chain: chain(tree, &root.id, &record.id),
                    });
                }
                listed.push(SlipExpectation::of_step(
                    step,
                    record.parent.clone(),
                    tied_ids.contains(&record.id),
                ));
            }
        }

        // Who waits on whose answer now, beneath each expectation tied to
        // it. One listed only because it waits counts below too: a decision
        // it is about is one the epic waits on.
        let mut waits: Vec<SlipWait> = Vec::new();
        for root in &roots {
            for expectation in below(tree, root) {
                let Some(on) = expectation.waits_on() else {
                    continue;
                };
                let by = if on == expectation.expected_of.answers() {
                    expectation.expected_by.clone()
                } else {
                    expectation.expected_of.answers().clone()
                };
                waits.push(SlipWait {
                    about: Item::Expectation {
                        expectation: expectation.id.clone(),
                    },
                    what: expectation.what.clone(),
                    on: on.clone(),
                    by: Some(by),
                    since: expectation.waiting_since(),
                    overdue: expectation.response_overdue(now),
                });
                if listed_ids.insert(expectation.id.clone()) {
                    let parent = if expectation.id == root.id {
                        None
                    } else {
                        expectation.parent.as_ref().and_then(|p| tree.get(p))
                    };
                    listed.push(SlipExpectation {
                        id: expectation.id.clone(),
                        what: expectation.what.clone(),
                        expected_by: expectation.expected_by.clone(),
                        expected_of: expectation.expected_of.clone(),
                        parent: expectation.parent.clone(),
                        tied: tied_ids.contains(&expectation.id),
                        due: expectation.due,
                        first_due: expectation.first_due,
                        standing: tree
                            .standing(&expectation.id, today)
                            .unwrap_or_else(|| expectation.standing(today)),
                        days_late: expectation.days_late(today),
                        troubles: Tree::troubles(expectation, parent, today),
                    });
                }
            }
        }
        // The decisions that are in its way or held it up.
        let about: HashSet<&DecisionId> = listed
            .iter()
            .filter_map(|e| tree.get(&e.id))
            .flat_map(|e| e.about.iter())
            .filter_map(|about| match about {
                About::Decision { decision } => Some(decision),
                _ => None,
            })
            .collect();
        let mut held: Vec<SlipDecision> = Vec::new();
        let mut ordered: Vec<&Decision> = decisions.iter().filter(|d| d.is_the_teams()).collect();
        ordered.sort_by_key(|d| d.id.number());
        for decision in ordered {
            let is_tied = decision_is_tied(epic, decision);
            let mut named_by: Vec<ExpectationId> = Vec::new();
            for (id, by, _) in &named {
                if id == &decision.id && !named_by.contains(by) {
                    named_by.push(by.clone());
                }
            }
            let is_about = about.contains(&decision.id);
            if !is_tied && named_by.is_empty() && !is_about {
                continue;
            }
            let open = decision.is_open();
            let decided_at = decision.outcome.as_ref().map(|o| o.decided_at);
            let days_late = decision.due_at.and_then(|due| {
                let end = decided_at.or(open.then_some(now))?;
                late_by(due.date_naive(), end.date_naive())
            });
            let in_the_way = open && is_tied;
            if !(in_the_way || !named_by.is_empty() || days_late.is_some() || (open && is_about)) {
                continue;
            }
            let first_named = named
                .iter()
                .filter(|(id, _, _)| id == &decision.id)
                .map(|(_, _, at)| *at)
                .min();
            let late_at = decision
                .due_at
                .filter(|_| days_late.is_some())
                .map(|due| day_after(due.date_naive()));
            if let Some(at) = late_at.or(first_named) {
                causes.push(SlipCause::Decision {
                    decision: decision.id.clone(),
                    at,
                });
            }
            if let (Some(at), Some(needed_by)) = (late_at, decision.due_at) {
                events.push(SlipEvent::DecisionLate {
                    decision: decision.id.clone(),
                    at,
                    needed_by,
                });
            }
            if let Some(outcome) = &decision.outcome {
                events.push(SlipEvent::Decided {
                    decision: decision.id.clone(),
                    at: outcome.decided_at,
                    by: outcome.decided_by.clone(),
                    days_late,
                });
            }
            held.push(SlipDecision {
                id: decision.id.clone(),
                question: decision.question.clone(),
                decider: decision.decider.clone(),
                open,
                in_the_way,
                named_by,
                needed_by: decision.due_at,
                decided_at,
                days_late,
            });
        }

        for question in questions
            .iter()
            .filter(|q| q.is_open() && question_is_tied(epic, q))
        {
            let Some(on) = question.waits_on() else {
                continue;
            };
            let by = if on == question.asked_of.answers() {
                question.asked_by.clone()
            } else {
                question.asked_of.answers().clone()
            };
            waits.push(SlipWait {
                about: Item::Question {
                    question: question.id.clone(),
                },
                what: question.question.clone(),
                on: on.clone(),
                by: Some(by),
                since: question.waiting_since(),
                overdue: question.response_overdue(now),
            });
        }
        let by_id: HashMap<&DecisionId, &Decision> = decisions.iter().map(|d| (&d.id, d)).collect();
        for decision in held.iter().filter(|d| d.open) {
            let since = by_id
                .get(&decision.id)
                .map_or(now, |record| record.created_at);
            waits.push(SlipWait {
                about: Item::Decision {
                    decision: decision.id.clone(),
                },
                what: decision.question.clone(),
                on: decision.decider.clone(),
                by: None,
                since,
                overdue: decision.days_late.is_some(),
            });
        }
        waits.sort_by(|a, b| a.since.cmp(&b.since).then(wait_rank(a).cmp(&wait_rank(b))));

        causes.sort_by(|a, b| a.at().cmp(&b.at()).then(a.rank().cmp(&b.rank())));
        // Oldest first; what happened at the same time stays in the order
        // it was read.
        events.sort_by_key(SlipEvent::at);
        if events.len() > MAX_SLIP_EVENTS {
            events.drain(..events.len() - MAX_SLIP_EVENTS);
            truncated = true;
        }

        let level = level(&tied, tree, today, &causes, &listed, &held);
        Self {
            level,
            causes,
            waits,
            events,
            expectations: listed,
            decisions: held,
            truncated,
        }
    }
}

/// Expectations before questions before decisions at the same time, then
/// by number.
fn wait_rank(wait: &SlipWait) -> (u8, u64) {
    match &wait.about {
        Item::Expectation { expectation } => (0, expectation.number()),
        Item::Question { question } => (1, question.number()),
        Item::Decision { decision } => (2, decision.number()),
        Item::Issue { number, .. } | Item::PullRequest { number, .. } => (3, *number),
    }
}

/// How the epic stands: late when an expectation tied to it is late or
/// was not met; at risk when one is at risk, declined or past its date
/// without being agreed, when a decision in its way is past the day it
/// was needed by, or when something where it slipped is still in trouble
/// (an expectation not met yet, a decision not answered yet); met late
/// when one was met late, or when everything where it slipped has been
/// met or answered since; with no dates when no expectation is tied to
/// it; on track otherwise. So the level never says "on track" while the
/// causes say where it slipped.
fn level(
    tied: &[&Expectation],
    tree: &Tree<'_>,
    today: NaiveDate,
    causes: &[SlipCause],
    listed: &[SlipExpectation],
    decisions: &[SlipDecision],
) -> SlipLevel {
    let standings: Vec<(Standing, &Expectation)> = tied
        .iter()
        .map(|e| {
            (
                tree.standing(&e.id, today)
                    .unwrap_or_else(|| e.standing(today)),
                *e,
            )
        })
        .collect();
    let any = |wanted: &dyn Fn(Standing, &Expectation) -> bool| {
        standings.iter().any(|(standing, e)| wanted(*standing, e))
    };
    let still_in_trouble = |cause: &SlipCause| match cause {
        SlipCause::Expectation { expectation, .. } => listed
            .iter()
            .find(|e| &e.id == expectation)
            .is_some_and(|e| !matches!(e.standing, Standing::Met | Standing::MetLate)),
        SlipCause::Decision { decision, .. } => decisions
            .iter()
            .find(|d| &d.id == decision)
            .is_some_and(|d| d.open),
    };
    if any(&|standing, _| matches!(standing, Standing::Late | Standing::NotMet)) {
        SlipLevel::Late
    } else if any(&|standing, e| {
        matches!(standing, Standing::AtRisk | Standing::Declined)
            || (standing == Standing::Unanswered && today > e.due)
    }) || decisions
        .iter()
        .any(|d| d.in_the_way && d.days_late.is_some())
        || causes.iter().any(still_in_trouble)
    {
        SlipLevel::AtRisk
    } else if any(&|standing, _| standing == Standing::MetLate) || !causes.is_empty() {
        SlipLevel::MetLate
    } else if standings.is_empty() {
        SlipLevel::NoDates
    } else {
        SlipLevel::OnTrack
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! The example of why an epic slipped, made through the rules move by
    //! move. The fixture `epic-slip.json` holds it with its slip, and the
    //! UI's mock replays it.

    use chrono::{DateTime, Utc};

    use super::super::Epic;
    use super::super::testing::imported;
    use crate::decision::Decision;
    use crate::expectation::testing::{day, expectation, noon, sub};
    use crate::expectation::{Cause, Expectation, Move, MoveContext};
    use crate::ids::DecisionId;
    use crate::outcome::{Answer, Outcome};
    use crate::question::Question;
    use crate::roadmap::way::testing::{asked, expected, waiting};
    use crate::roadmap::{Item, Source};
    use crate::status::Status;
    use crate::testing::{login, option_id};

    /// One example: the epic, every record, and the time it is read at.
    pub(crate) struct Case {
        pub(crate) now: DateTime<Utc>,
        pub(crate) epic: Epic,
        pub(crate) decisions: Vec<Decision>,
        pub(crate) questions: Vec<Question>,
        pub(crate) expectations: Vec<Expectation>,
    }

    /// Makes `movement` by `who` at noon on `when`, at the version the
    /// expectation is at.
    pub(crate) fn go(
        e: &mut Expectation,
        who: &str,
        when: DateTime<Utc>,
        movement: Move,
        context: &MoveContext<'_>,
    ) {
        let version = e.version;
        e.apply(movement, &login(who), version, context, when)
            .unwrap();
    }

    /// The epic issue 7005, read on 20 January 2027.
    ///
    /// Sam expects the post-quantum keys of Bruno by 15 January (E-1, about
    /// the epic's issue). Bruno needs the signer of Berenice by the 6th
    /// (E-2), and Berenice a review of Petra by the 4th (E-3). All agree.
    /// On 19 December Berenice asks to move the signer to the 12th, and
    /// Bruno accepts. Petra hands the review in on the 9th, five days late.
    /// Berenice says the signer waited on the review. Bruno says the keys
    /// also waited on D-15, which was needed by 5 January and decided on
    /// the 12th, and Sam closes E-1 as not met on the 18th. D-20 is joined
    /// to the epic and still open; Q-1 names the epic's issue and waits on
    /// Petra. Bruno expects the iOS wallet of Ana by 1 February (E-4, about
    /// the epic's issue too), asked again on 8 January for the 3rd, and has
    /// had no answer.
    pub(crate) fn example() -> Case {
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        keys.what = "Post-quantum identity keys ship in the SDK.".to_owned();
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        signer.what = "The new signer is merged.".to_owned();
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 18),
            Move::Agree,
            &none,
        );
        let mut review = sub(&signer, 3, "petra", day(2027, 1, 4));
        review.what = "The signer has had its security review.".to_owned();
        go(&mut review, "petra", noon(2026, 12, 18), Move::Agree, &none);
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 19),
            Move::Counter {
                due: day(2027, 1, 12),
                reason: Some("The signer needs the new curve first.".to_owned()),
            },
            &none,
        );
        go(
            &mut signer,
            "bruno",
            noon(2026, 12, 19),
            Move::Accept,
            &none,
        );
        let mut ask = expectation(4, "bruno", "ana", day(2027, 2, 1));
        ask.what = "The iOS wallet registers post-quantum identities.".to_owned();
        ask.about = keys.about.clone();
        go(
            &mut ask,
            "bruno",
            noon(2027, 1, 8),
            Move::Propose {
                due: day(2027, 2, 3),
                note: Some("Two more days for the iOS wallet.".to_owned()),
            },
            &none,
        );
        go(
            &mut review,
            "petra",
            noon(2027, 1, 9),
            Move::Deliver { note: None },
            &none,
        );
        go(
            &mut review,
            "berenice",
            noon(2027, 1, 9),
            Move::Confirm,
            &none,
        );
        let named_review = MoveContext {
            cause: Some(&review),
            decision_exists: false,
        };
        go(
            &mut signer,
            "berenice",
            noon(2027, 1, 10),
            Move::Explain {
                note: "The signer could not merge without the review.".to_owned(),
                because: Some(Cause::Expectation {
                    expectation: review.id.clone(),
                }),
            },
            &named_review,
        );
        let named_decision = MoveContext {
            cause: None,
            decision_exists: true,
        };
        go(
            &mut keys,
            "bruno",
            noon(2027, 1, 16),
            Move::Explain {
                note: "We also waited on the key format.".to_owned(),
                because: Some(Cause::Decision {
                    decision: DecisionId::service(15),
                }),
            },
            &named_decision,
        );
        go(
            &mut keys,
            "sam",
            noon(2027, 1, 18),
            Move::Miss { note: None },
            &none,
        );

        let mut format = waiting(15, None);
        format.question = "Which key format should identities use?".to_owned();
        format.due_at = Some(noon(2027, 1, 5));
        format.status = Status::Decided;
        format.outcome = Some(Outcome {
            answer: Answer::option(option_id("A")),
            note: None,
            decided_by: login("sam"),
            decided_at: noon(2027, 1, 12),
            recorded_by_agent: None,
            trusted_grading: false,
        });
        let mut rotation = waiting(20, None);
        rotation.question = "Should key rotation ship in the same release?".to_owned();
        rotation.due_at = Some(noon(2027, 1, 25));

        let mut epic = imported(1, 7005);
        let version = epic.version;
        epic.join(
            Item::Decision {
                decision: DecisionId::service(20),
            },
            &Source::person(login("sam")),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();

        let mut question = asked(1, Some(7005));
        question.question = "Can the review wait for the audit?".to_owned();

        Case {
            now: noon(2027, 1, 20),
            epic,
            decisions: vec![format, rotation],
            questions: vec![question],
            expectations: vec![keys, signer, review, ask],
        }
    }
}

/// Pins the JSON of the example and its slip: written exactly as the
/// fixture file shows it. The UI's mock reads the records from the file,
/// works the slip out by its own copy of these rules, and must come out
/// as the file shows it.
#[cfg(test)]
mod wire {
    use chrono::{DateTime, Utc};
    use pretty_assertions::assert_eq;
    use serde::Serialize;

    use super::testing::{Case, example};
    use super::{EpicSlip, Tree};
    use crate::decision::Decision;
    use crate::expectation::Expectation;
    use crate::question::Question;
    use crate::roadmap::Epic;

    const SLIP_JSON: &str = include_str!("../../tests/fixtures/epic-slip.json");

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Wire<'a> {
        now: DateTime<Utc>,
        epic: &'a Epic,
        decisions: &'a [Decision],
        questions: &'a [Question],
        expectations: &'a [Expectation],
        slip: &'a EpicSlip,
    }

    fn slip_of(case: &Case) -> EpicSlip {
        let tree = Tree::new(&case.expectations);
        EpicSlip::of(
            &case.epic,
            &case.decisions,
            &case.questions,
            &case.expectations,
            &tree,
            case.now,
        )
    }

    fn pretty(case: &Case) -> String {
        let slip = slip_of(case);
        let mut text = serde_json::to_string_pretty(&Wire {
            now: case.now,
            epic: &case.epic,
            decisions: &case.decisions,
            questions: &case.questions,
            expectations: &case.expectations,
            slip: &slip,
        })
        .unwrap();
        text.push('\n');
        text
    }

    #[test]
    fn should_write_the_example_and_its_slip_exactly_as_the_fixture_shows() {
        assert_eq!(pretty(&example()), SLIP_JSON);
    }

    #[test]
    fn should_read_the_slip_of_the_fixture_back_unchanged() {
        let json: serde_json::Value = serde_json::from_str(SLIP_JSON).unwrap();
        let read: EpicSlip = serde_json::from_value(json["slip"].clone()).unwrap();
        assert_eq!(read, slip_of(&example()));
        let records: Vec<Expectation> =
            serde_json::from_value(json["expectations"].clone()).unwrap();
        assert_eq!(records, example().expectations);
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::{Case, example, go};
    use super::*;
    use crate::expectation::Move;
    use crate::expectation::MoveContext;
    use crate::expectation::testing::{day, expectation, noon, sub};
    use crate::roadmap::testing::{epic as plain_epic, imported};
    use crate::roadmap::way::testing::{asked, expected, waiting};
    use crate::testing::login;

    fn slip_of(case: &Case) -> EpicSlip {
        let tree = Tree::new(&case.expectations);
        EpicSlip::of(
            &case.epic,
            &case.decisions,
            &case.questions,
            &case.expectations,
            &tree,
            case.now,
        )
    }

    fn slip(
        epic: &Epic,
        decisions: &[Decision],
        questions: &[Question],
        expectations: &[Expectation],
        now: DateTime<Utc>,
    ) -> EpicSlip {
        let tree = Tree::new(expectations);
        EpicSlip::of(epic, decisions, questions, expectations, &tree, now)
    }

    fn midnight(year: i32, month: u32, day_of_month: u32) -> DateTime<Utc> {
        day(year, month, day_of_month)
            .and_time(NaiveTime::MIN)
            .and_utc()
    }

    fn eid(number: u64) -> ExpectationId {
        ExpectationId::numbered(number)
    }

    /// Each event as `kind subject`, such as `dateMoved E-2`.
    fn told(slip: &EpicSlip) -> Vec<String> {
        slip.events
            .iter()
            .map(|event| {
                let json = serde_json::to_value(event).unwrap();
                let subject = json
                    .get("expectation")
                    .or_else(|| json.get("decision"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned();
                format!("{} {subject}", json["kind"].as_str().unwrap())
            })
            .collect()
    }

    #[test]
    fn should_say_there_are_no_dates_when_nothing_is_tied_to_the_epic() {
        let epic = imported(1, 7005);
        // About another epic's issue.
        let other = expected(1, Some(7006), day(2027, 1, 15));
        let found = slip(&epic, &[], &[], &[other], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::NoDates);
        assert!(found.causes.is_empty() && found.waits.is_empty() && found.events.is_empty());
        assert!(found.expectations.is_empty() && found.decisions.is_empty());
        assert!(!found.truncated);
    }

    #[test]
    fn should_put_where_it_slipped_first_before_what_held_it_up() {
        let found = slip_of(&example());
        assert_eq!(found.level, SlipLevel::Late);
        assert_eq!(
            found.causes,
            [
                // The review: due the 4th, late from the 5th.
                SlipCause::Expectation {
                    expectation: eid(3),
                    at: midnight(2027, 1, 5),
                    chain: vec![eid(1), eid(2), eid(3)],
                },
                // The key format: needed by the 5th, late from the 6th.
                SlipCause::Decision {
                    decision: DecisionId::service(15),
                    at: midnight(2027, 1, 6),
                },
            ]
        );
    }

    #[test]
    fn should_tell_what_happened_oldest_first() {
        let found = slip_of(&example());
        assert_eq!(
            told(&found),
            [
                "dateMoved E-2",
                "datePassed E-3",
                "decisionLate D-15",
                "dateMoved E-4",
                "delivered E-3",
                "met E-3",
                "explained E-2",
                "decided D-15",
                "datePassed E-2",
                "datePassed E-1",
                "explained E-1",
                "notMet E-1",
            ]
        );
        // The signer's date: six days later, offered by Berenice and put in
        // force by Bruno, while the two had agreed on the 6th.
        assert_eq!(
            found.events[0],
            SlipEvent::DateMoved {
                expectation: eid(2),
                at: noon(2026, 12, 19),
                by: login("bruno"),
                offered_by: Some(login("berenice")),
                from: day(2027, 1, 6),
                to: day(2027, 1, 12),
                days: 6,
                agreed: true,
                reason: Some("The signer needs the new curve first.".to_owned()),
            }
        );
        // Bruno asked Ana again before anything was agreed.
        assert_eq!(
            found.events[3],
            SlipEvent::DateMoved {
                expectation: eid(4),
                at: noon(2027, 1, 8),
                by: login("bruno"),
                offered_by: None,
                from: day(2027, 2, 1),
                to: day(2027, 2, 3),
                days: 2,
                agreed: false,
                reason: Some("Two more days for the iOS wallet.".to_owned()),
            }
        );
        assert_eq!(
            found.events[5],
            SlipEvent::Met {
                expectation: eid(3),
                at: noon(2027, 1, 9),
                by: login("berenice"),
                on: day(2027, 1, 9),
                days_late: Some(5),
            }
        );
        assert_eq!(
            found.events[7],
            SlipEvent::Decided {
                decision: DecisionId::service(15),
                at: noon(2027, 1, 12),
                by: login("sam"),
                days_late: Some(7),
            }
        );
        assert!(!found.truncated);
    }

    #[test]
    fn should_say_who_waits_on_whose_answer_the_longest_first() {
        let found = slip_of(&example());
        let waits: Vec<(String, &str, Option<&str>, bool)> = found
            .waits
            .iter()
            .map(|wait| {
                (
                    serde_json::to_value(&wait.about).unwrap()["kind"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    wait.on.as_str(),
                    wait.by.as_ref().map(Login::as_str),
                    wait.overdue,
                )
            })
            .collect();
        assert_eq!(
            waits,
            [
                // D-20 was filed on 16 December and is not late yet.
                ("decision".to_owned(), "sam", None, false),
                // Q-1, asked on the 17th.
                ("question".to_owned(), "petra", Some("sam"), true),
                // E-4, asked again on 8 January.
                ("expectation".to_owned(), "ana", Some("bruno"), true),
            ]
        );
        assert_eq!(found.waits[2].since, noon(2027, 1, 8));
    }

    #[test]
    fn should_list_the_expectations_and_the_decisions_it_names() {
        let found = slip_of(&example());
        let listed: Vec<(u64, bool, Standing, Vec<Trouble>)> = found
            .expectations
            .iter()
            .map(|e| (e.id.number(), e.tied, e.standing, e.troubles.clone()))
            .collect();
        assert_eq!(
            listed,
            [
                (1, true, Standing::NotMet, vec![Trouble::NotMet]),
                (
                    2,
                    false,
                    Standing::Late,
                    vec![Trouble::Late, Trouble::DateMoved]
                ),
                (3, false, Standing::MetLate, vec![Trouble::MetLate]),
                // Not agreed yet, and not due yet: it slipped nowhere.
                (4, true, Standing::Unanswered, vec![Trouble::DateMoved]),
            ]
        );
        assert_eq!(found.expectations[1].parent, Some(eid(1)));
        assert_eq!(
            found.decisions,
            [
                SlipDecision {
                    id: DecisionId::service(15),
                    question: "Which key format should identities use?".to_owned(),
                    decider: login("sam"),
                    open: false,
                    in_the_way: false,
                    named_by: vec![eid(1)],
                    needed_by: Some(noon(2027, 1, 5)),
                    decided_at: Some(noon(2027, 1, 12)),
                    days_late: Some(7),
                },
                SlipDecision {
                    id: DecisionId::service(20),
                    question: "Should key rotation ship in the same release?".to_owned(),
                    decider: login("sam"),
                    open: true,
                    in_the_way: true,
                    named_by: vec![],
                    needed_by: Some(noon(2027, 1, 25)),
                    decided_at: None,
                    days_late: None,
                },
            ]
        );
    }

    #[test]
    fn should_never_make_a_date_the_two_agreed_to_move_a_cause() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 18),
            Move::Agree,
            &none,
        );
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 19),
            Move::Counter {
                due: day(2027, 1, 12),
                reason: None,
            },
            &none,
        );
        go(
            &mut signer,
            "bruno",
            noon(2026, 12, 19),
            Move::Accept,
            &none,
        );
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2026, 12, 20));
        assert_eq!(found.level, SlipLevel::OnTrack);
        assert!(found.causes.is_empty() && found.waits.is_empty());
        assert_eq!(told(&found), ["dateMoved E-2"]);
        // Shown, as the trace shows it.
        assert_eq!(found.expectations[1].troubles, [Trouble::DateMoved]);
    }

    #[test]
    fn should_list_one_that_only_waits_on_an_answer() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        // Asked of Berenice on the 18th, not answered: no trouble yet.
        let signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2026, 12, 19));
        assert_eq!(found.level, SlipLevel::OnTrack);
        assert_eq!(
            found.waits,
            [SlipWait {
                about: Item::Expectation {
                    expectation: eid(2),
                },
                what: "Post-quantum identity registration is complete on iOS.".to_owned(),
                on: login("berenice"),
                by: Some(login("bruno")),
                since: noon(2026, 12, 18),
                overdue: false,
            }]
        );
        let listed: Vec<(u64, bool, Vec<Trouble>)> = found
            .expectations
            .iter()
            .map(|e| (e.id.number(), e.tied, e.troubles.clone()))
            .collect();
        assert_eq!(listed, [(1, true, vec![]), (2, false, vec![])]);
        assert!(found.events.is_empty());
    }

    #[test]
    fn should_be_at_risk_when_a_decision_in_its_way_is_past_its_day() {
        let epic = imported(1, 7005);
        let mut late = waiting(3, Some(7005));
        late.due_at = Some(noon(2027, 1, 5));
        let found = slip(&epic, &[late], &[], &[], noon(2027, 1, 8));
        assert_eq!(found.level, SlipLevel::AtRisk);
        assert_eq!(
            found.causes,
            [SlipCause::Decision {
                decision: DecisionId::service(3),
                at: midnight(2027, 1, 6),
            }]
        );
        assert_eq!(found.decisions[0].days_late, Some(3));
        assert!(found.decisions[0].in_the_way);
        assert!(found.waits[0].overdue);
        assert_eq!(told(&found), ["decisionLate D-3"]);
        // On the day itself it is not late yet.
        let found = slip(&epic, &[waiting(3, Some(7005))], &[], &[], noon(2027, 1, 5));
        assert_eq!(found.level, SlipLevel::NoDates);
        assert!(found.causes.is_empty());
    }

    #[test]
    fn should_put_a_declined_sub_expectation_at_the_time_it_was_declined() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 21),
            Move::Decline {
                reason: "Not this quarter.".to_owned(),
            },
            &none,
        );
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2026, 12, 22));
        assert_eq!(found.level, SlipLevel::AtRisk);
        assert_eq!(
            found.causes,
            [SlipCause::Expectation {
                expectation: eid(2),
                at: noon(2026, 12, 21),
                chain: vec![eid(1), eid(2)],
            }]
        );
        assert_eq!(
            found.events,
            [SlipEvent::Declined {
                expectation: eid(2),
                at: noon(2026, 12, 21),
                by: login("berenice"),
                reason: Some("Not this quarter.".to_owned()),
            }]
        );
    }

    #[test]
    fn should_say_when_a_sub_expectation_went_past_the_one_it_serves() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        // Filed on the 18th for after the keys are due.
        let after = sub(&keys, 2, "berenice", day(2027, 1, 20));
        let found = slip(&epic, &[], &[], &[keys, after], noon(2026, 12, 22));
        assert_eq!(found.level, SlipLevel::AtRisk);
        assert_eq!(
            found.causes,
            [SlipCause::Expectation {
                expectation: eid(2),
                at: noon(2026, 12, 18),
                chain: vec![eid(1), eid(2)],
            }]
        );
    }

    #[test]
    fn should_say_a_date_passed_before_it_was_moved() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        // Late on the 17th, moved on the 18th, met on the 19th.
        go(
            &mut keys,
            "bruno",
            noon(2027, 1, 17),
            Move::Counter {
                due: day(2027, 1, 20),
                reason: None,
            },
            &none,
        );
        go(&mut keys, "sam", noon(2027, 1, 18), Move::Accept, &none);
        go(&mut keys, "sam", noon(2027, 1, 19), Move::Confirm, &none);
        let found = slip(&epic, &[], &[], &[keys], noon(2027, 1, 22));
        // Met by the date in force: it is not late, though it slipped once.
        assert_eq!(found.level, SlipLevel::OnTrack);
        assert_eq!(told(&found), ["datePassed E-1", "dateMoved E-1", "met E-1"]);
        assert_eq!(
            found.events[0],
            SlipEvent::DatePassed {
                expectation: eid(1),
                at: midnight(2027, 1, 16),
                due: day(2027, 1, 15),
                agreed: true,
            }
        );
    }

    #[test]
    fn should_say_met_late_and_trace_a_tied_one_beneath_another_once() {
        let mut epic = plain_epic(1, "sam");
        let none = MoveContext::default();
        let mut keys = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 18),
            Move::Agree,
            &none,
        );
        go(
            &mut signer,
            "berenice",
            noon(2027, 1, 8),
            Move::Deliver { note: None },
            &none,
        );
        go(&mut signer, "bruno", noon(2027, 1, 8), Move::Confirm, &none);
        go(&mut keys, "sam", noon(2027, 1, 14), Move::Confirm, &none);
        // Both are joined to the epic.
        for number in [1, 2] {
            let version = epic.version;
            epic.join(
                Item::Expectation {
                    expectation: eid(number),
                },
                &crate::roadmap::Source::person(login("sam")),
                version,
                noon(2026, 12, 18),
            )
            .unwrap();
        }
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::MetLate);
        let listed: Vec<(u64, bool)> = found
            .expectations
            .iter()
            .map(|e| (e.id.number(), e.tied))
            .collect();
        assert_eq!(listed, [(1, true), (2, true)]);
        assert_eq!(
            found.causes,
            [SlipCause::Expectation {
                expectation: eid(2),
                at: midnight(2027, 1, 7),
                chain: vec![eid(1), eid(2)],
            }]
        );
    }

    #[test]
    fn should_be_at_risk_when_trouble_lies_beneath_one_not_agreed_yet() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        // Asked for the 15th of February, not agreed yet, and not due.
        let keys = expected(1, Some(7005), day(2027, 2, 15));
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 18),
            Move::Agree,
            &none,
        );
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2027, 1, 20));
        // Where it slipped is still in trouble, so it is not on track.
        assert_eq!(found.level, SlipLevel::AtRisk);
        assert_eq!(
            found.causes,
            [SlipCause::Expectation {
                expectation: eid(2),
                at: midnight(2027, 1, 7),
                chain: vec![eid(1), eid(2)],
            }]
        );
    }

    #[test]
    fn should_say_met_late_when_what_slipped_beneath_was_met_since() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 1, 6));
        go(
            &mut signer,
            "berenice",
            noon(2026, 12, 18),
            Move::Agree,
            &none,
        );
        go(&mut signer, "bruno", noon(2027, 1, 8), Move::Confirm, &none);
        // The keys were met on time, by the 15th.
        go(&mut keys, "sam", noon(2027, 1, 14), Move::Confirm, &none);
        let found = slip(&epic, &[], &[], &[keys, signer], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::MetLate);
        assert_eq!(found.causes.len(), 1);
        assert_eq!(found.causes[0].at(), midnight(2027, 1, 7));
    }

    #[test]
    fn should_say_met_late_when_a_decision_that_held_it_up_was_answered_late() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 2, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut format = waiting(20, Some(7005));
        format.due_at = Some(noon(2027, 1, 5));
        format.status = crate::status::Status::Decided;
        format.outcome = Some(crate::outcome::Outcome {
            answer: crate::outcome::Answer::option(crate::testing::option_id("A")),
            note: None,
            decided_by: login("sam"),
            decided_at: noon(2027, 1, 12),
            recorded_by_agent: None,
            trusted_grading: false,
        });
        let found = slip(&epic, &[format], &[], &[keys], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::MetLate);
        assert_eq!(
            found.causes,
            [SlipCause::Decision {
                decision: DecisionId::service(20),
                at: midnight(2027, 1, 6),
            }]
        );
    }

    #[test]
    fn should_date_a_cause_from_the_first_of_its_dates_that_passed() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 1, 6));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        // Late on the 7th, moved on the 8th to the 12th, late again on the 13th.
        go(
            &mut keys,
            "bruno",
            noon(2027, 1, 8),
            Move::Counter {
                due: day(2027, 1, 12),
                reason: None,
            },
            &none,
        );
        go(&mut keys, "sam", noon(2027, 1, 8), Move::Accept, &none);
        let mut rotation = waiting(20, Some(7005));
        rotation.due_at = Some(noon(2027, 1, 9));
        let found = slip(&epic, &[rotation], &[], &[keys], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::Late);
        // It slipped first on the 7th, before the decision did on the 10th.
        assert_eq!(
            found
                .causes
                .iter()
                .map(|cause| cause.at())
                .collect::<Vec<_>>(),
            [midnight(2027, 1, 7), midnight(2027, 1, 10)]
        );
        assert_eq!(found.causes[0].rank(), (0, 1));
        assert_eq!(
            told(&found),
            [
                "datePassed E-1",
                "dateMoved E-1",
                "decisionLate D-20",
                "datePassed E-1"
            ]
        );
    }

    #[test]
    fn should_say_whether_a_date_was_agreed_when_its_day_ended() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        // Due the 6th, and agreed only on the 10th.
        let mut keys = expected(1, Some(7005), day(2027, 1, 6));
        go(&mut keys, "bruno", noon(2027, 1, 10), Move::Agree, &none);
        let found = slip(&epic, &[], &[], &[keys], noon(2027, 1, 20));
        assert_eq!(found.level, SlipLevel::Late);
        assert_eq!(
            found.events,
            [SlipEvent::DatePassed {
                expectation: eid(1),
                at: midnight(2027, 1, 7),
                due: day(2027, 1, 6),
                agreed: false,
            }]
        );
    }

    #[test]
    fn should_name_a_decision_that_one_which_only_waits_is_about() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 2, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        // Not agreed yet, and in no trouble: here only because it waits.
        let mut signer = sub(&keys, 2, "berenice", day(2027, 2, 1));
        signer.about = vec![About::Decision {
            decision: DecisionId::service(30),
        }];
        let found = slip(
            &epic,
            &[waiting(30, None)],
            &[],
            &[keys, signer],
            noon(2027, 1, 20),
        );
        assert_eq!(found.level, SlipLevel::OnTrack);
        let decisions: Vec<&DecisionId> = found.decisions.iter().map(|d| &d.id).collect();
        assert_eq!(decisions, [&DecisionId::service(30)]);
        assert!(found.waits.iter().any(|wait| wait.about
            == Item::Decision {
                decision: DecisionId::service(30)
            }));
    }

    #[test]
    fn should_list_who_waits_beneath_a_withdrawn_sub_expectation() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut keys = expected(1, Some(7005), day(2027, 2, 15));
        go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
        let mut signer = sub(&keys, 2, "berenice", day(2027, 2, 1));
        // Asked of petra beneath it, not answered yet; then it was withdrawn.
        let review = sub(&signer, 3, "petra", day(2027, 1, 30));
        go(
            &mut signer,
            "bruno",
            noon(2026, 12, 19),
            Move::Withdraw { reason: None },
            &none,
        );
        let found = slip(&epic, &[], &[], &[keys, signer, review], noon(2027, 1, 20));
        let waiting_on: Vec<(&Item, &Login)> = found
            .waits
            .iter()
            .map(|wait| (&wait.about, &wait.on))
            .collect();
        assert_eq!(
            waiting_on,
            [(
                &Item::Expectation {
                    expectation: eid(3)
                },
                &login("petra")
            )]
        );
        assert!(!found.truncated);
    }

    #[test]
    fn should_leave_out_withdrawn_expectations_and_local_decisions() {
        let epic = imported(1, 7005);
        let mut gone = expected(1, Some(7005), day(2027, 1, 15));
        go(
            &mut gone,
            "sam",
            noon(2026, 12, 18),
            Move::Withdraw { reason: None },
            &MoveContext::default(),
        );
        let mut kept_local = waiting(1, Some(7005));
        kept_local.id = DecisionId::local(1);
        kept_local.due_at = Some(noon(2026, 12, 1));
        let mut answered = asked(1, Some(7005));
        answered
            .apply(
                crate::question::Move::Answer {
                    choice: Some(0),
                    text: None,
                },
                &login("petra"),
                1,
                noon(2026, 12, 18),
            )
            .unwrap();
        let found = slip(
            &epic,
            &[kept_local],
            &[answered],
            &[gone],
            noon(2027, 1, 20),
        );
        assert_eq!(found.level, SlipLevel::NoDates);
        assert!(found.decisions.is_empty() && found.waits.is_empty() && found.causes.is_empty());
        assert_eq!(found.expectations, []);
    }

    #[test]
    fn should_keep_the_latest_events_and_say_the_rest_were_left_out() {
        let epic = imported(1, 7005);
        let none = MoveContext::default();
        let mut all = Vec::new();
        for number in 1..=2 {
            let mut keys = expected(number, Some(7005), day(2027, 1, 15));
            go(&mut keys, "bruno", noon(2026, 12, 18), Move::Agree, &none);
            for _ in 0..110 {
                go(
                    &mut keys,
                    "bruno",
                    noon(2027, 1, 17),
                    Move::Explain {
                        note: "Still on it.".to_owned(),
                        because: None,
                    },
                    &none,
                );
            }
            all.push(keys);
        }
        let found = slip(&epic, &[], &[], &all, noon(2027, 1, 20));
        assert_eq!(found.events.len(), MAX_SLIP_EVENTS);
        assert!(found.truncated);
        // The two dates that passed on the 16th were the oldest.
        assert!(
            found
                .events
                .iter()
                .all(|event| matches!(event, SlipEvent::Explained { .. }))
        );
    }

    #[test]
    fn should_write_a_slip_in_camel_case_tagged_by_kind() {
        let json = serde_json::to_value(slip_of(&example())).unwrap();
        assert_eq!(json["level"], "late");
        assert_eq!(json["causes"][0]["kind"], "expectation");
        assert_eq!(json["causes"][0]["at"], "2027-01-05T00:00:00Z");
        assert_eq!(
            json["causes"][0]["chain"],
            serde_json::json!(["E-1", "E-2", "E-3"])
        );
        assert_eq!(json["causes"][1]["kind"], "decision");
        assert_eq!(json["events"][0]["kind"], "dateMoved");
        assert_eq!(json["events"][0]["offeredBy"], "berenice");
        assert_eq!(json["events"][4]["daysLate"], 5);
        assert_eq!(json["waits"][0]["about"]["kind"], "decision");
        assert_eq!(json["expectations"][0]["expectedOf"]["kind"], "person");
        assert_eq!(json["expectations"][0]["firstDue"], "2027-01-15");
        assert_eq!(json["decisions"][0]["namedBy"], serde_json::json!(["E-1"]));
        assert_eq!(json["decisions"][1]["inTheWay"], true);
        assert_eq!(json["truncated"], false);
    }

    #[test]
    fn should_label_every_level() {
        let all = [
            SlipLevel::Late,
            SlipLevel::AtRisk,
            SlipLevel::MetLate,
            SlipLevel::OnTrack,
            SlipLevel::NoDates,
        ];
        for level in all {
            assert!(!level.label().is_empty());
            assert!(level.sentence().ends_with('.'));
        }
        assert_eq!(serde_json::to_value(SlipLevel::AtRisk).unwrap(), "atRisk");
        assert_eq!(serde_json::to_value(SlipLevel::NoDates).unwrap(), "noDates");
    }
}
