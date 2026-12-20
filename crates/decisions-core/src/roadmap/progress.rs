//! How far an epic, and a category, has got. Worked out from the records
//! each time, never stored.
//!
//! Each thing that belongs to an epic is open, done or dropped, or not
//! seen yet ([`ItemState`]):
//!
//! - an issue or a pull request by what an app last saw of it on GitHub
//!   ([`super::Sighting`], [`super::GithubState::progress`]): an issue
//!   closed as completed, or a merged pull request, is done; an issue
//!   closed as not planned or as a duplicate, or a pull request closed
//!   without merging, is dropped; anything open is open. One no app has
//!   reported yet is not seen.
//! - a decision, a question or an expectation by the register itself,
//!   with the rules each record already has (`is_open`): open while it is;
//!   once closed, done when it was answered (a decision with its answer, a
//!   question answered) or met (an expectation), and dropped otherwise
//!   (withdrawn, replaced, not a decision, declined, not met). One the
//!   register does not hold is not seen.
//!
//! [`EpicProgress`] counts them for one epic, all kinds together and by
//! kind. [`Rollup`] is what a category (or "no category") adds up to: its
//! areas, its epics by state, its items, the open epics with nothing in
//! them yet, and what is in the way of any of its epics.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{Area, Epic, InTheWay, Item, Join, StateKind, area_set};
use crate::decision::Decision;
use crate::expectation::{Expectation, State as ExpectationState};
use crate::ids::{DecisionId, ExpectationId, QuestionId};
use crate::question::{Question, State as QuestionState};

/// Where one thing that belongs to an epic stands. In JSON it is one word,
/// such as `done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    /// Still to do.
    Open,
    /// Finished: an issue closed as completed, a merged pull request, an
    /// answered decision or question, a met expectation.
    Done,
    /// Given up: closed without being done.
    Dropped,
    /// Not known yet: an issue or a pull request no app has reported, or
    /// a record the register does not hold.
    Unseen,
}

impl ItemState {
    /// Every state, in the order they are counted.
    pub const ALL: [ItemState; 4] = [
        ItemState::Done,
        ItemState::Open,
        ItemState::Dropped,
        ItemState::Unseen,
    ];

    /// The words shown to people beside the thing.
    pub fn label(self) -> &'static str {
        match self {
            ItemState::Open => "Open",
            ItemState::Done => "Done",
            ItemState::Dropped => "Dropped",
            ItemState::Unseen => "Not read yet",
        }
    }

    fn of(kind: StateKind) -> Self {
        match kind {
            StateKind::Open => ItemState::Open,
            StateKind::Done => ItemState::Done,
            StateKind::Dropped => ItemState::Dropped,
        }
    }
}

/// How many things are in each state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    /// Done.
    pub done: u32,
    /// Open.
    pub open: u32,
    /// Dropped.
    pub dropped: u32,
    /// Not seen yet.
    pub unseen: u32,
}

impl Tally {
    /// Counts one more thing in `state`.
    pub fn add(&mut self, state: ItemState) {
        let slot = match state {
            ItemState::Done => &mut self.done,
            ItemState::Open => &mut self.open,
            ItemState::Dropped => &mut self.dropped,
            ItemState::Unseen => &mut self.unseen,
        };
        *slot = slot.saturating_add(1);
    }

    /// Adds every count of `other`.
    pub fn add_all(&mut self, other: &Tally) {
        self.done = self.done.saturating_add(other.done);
        self.open = self.open.saturating_add(other.open);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.unseen = self.unseen.saturating_add(other.unseen);
    }

    /// How many things in all.
    pub fn total(&self) -> u32 {
        self.done
            .saturating_add(self.open)
            .saturating_add(self.dropped)
            .saturating_add(self.unseen)
    }
}

/// How far one epic has got: its items by state, all kinds together and
/// by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicProgress {
    /// Every item, whatever its kind.
    pub all: Tally,
    /// Its issues on GitHub.
    pub issues: Tally,
    /// Its pull requests on GitHub.
    pub pull_requests: Tally,
    /// Its decisions.
    pub decisions: Tally,
    /// Its questions.
    pub questions: Tally,
    /// Its expectations.
    pub expectations: Tally,
}

