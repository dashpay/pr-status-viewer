//! The tree of sub-expectations: whether an expectation is at risk because
//! of what it depends on, and the trace that says why one is late or was
//! not met.
//!
//! Everything here is worked out from the expectations handed in and the
//! day it is. Nothing is stored.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Cause, Expectation, Party, SetByAgent, Standing, State};
use crate::ids::{DecisionId, ExpectationId, Login};
use crate::limits::MAX_TRACE_DEPTH;

/// What is wrong with one expectation, seen from the one it serves.
// No doc comments on the variants: see `Level`. `Trouble::label` says what
// each means.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Trouble {
    Late,
    NotMet,
    MetLate,
    Declined,
    NeverAgreed,
    DateMoved,
    DueAfterParent,
}

impl Trouble {
    /// True when the trouble puts the expectation it serves at risk. A
    /// date that moved does not by itself: the two agreed on the new one,
    /// and it shows as a risk only once it is due after the parent.
    pub fn is_risk(self) -> bool {
        self != Trouble::DateMoved
    }

    /// The trouble as a short sentence.
    pub fn label(self) -> &'static str {
        match self {
            Trouble::Late => "It is late.",
            Trouble::NotMet => "It was not met.",
            Trouble::MetLate => "It was met late.",
            Trouble::Declined => "It was declined.",
            Trouble::NeverAgreed => "Its date passed before it was agreed.",
            Trouble::DateMoved => "Its date moved later than first asked.",
            Trouble::DueAfterParent => "It is due after the expectation it serves.",
        }
    }
}

/// Why an expectation is late or was not met: the expectation itself, then
/// every sub-expectation in trouble beneath it, down to where it slipped
/// first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    /// The expectation that was asked about.
    pub of: ExpectationId,
    /// The expectation, then the sub-expectations in trouble beneath it,
    /// each right after the one it serves.
    pub steps: Vec<TraceStep>,
    /// Where it slipped first: the expectations that are late, not met,
    /// declined, never agreed or due after the one they serve, with none
    /// such beneath them. A date that only moved is never one. Empty when
    /// nothing is wrong.
    pub causes: Vec<ExpectationId>,
    /// The decisions named as a cause anywhere in the trace.
    pub decisions: Vec<DecisionId>,
    /// True when the chain goes deeper than the trace follows.
    pub truncated: bool,
}

/// One expectation in a trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraceStep {
    /// The expectation.
    pub expectation: ExpectationId,
    /// How far below the one asked about: 0 for that one, 1 for its
    /// sub-expectations.
    pub depth: u32,
    /// What is expected.
    pub what: String,
    /// Who expects it.
    pub expected_by: Login,
    /// Who it is expected of.
    pub expected_of: Party,
    /// The date in force.
    pub due: NaiveDate,
    /// The date first asked for.
    pub first_due: NaiveDate,
    /// How it is doing.
    pub standing: Standing,
    /// By how many days it is or was late, when it is.
    pub days_late: Option<i64>,
    /// What is wrong with it. Empty only for the expectation asked about
    /// and for one that is here because something beneath it is in
    /// trouble.
    pub troubles: Vec<Trouble>,
    /// True when the expectation it serves named it as the cause.
    pub named: bool,
    /// What whoever it is expected of said about why, oldest first.
    pub explanations: Vec<Explanation>,
}

/// One explanation, as a trace shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    /// Who said it.
    pub by: Login,
    /// When they said it.
    pub at: DateTime<Utc>,
    /// What they said.
    pub note: String,
    /// What they named as the cause, when they named one.
    pub because: Option<Cause>,
    /// The agent that made this step in that person's name, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_by_agent: Option<SetByAgent>,
}

/// A set of expectations, looked at together.
pub struct Tree<'a> {
    by_id: HashMap<&'a ExpectationId, &'a Expectation>,
    children: HashMap<&'a ExpectationId, Vec<&'a Expectation>>,
}