impl EpicProgress {
    /// The counts of these states of an epic's items.
    pub fn of(states: &[EpicItemState]) -> Self {
        let mut progress = EpicProgress::default();
        for entry in states {
            progress.all.add(entry.state);
            let kind = match entry.item {
                Item::Issue { .. } => &mut progress.issues,
                Item::PullRequest { .. } => &mut progress.pull_requests,
                Item::Decision { .. } => &mut progress.decisions,
                Item::Question { .. } => &mut progress.questions,
                Item::Expectation { .. } => &mut progress.expectations,
            };
            kind.add(entry.state);
        }
        progress
    }
}

/// Where one thing that belongs to an epic stands, and since when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicItemState {
    /// The thing.
    pub item: Item,
    /// Where it stands.
    pub state: ItemState,
    /// When it was done or dropped, when that is known: when it was merged
    /// or closed on GitHub, or when it was answered, met or closed here.
    /// `None` while it is open or not seen.
    pub at: Option<DateTime<Utc>>,
}

/// How many epics are in each state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicTally {
    /// Done.
    pub done: u32,
    /// Open.
    pub open: u32,
    /// Dropped.
    pub dropped: u32,
}

impl EpicTally {
    fn add(&mut self, kind: StateKind) {
        let slot = match kind {
            StateKind::Done => &mut self.done,
            StateKind::Open => &mut self.open,
            StateKind::Dropped => &mut self.dropped,
        };
        *slot = slot.saturating_add(1);
    }

    /// How many epics in all.
    pub fn total(&self) -> u32 {
        self.done
            .saturating_add(self.open)
            .saturating_add(self.dropped)
    }
}

/// What a part of the roadmap adds up to: a category, or the epics in
/// none. It counts every epic of that part, whatever a list of it shows,
/// so that "3 of 15 epics done" holds while only the open ones are listed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rollup {
    /// The areas of its epics, each once, in the order of [`Area::ALL`]:
    /// every area any of them is in, set or guessed.
    pub areas: Vec<Area>,
    /// Its epics by state.
    pub epics: EpicTally,
    /// The items of all its epics by state, each once: an issue or a pull
    /// request is in one epic only, and a decision, a question or an
    /// expectation in several of them counts once.
    pub items: Tally,
    /// How many of its open epics have nothing in them yet.
    pub empty_open_epics: u32,
    /// The open decisions, questions and expectations in the way of any
    /// of its epics, each once, in the order they were filed.
    pub in_the_way: InTheWay,
}

/// One epic as a [`Rollup`] counts it: the record, what is in its way,
/// and its progress.
pub type RollupPart<'a> = (&'a Epic, &'a InTheWay, &'a EpicProgress);

impl Rollup {
    /// What these epics add up to. `decisions`, `questions` and
    /// `expectations` are the register's, in the order they were filed:
    /// what is in the way is listed in that order.
    ///
    /// The items are each epic's issues and pull requests from its
    /// progress, and each decision, question and expectation joined to
    /// any of the epics once, by id, in the state the register gives it.
    pub fn of(
        parts: &[RollupPart<'_>],
        decisions: &[Decision],
        questions: &[Question],
        expectations: &[Expectation],
    ) -> Self {
        let mut rollup = Rollup::default();
        let mut areas: Vec<Area> = Vec::new();
        let mut decision_ids: HashSet<&DecisionId> = HashSet::new();
        let mut question_ids: HashSet<&QuestionId> = HashSet::new();
        let mut expectation_ids: HashSet<&ExpectationId> = HashSet::new();
        let states = StateIndex::new(decisions, questions, expectations);
        let mut shared: HashSet<&Item> = HashSet::new();
        for (epic, way, progress) in parts {
            areas.extend(epic.effective_areas().0);
            rollup.epics.add(epic.state.kind());
            rollup.items.add_all(&progress.issues);
            rollup.items.add_all(&progress.pull_requests);
            for join in &epic.items {
                if !join.item.in_one_epic_only() && shared.insert(&join.item) {
                    rollup.items.add(states.of(join).state);
                }
            }
            if epic.is_open() && epic.items.is_empty() {
                rollup.empty_open_epics = rollup.empty_open_epics.saturating_add(1);
            }
            decision_ids.extend(&way.decisions);
            question_ids.extend(&way.questions);
            expectation_ids.extend(&way.expectations);
        }
        rollup.areas = area_set(&areas);
        rollup.in_the_way = InTheWay {
            decisions: decisions
                .iter()
                .filter(|decision| decision_ids.contains(&decision.id))
                .map(|decision| decision.id.clone())
                .collect(),
            questions: questions
                .iter()
                .filter(|question| question_ids.contains(&question.id))
                .map(|question| question.id.clone())
                .collect(),
            expectations: expectations
                .iter()
                .filter(|expectation| expectation_ids.contains(&expectation.id))
                .map(|expectation| expectation.id.clone())
                .collect(),
        };
        rollup
    }
}

/// Where a decision stands for the roadmap, and since when: open while it
/// waits for its answer; once closed, done when it was answered and
/// dropped when it was withdrawn, replaced or found not to be a decision.
pub fn decision_state(decision: &Decision) -> (ItemState, Option<DateTime<Utc>>) {
    if decision.is_open() {
        (ItemState::Open, None)
    } else if decision.status.is_final() {
        (ItemState::Dropped, Some(decision.updated_at))
    } else {
        let at = decision
            .outcome
            .as_ref()
            .map_or(decision.updated_at, |outcome| outcome.decided_at);
        (ItemState::Done, Some(at))
    }
}

/// Where a question stands for the roadmap: open while it is, done once
/// answered, dropped when it was withdrawn.
pub fn question_state(question: &Question) -> (ItemState, Option<DateTime<Utc>>) {
    match question.state {
        QuestionState::Answered { .. } => (ItemState::Done, question.closed_at()),
        QuestionState::Withdrawn => (ItemState::Dropped, question.closed_at()),
        QuestionState::Asked | QuestionState::Clarifying => (ItemState::Open, None),
    }
}

/// Where an expectation stands for the roadmap: open while it is, done
/// once met, dropped when it closed any other way.
pub fn expectation_state(expectation: &Expectation) -> (ItemState, Option<DateTime<Utc>>) {
    if expectation.is_open() {
        (ItemState::Open, None)
    } else if matches!(expectation.state, ExpectationState::Met { .. }) {
        (ItemState::Done, expectation.closed_at())
    } else {
        (ItemState::Dropped, expectation.closed_at())
    }
}

/// Where an issue or a pull request stands for the roadmap, by what an app
/// last saw of it: not seen until one reported it.
pub fn github_item_state(join: &Join) -> (ItemState, Option<DateTime<Utc>>) {
    match &join.seen {
        None => (ItemState::Unseen, None),
        Some(seen) => {
            let state = ItemState::of(seen.state.progress());
            let at = (state != ItemState::Open)
                .then_some(seen.closed_at)
                .flatten();
            (state, at)
        }
    }
}

/// The states of the decisions, questions and expectations of a register,
/// by id, for looking up an epic's items.
#[derive(Debug, Clone, Default)]
pub struct StateIndex<'a> {
    decisions: HashMap<&'a DecisionId, (ItemState, Option<DateTime<Utc>>)>,
    questions: HashMap<&'a QuestionId, (ItemState, Option<DateTime<Utc>>)>,
    expectations: HashMap<&'a ExpectationId, (ItemState, Option<DateTime<Utc>>)>,
}

impl<'a> StateIndex<'a> {
    /// The index of these records.
    pub fn new(
        decisions: &'a [Decision],
        questions: &'a [Question],
        expectations: &'a [Expectation],
    ) -> Self {
        Self {
            decisions: decisions
                .iter()
                .map(|decision| (&decision.id, decision_state(decision)))
                .collect(),
            questions: questions
                .iter()
                .map(|question| (&question.id, question_state(question)))
                .collect(),
            expectations: expectations
                .iter()
                .map(|expectation| (&expectation.id, expectation_state(expectation)))
                .collect(),
        }
    }