impl<'a> Tree<'a> {
    /// The tree of `all`. An expectation whose parent is not among them is
    /// a root.
    pub fn new(all: &'a [Expectation]) -> Self {
        let mut by_id = HashMap::with_capacity(all.len());
        let mut children: HashMap<&ExpectationId, Vec<&Expectation>> = HashMap::new();
        for expectation in all {
            by_id.insert(&expectation.id, expectation);
        }
        for expectation in all {
            if let Some(parent) = &expectation.parent {
                children.entry(parent).or_default().push(expectation);
            }
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| a.due.cmp(&b.due).then(a.id.number().cmp(&b.id.number())));
        }
        Self { by_id, children }
    }

    /// The expectation with this id, if it is in the tree.
    pub fn get(&self, id: &ExpectationId) -> Option<&'a Expectation> {
        self.by_id.get(id).copied()
    }

    /// The sub-expectations of `id`, soonest date first.
    pub fn children(&self, id: &ExpectationId) -> &[&'a Expectation] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }

    /// How far below a root `id` is: 0 for a root. Stops at
    /// [`MAX_TRACE_DEPTH`].
    pub fn depth(&self, id: &ExpectationId) -> usize {
        let mut depth = 0;
        let mut at = self.get(id);
        while let Some(parent) = at.and_then(|e| e.parent.as_ref())
            && depth < MAX_TRACE_DEPTH
        {
            depth += 1;
            at = self.get(parent);
        }
        depth
    }

    /// What is wrong with `child` on `today`, seen from `parent`, the
    /// expectation it serves.
    pub fn troubles(
        child: &Expectation,
        parent: Option<&Expectation>,
        today: NaiveDate,
    ) -> Vec<Trouble> {
        let mut troubles = Vec::new();
        match child.standing(today) {
            Standing::Late => troubles.push(Trouble::Late),
            Standing::NotMet => troubles.push(Trouble::NotMet),
            Standing::MetLate => troubles.push(Trouble::MetLate),
            Standing::Declined => troubles.push(Trouble::Declined),
            Standing::Unanswered if today > child.due => troubles.push(Trouble::NeverAgreed),
            _ => {}
        }
        if child.state == State::Withdrawn {
            return troubles;
        }
        if child.due > child.first_due {
            troubles.push(Trouble::DateMoved);
        }
        if let Some(parent) = parent
            && child.is_open()
            && child.due > parent.due
        {
            troubles.push(Trouble::DueAfterParent);
        }
        troubles
    }

    /// True when `expectation` has a sub-expectation in trouble, at any
    /// depth. With `risks_only`, a trouble that is no risk does not count.
    fn trouble_beneath(
        &self,
        expectation: &Expectation,
        today: NaiveDate,
        depth: usize,
        risks_only: bool,
        seen: &mut HashSet<&'a ExpectationId>,
    ) -> bool {
        if depth >= MAX_TRACE_DEPTH {
            return false;
        }
        self.children(&expectation.id).iter().any(|child| {
            seen.insert(&child.id)
                && (Self::troubles(child, Some(expectation), today)
                    .into_iter()
                    .any(|trouble| !risks_only || trouble.is_risk())
                    || self.trouble_beneath(child, today, depth + 1, risks_only, seen))
        })
    }

    /// How `id` is doing on `today`, with what it depends on taken into
    /// account: a commitment that is on track by its own date is at risk
    /// when a sub-expectation beneath it is in trouble.
    pub fn standing(&self, id: &ExpectationId, today: NaiveDate) -> Option<Standing> {
        let expectation = self.get(id)?;
        let own = expectation.standing(today);
        if own == Standing::OnTrack
            && self.trouble_beneath(expectation, today, 0, true, &mut HashSet::new())
        {
            return Some(Standing::AtRisk);
        }
        Some(own)
    }

    /// Follows `id` down to why it is late or was not met. `None` when the
    /// tree does not hold `id`.
    pub fn trace(&self, id: &ExpectationId, today: NaiveDate) -> Option<Trace> {
        let root = self.get(id)?;
        let mut trace = Trace {
            of: root.id.clone(),
            steps: Vec::new(),
            causes: Vec::new(),
            decisions: Vec::new(),
            truncated: false,
        };
        let mut seen = HashSet::new();
        seen.insert(&root.id);
        self.walk(root, None, false, 0, today, &mut seen, &mut trace);
        Some(trace)
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &self,
        expectation: &'a Expectation,
        parent: Option<&Expectation>,
        named: bool,
        depth: usize,
        today: NaiveDate,
        seen: &mut HashSet<&'a ExpectationId>,
        trace: &mut Trace,
    ) -> bool {
        let troubles = if depth == 0 {
            Self::troubles(expectation, None, today)
        } else {
            Self::troubles(expectation, parent, today)
        };
        let mut named_below: Vec<&ExpectationId> = Vec::new();
        let explanations: Vec<Explanation> = expectation
            .explanations()
            .map(|step| {
                match &step.because {
                    Some(Cause::Expectation { expectation }) => named_below.push(expectation),
                    Some(Cause::Decision { decision }) if !trace.decisions.contains(decision) => {
                        trace.decisions.push(decision.clone());
                    }
                    Some(Cause::Decision { .. }) | None => {}
                }
                Explanation {
                    by: step.by.clone(),
                    at: step.at,
                    note: step.note.clone().unwrap_or_default(),
                    because: step.because.clone(),
                    set_by_agent: step.set_by_agent.clone(),
                }
            })
            .collect();
        // A date the two agreed to move is shown, and is never where it
        // slipped: only a trouble that is a risk can be a cause.
        let at_fault = troubles.iter().any(|trouble| trouble.is_risk());
        trace.steps.push(TraceStep {
            expectation: expectation.id.clone(),
            depth: u32::try_from(depth).unwrap_or(u32::MAX),
            what: expectation.what.clone(),
            expected_by: expectation.expected_by.clone(),
            expected_of: expectation.expected_of.clone(),
            due: expectation.due,
            first_due: expectation.first_due,
            standing: self
                .standing(&expectation.id, today)
                .unwrap_or_else(|| expectation.standing(today)),
            days_late: expectation.days_late(today),
            troubles,
            named,
            explanations,
        });

        let mut cause_beneath = false;
        for child in self.children(&expectation.id) {
            let is_named = named_below.contains(&&child.id);
            let follow = is_named
                || !Self::troubles(child, Some(expectation), today).is_empty()
                || self.trouble_beneath(child, today, depth + 1, false, &mut HashSet::new());
            if !follow || !seen.insert(&child.id) {
                continue;
            }
            if depth + 1 >= MAX_TRACE_DEPTH {
                trace.truncated = true;
                continue;
            }
            cause_beneath |= self.walk(
                child,
                Some(expectation),
                is_named,
                depth + 1,
                today,
                seen,
                trace,
            );
        }
        if at_fault && !cause_beneath {
            trace.causes.push(expectation.id.clone());
        }
        at_fault || cause_beneath
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::moves::{Move, MoveContext};
    use super::super::testing::{day, expectation, id, noon, sub};
    use super::*;
    use crate::testing::login;

    const NONE: MoveContext<'static> = MoveContext {
        cause: None,
        decision_exists: false,
    };

    fn agree(e: &mut Expectation) {
        let who = e.expected_of.answers().clone();
        let version = e.version;
        e.apply(Move::Agree, &who, version, &NONE, noon(2026, 12, 19))
            .unwrap();
    }

    /// Sam expects the feature of Bruno by 15 January; Bruno expects the
    /// signer of Berenice by the 6th; Berenice expects a review of Petra by
    /// the 4th. All agreed.
    fn chain() -> Vec<Expectation> {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        agree(&mut top);
        let mut signer = sub(&top, 2, "berenice", day(2027, 1, 6));
        agree(&mut signer);
        let mut review = sub(&signer, 3, "petra", day(2027, 1, 4));
        agree(&mut review);
        vec![top, signer, review]
    }

    #[test]
    fn should_list_sub_expectations_soonest_first_and_count_depth() {
        let mut all = chain();
        let mut other = sub(&all[0], 4, "petra", day(2027, 1, 3));
        agree(&mut other);
        all.push(other);
        let tree = Tree::new(&all);
        let below: Vec<_> = tree
            .children(&id(1))
            .iter()
            .map(|e| e.id.number())
            .collect();
        assert_eq!(below, [4, 2]);
        assert!(tree.children(&id(3)).is_empty());
        assert_eq!(tree.depth(&id(1)), 0);
        assert_eq!(tree.depth(&id(3)), 2);
        assert!(tree.get(&id(9)).is_none());
    }

    #[test]
    fn should_be_on_track_while_everything_beneath_is() {
        let all = chain();
        let tree = Tree::new(&all);
        let today = day(2027, 1, 3);
        assert_eq!(tree.standing(&id(1), today), Some(Standing::OnTrack));
        let trace = tree.trace(&id(1), today).unwrap();
        assert_eq!(trace.steps.len(), 1);
        assert!(trace.causes.is_empty());
        assert!(!trace.truncated);
    }

    #[test]
    fn should_be_at_risk_as_soon_as_something_beneath_is_late() {
        let all = chain();
        let tree = Tree::new(&all);
        // The 5th: the review (due the 4th) is late, nothing else is yet.
        let today = day(2027, 1, 5);
        assert_eq!(tree.standing(&id(3), today), Some(Standing::Late));
        assert_eq!(tree.standing(&id(2), today), Some(Standing::AtRisk));
        assert_eq!(tree.standing(&id(1), today), Some(Standing::AtRisk));

        let trace = tree.trace(&id(1), today).unwrap();
        let path: Vec<_> = trace
            .steps
            .iter()
            .map(|s| {
                (
                    s.expectation.number(),
                    s.depth,
                    s.standing,
                    s.troubles.clone(),
                )
            })
            .collect();
        assert_eq!(
            path,
            [
                (1, 0, Standing::AtRisk, vec![]),
                (2, 1, Standing::AtRisk, vec![]),
                (3, 2, Standing::Late, vec![Trouble::Late]),
            ]
        );
        assert_eq!(trace.causes, [id(3)]);
        assert_eq!(trace.steps[2].days_late, Some(1));
    }

    #[test]
    fn should_trace_a_missed_expectation_to_where_it_slipped_first() {
        let mut all = chain();
        let petra = login("petra");
        let berenice = login("berenice");
        let bruno = login("bruno");
        let sam = login("sam");

        // The review arrives on the 9th, five days late.
        let v = all[2].version;
        all[2]
            .apply(
                Move::Deliver { note: None },
                &petra,
                v,
                &NONE,
                noon(2027, 1, 9),
            )
            .unwrap();
        let v = all[2].version;
        all[2]
            .apply(Move::Confirm, &berenice, v, &NONE, noon(2027, 1, 9))
            .unwrap();
        // Berenice says why the signer is late, and names the review.
        let review = all[2].clone();
        let v = all[1].version;
        all[1]
            .apply(
                Move::Explain {
                    note: "The signer could not merge without the review.".to_owned(),
                    because: Some(Cause::Expectation {
                        expectation: review.id.clone(),
                    }),
                },
                &berenice,
                v,
                &MoveContext {
                    cause: Some(&review),
                    decision_exists: false,
                },
                noon(2027, 1, 10),
            )
            .unwrap();
        // Bruno names a decision too. Sam closes the feature as not met.
        let agent = SetByAgent {
            computer: None,
            thread: None,
        };
        let v = all[0].version;
        all[0]
            .apply_by_agent(
                Move::Explain {
                    note: "We also waited on the key choice.".to_owned(),
                    because: Some(Cause::Decision {
                        decision: DecisionId::service(15),
                    }),
                },
                &bruno,
                agent.clone(),
                v,
                &MoveContext {
                    cause: None,
                    decision_exists: true,
                },
                noon(2027, 1, 16),
            )
            .unwrap();
        let v = all[0].version;
        all[0]
            .apply(Move::Miss { note: None }, &sam, v, &NONE, noon(2027, 1, 18))
            .unwrap();

        let tree = Tree::new(&all);
        let trace = tree.trace(&id(1), day(2027, 1, 20)).unwrap();
        assert_eq!(trace.steps[0].explanations[0].set_by_agent, Some(agent));
        let path: Vec<_> = trace
            .steps
            .iter()
            .map(|s| {
                (
                    s.expectation.number(),
                    s.standing,
                    s.troubles.clone(),
                    s.named,
                )
            })
            .collect();
        assert_eq!(
            path,
            [
                (1, Standing::NotMet, vec![Trouble::NotMet], false),
                (2, Standing::Late, vec![Trouble::Late], false),
                (3, Standing::MetLate, vec![Trouble::MetLate], true),
            ]
        );
        // It slipped first at the review.
        assert_eq!(trace.causes, [id(3)]);
        assert_eq!(trace.decisions, [DecisionId::service(15)]);
        assert_eq!(trace.steps[0].days_late, Some(3));
        assert_eq!(trace.steps[2].days_late, Some(5));
        assert_eq!(
            trace.steps[1].explanations[0].note,
            "The signer could not merge without the review."
        );
    }

    #[test]
    fn should_end_the_trace_at_the_expectation_itself_when_nothing_beneath_explains_it() {
        let all = chain();
        let tree = Tree::new(&all);
        // Asked about the review alone, on a day it is late.
        let trace = tree.trace(&id(3), day(2027, 1, 8)).unwrap();
        assert_eq!(trace.steps.len(), 1);
        assert_eq!(trace.causes, [id(3)]);
        assert!(tree.trace(&id(9), day(2027, 1, 8)).is_none());
    }

    #[test]
    fn should_flag_a_sub_expectation_due_after_the_one_it_serves_or_declined() {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        agree(&mut top);
        let after = sub(&top, 2, "berenice", day(2027, 1, 20));
        let mut declined = sub(&top, 3, "petra", day(2027, 1, 10));
        let v = declined.version;
        declined
            .apply(
                Move::Decline {
                    reason: "Not mine.".to_owned(),
                },
                &login("petra"),
                v,
                &NONE,
                noon(2026, 12, 19),
            )
            .unwrap();
        let all = vec![top, after, declined];
        let tree = Tree::new(&all);
        let today = day(2026, 12, 20);
        assert_eq!(tree.standing(&id(1), today), Some(Standing::AtRisk));
        let trace = tree.trace(&id(1), today).unwrap();
        let found: Vec<_> = trace
            .steps
            .iter()
            .skip(1)
            .map(|s| (s.expectation.number(), s.troubles.clone()))
            .collect();
        assert_eq!(
            found,
            [
                (3, vec![Trouble::Declined]),
                (2, vec![Trouble::DueAfterParent]),
            ]
        );
        assert_eq!(trace.causes, [id(3), id(2)]);
    }

    #[test]
    fn should_flag_a_date_that_moved_and_one_never_agreed() {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        agree(&mut top);
        let mut moved = sub(&top, 2, "berenice", day(2027, 1, 6));
        let berenice = login("berenice");
        let bruno = login("bruno");
        let v = moved.version;
        moved
            .apply(
                Move::Counter {
                    due: day(2027, 1, 12),
                    reason: None,
                },
                &berenice,
                v,
                &NONE,
                noon(2026, 12, 19),
            )
            .unwrap();
        let v = moved.version;
        moved
            .apply(Move::Accept, &bruno, v, &NONE, noon(2026, 12, 19))
            .unwrap();
        let silent = sub(&top, 3, "petra", day(2026, 12, 22));
        let all = vec![top, moved, silent];
        let tree = Tree::new(&all);

        let trace = tree.trace(&id(1), day(2026, 12, 21)).unwrap();
        let found: Vec<_> = trace
            .steps
            .iter()
            .skip(1)
            .map(|s| (s.expectation.number(), s.troubles.clone()))
            .collect();
        assert_eq!(found, [(2, vec![Trouble::DateMoved])]);
        // A date the two agreed to move is shown, but nothing slipped there.
        assert!(trace.causes.is_empty());
        // And it is no risk by itself.
        assert_eq!(
            tree.standing(&id(1), day(2026, 12, 21)),
            Some(Standing::OnTrack)
        );
        assert_eq!(
            tree.standing(&id(1), day(2026, 12, 23)),
            Some(Standing::AtRisk)
        );

        // Once its date has passed with no answer, the silent one shows too.
        let trace = tree.trace(&id(1), day(2026, 12, 23)).unwrap();
        let found: Vec<_> = trace
            .steps
            .iter()
            .skip(1)
            .map(|s| (s.expectation.number(), s.troubles.clone()))
            .collect();
        assert_eq!(
            found,
            [
                (3, vec![Trouble::NeverAgreed]),
                (2, vec![Trouble::DateMoved]),
            ]
        );
    }

    #[test]
    fn should_leave_a_withdrawn_sub_expectation_out() {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        agree(&mut top);
        let mut gone = sub(&top, 2, "berenice", day(2027, 1, 20));
        let v = gone.version;
        gone.apply(
            Move::Withdraw { reason: None },
            &login("bruno"),
            v,
            &NONE,
            noon(2026, 12, 19),
        )
        .unwrap();
        let all = vec![top, gone];
        let tree = Tree::new(&all);
        assert_eq!(
            tree.standing(&id(1), day(2027, 1, 1)),
            Some(Standing::OnTrack)
        );
        assert_eq!(tree.trace(&id(1), day(2027, 1, 1)).unwrap().steps.len(), 1);
    }

    #[test]
    fn should_stop_at_the_depth_limit_and_say_so() {
        let mut all = vec![expectation(1, "sam", "bruno", day(2027, 3, 1))];
        agree(&mut all[0]);
        // A chain two deeper than the limit, each of the next person, the
        // deepest one late.
        let people = ["berenice", "bruno"];
        for depth in 1..=(MAX_TRACE_DEPTH as u64 + 1) {
            let parent = all.last().unwrap().clone();
            let of = people[((depth + 1) % 2) as usize];
            let mut next = sub(&parent, depth + 1, of, day(2027, 1, 10));
            agree(&mut next);
            all.push(next);
        }
        let tree = Tree::new(&all);
        let trace = tree.trace(&id(1), day(2027, 1, 20)).unwrap();
        assert!(trace.truncated);
        assert_eq!(trace.steps.len(), MAX_TRACE_DEPTH);
        assert_eq!(tree.depth(&all.last().unwrap().id), MAX_TRACE_DEPTH);
    }

    #[test]
    fn should_write_a_trace_in_camel_case() {
        let all = chain();
        let tree = Tree::new(&all);
        let json = serde_json::to_value(tree.trace(&id(1), day(2027, 1, 5)).unwrap()).unwrap();
        assert_eq!(json["of"], "E-1");
        assert_eq!(json["steps"][2]["troubles"][0], "late");
        assert_eq!(json["steps"][2]["daysLate"], 1);
        assert_eq!(json["steps"][0]["firstDue"], "2027-01-15");
        assert_eq!(json["steps"][0]["expectedOf"]["kind"], "person");
        assert_eq!(json["steps"][0]["standing"], "atRisk");
    }
}