    /// Where `join`'s item stands.
    pub fn of(&self, join: &Join) -> EpicItemState {
        let unseen = (ItemState::Unseen, None);
        let (state, at) = match &join.item {
            Item::Issue { .. } | Item::PullRequest { .. } => github_item_state(join),
            Item::Decision { decision } => *self.decisions.get(decision).unwrap_or(&unseen),
            Item::Question { question } => *self.questions.get(question).unwrap_or(&unseen),
            Item::Expectation { expectation } => {
                *self.expectations.get(expectation).unwrap_or(&unseen)
            }
        };
        EpicItemState {
            item: join.item.clone(),
            state,
            at,
        }
    }

    /// Where each of `epic`'s items stands, in the order they were joined.
    pub fn states_of(&self, epic: &Epic) -> Vec<EpicItemState> {
        epic.items.iter().map(|join| self.of(join)).collect()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::{epic, issue, noon, person, pull_request, sighting};
    use super::super::way::testing::{asked, expected, waiting};
    use super::super::{EpicChange, GithubState, Source};
    use super::*;
    use crate::expectation::testing::day;
    use crate::expectation::{Move as ExpectationMove, MoveContext};
    use crate::question::Move as QuestionMove;
    use crate::status::Status;
    use crate::testing::{login, repo};

    fn joined(mut epic: Epic, items: Vec<Item>) -> Epic {
        for item in items {
            let version = epic.version;
            epic.join(item, &person("sam"), version, noon(2026, 12, 18))
                .unwrap();
        }
        epic
    }

    #[test]
    fn should_say_where_each_item_stands_by_github_and_by_the_register() {
        let decision = |number: u64| Item::Decision {
            decision: DecisionId::service(number),
        };
        let mut epic = joined(
            epic(1, "sam"),
            vec![
                issue(1),
                issue(2),
                issue(3),
                pull_request(4),
                pull_request(5),
                pull_request(6),
                decision(1),
                decision(2),
                decision(3),
                Item::Question {
                    question: QuestionId::numbered(1),
                },
                Item::Question {
                    question: QuestionId::numbered(2),
                },
                Item::Expectation {
                    expectation: ExpectationId::numbered(1),
                },
                Item::Expectation {
                    expectation: ExpectationId::numbered(2),
                },
                decision(9),
            ],
        );
        epic.see_item(&issue(1), sighting("Done", GithubState::Completed, 19));
        epic.see_item(
            &issue(2),
            sighting("Not planned", GithubState::NotPlanned, 19),
        );
        epic.see_item(
            &pull_request(4),
            sighting("Merged", GithubState::Merged, 19),
        );
        epic.see_item(
            &pull_request(5),
            sighting("Closed", GithubState::Closed, 19),
        );
        epic.see_item(&pull_request(6), sighting("Open", GithubState::Open, 19));

        let mut answered = waiting(1, None);
        answered.status = Status::Done;
        let open = waiting(2, None);
        let mut withdrawn = waiting(3, None);
        withdrawn.status = Status::Withdrawn;
        let decisions = [answered, open, withdrawn];
        let mut question = asked(1, None);
        question
            .apply(
                QuestionMove::Answer {
                    choice: Some(0),
                    text: None,
                },
                &login("petra"),
                1,
                noon(2026, 12, 19),
            )
            .unwrap();
        let questions = [question, asked(2, None)];
        let mut declined = expected(1, None, day(2027, 1, 15));
        declined
            .apply(
                ExpectationMove::Decline {
                    reason: "Not this quarter.".to_owned(),
                },
                &login("bruno"),
                1,
                &MoveContext::default(),
                noon(2026, 12, 19),
            )
            .unwrap();
        let expectations = [declined, expected(2, None, day(2027, 1, 15))];

        let index = StateIndex::new(&decisions, &questions, &expectations);
        let states: Vec<ItemState> = index
            .states_of(&epic)
            .iter()
            .map(|entry| entry.state)
            .collect();
        use ItemState::{Done, Dropped, Open, Unseen};
        assert_eq!(
            states,
            [
                Done, Dropped, Unseen, Done, Dropped, Open, Done, Open, Dropped, Done, Open,
                Dropped, Open, Unseen
            ]
        );
        let all = index.states_of(&epic);
        // Done and dropped ones say when; open and unseen ones do not.
        assert_eq!(all[0].at, Some(noon(2026, 12, 19)));
        assert_eq!(all[5].at, None);
        assert_eq!(all[2].at, None);
        assert_eq!(all[9].at, Some(noon(2026, 12, 19)));

        let progress = EpicProgress::of(&all);
        assert_eq!(
            progress.all,
            Tally {
                done: 4,
                open: 4,
                dropped: 4,
                unseen: 2
            }
        );
        assert_eq!(progress.all.total(), 14);
        assert_eq!(
            progress.issues,
            Tally {
                done: 1,
                open: 0,
                dropped: 1,
                unseen: 1
            }
        );
        assert_eq!(progress.pull_requests.done, 1);
        assert_eq!(progress.decisions.unseen, 1);
        assert_eq!(progress.questions.open, 1);
        assert_eq!(progress.expectations.dropped, 1);
        let json = serde_json::to_value(progress).unwrap();
        assert_eq!(json["pullRequests"]["dropped"], 1);
        assert_eq!(json["all"]["unseen"], 2);
        assert_eq!(serde_json::to_value(all[2].state).unwrap(), "unseen");
    }

    #[test]
    fn should_add_up_a_part_of_the_roadmap_whatever_a_list_shows() {
        let decisions = [waiting(1, None), waiting(2, None), waiting(3, None)];
        let empty = epic(1, "sam");
        let mut done = joined(epic(2, "sam"), vec![issue(1), pull_request(2)]);
        done.see_item(&issue(1), sighting("Done", GithubState::Completed, 19));
        let version = done.version;
        done.apply(
            vec![
                EpicChange::State(StateKind::Done),
                EpicChange::Project(Some(repo("dashpay/dashj"))),
            ],
            &person("sam"),
            version,
            noon(2026, 12, 20),
        )
        .unwrap();
        let mut dropped = epic(3, "sam");
        dropped
            .apply(
                vec![
                    EpicChange::State(StateKind::Dropped),
                    EpicChange::Areas(vec![Area::Core]),
                ],
                &Source::Machine,
                1,
                noon(2026, 12, 20),
            )
            .unwrap();
        let index = StateIndex::new(&decisions, &[], &[]);
        let progress: Vec<EpicProgress> = [&empty, &done, &dropped]
            .iter()
            .map(|epic| EpicProgress::of(&index.states_of(epic)))
            .collect();
        // Two epics name decisions out of their filing order; one twice.
        let ways = [
            InTheWay {
                decisions: vec![DecisionId::service(3), DecisionId::service(1)],
                ..InTheWay::default()
            },
            InTheWay {
                decisions: vec![DecisionId::service(1)],
                ..InTheWay::default()
            },
            InTheWay::default(),
        ];
        let parts: Vec<RollupPart<'_>> = vec![
            (&empty, &ways[0], &progress[0]),
            (&done, &ways[1], &progress[1]),
            (&dropped, &ways[2], &progress[2]),
        ];
        let rollup = Rollup::of(&parts, &decisions, &[], &[]);
        assert_eq!(rollup.areas, vec![Area::Mobile, Area::Platform, Area::Core]);
        assert_eq!(
            rollup.epics,
            EpicTally {
                done: 1,
                open: 1,
                dropped: 1
            }
        );
        assert_eq!(rollup.epics.total(), 3);
        assert_eq!(
            rollup.items,
            Tally {
                done: 1,
                open: 0,
                dropped: 0,
                unseen: 1
            }
        );
        assert_eq!(rollup.empty_open_epics, 1);
        assert_eq!(
            rollup.in_the_way.decisions,
            vec![DecisionId::service(1), DecisionId::service(3)]
        );
        assert_eq!(Rollup::of(&[], &decisions, &[], &[]), Rollup::default());
    }

    #[test]
    fn should_say_each_item_state_in_words() {
        let labels: Vec<&str> = ItemState::ALL.into_iter().map(ItemState::label).collect();
        assert_eq!(labels, ["Done", "Open", "Dropped", "Not read yet"]);
    }
}
