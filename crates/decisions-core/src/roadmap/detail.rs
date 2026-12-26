//! What a part of the roadmap (a category, or the epics in none) has done
//! and what it has left, item by item. The Goals screen shows each
//! category as a goal with it. Worked out, never stored, and only in a
//! roadmap read that asks for it (`ReadRoadmapQuery::detail`), which keeps
//! the roadmap's own list small.
//!
//! - [`PartDetail::done`]: the finished items of every epic of the part,
//!   whatever state the epic is in, oldest first. One whose day is not
//!   known comes after those whose day is, in the order of the epics and
//!   of their joining.
//! - [`PartDetail::left`]: the open items, and those not read yet, of its
//!   open epics, epic by epic in the order of the part's epics, and each
//!   epic's in the order they were joined. A done or dropped epic has
//!   nothing left: a person said it is over.
//! - [`PartDetail::empty_epics`]: its open epics with nothing in them yet.
//! - [`PartDetail::yours`]: whether the viewer decides one of the open
//!   decisions in the way of any of its epics.
//!
//! A dropped item is in neither list. A decision, a question or an
//! expectation joined to several epics of the part is listed once, under
//! the first of them in the part's order that lists it, as the part's
//! [`super::Rollup`] counts it once. Where each item stands is
//! [`super::progress`]'s rule, and so is when it was done.
//!
//! [`tasks_of`] is the same for one epic: everything that belongs to it,
//! each with its title, in the order to read them. The Goals screen shows
//! it when an epic is opened in place.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{Epic, EpicItemState, InTheWay, Item, ItemState};
use crate::decision::Decision;
use crate::expectation::Expectation;
use crate::ids::{DecisionId, EpicId, ExpectationId, Login, QuestionId};
use crate::question::Question;

/// One thing that belongs to an epic of a part, as the part's detail lists
/// it: the epic it is in, what it is, its title when one is known, and
/// where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartItem {
    /// The epic it belongs to.
    pub epic: EpicId,
    /// The thing.
    pub item: Item,
    /// Its title: for an issue or a pull request, what an app last saw of
    /// it on GitHub; for a decision or a question, its question; for an
    /// expectation, what is expected. `None` when it is not known.
    pub title: Option<String>,
    /// Where it stands.
    pub state: ItemState,
    /// When it was done, when that is known. `None` for one still open or
    /// not read yet.
    pub at: Option<DateTime<Utc>>,
}

/// What a part of the roadmap has done and has left, item by item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartDetail {
    /// Its finished items, oldest first; those whose day is not known last.
    pub done: Vec<PartItem>,
    /// The open items and those not read yet of its open epics, epic by
    /// epic in the order of the part's epics, each epic's in the order
    /// they were joined.
    pub left: Vec<PartItem>,
    /// Its open epics with nothing in them yet, in the order of the part's
    /// epics.
    pub empty_epics: Vec<EpicId>,
    /// True when the viewer decides one of the open decisions in the way
    /// of any of its epics.
    pub yours: bool,
}

/// One epic of a part as its detail reads it: the record, and where each
/// of its items stands, in the order they were joined.
pub type DetailPart<'a> = (&'a Epic, &'a [EpicItemState]);

/// The register's decisions, questions and expectations by id, for the
/// titles of an epic's items and for who decides what is in its way.
#[derive(Debug, Clone, Default)]
pub struct Records<'a> {
    decisions: HashMap<&'a DecisionId, &'a Decision>,
    questions: HashMap<&'a QuestionId, &'a Question>,
    expectations: HashMap<&'a ExpectationId, &'a Expectation>,
}

impl<'a> Records<'a> {
    /// The index of these records.
    pub fn new(
        decisions: &'a [Decision],
        questions: &'a [Question],
        expectations: &'a [Expectation],
    ) -> Self {
        Self {
            decisions: decisions.iter().map(|d| (&d.id, d)).collect(),
            questions: questions.iter().map(|q| (&q.id, q)).collect(),
            expectations: expectations.iter().map(|e| (&e.id, e)).collect(),
        }
    }

    /// The title of a decision, a question or an expectation the register
    /// holds. `None` for an issue or a pull request, and for a record it
    /// does not hold.
    pub(crate) fn title_of(&self, item: &Item) -> Option<String> {
        let text = match item {
            Item::Issue { .. } | Item::PullRequest { .. } => return None,
            Item::Decision { decision } => self.decisions.get(decision)?.question.as_str(),
            Item::Question { question } => self.questions.get(question)?.question.as_str(),
            Item::Expectation { expectation } => self.expectations.get(expectation)?.what.as_str(),
        };
        Some(text.trim().to_owned())
    }
}

/// The tasks of one epic: everything that belongs to it, each with its
/// title and where it stands, in the order to read them. First what is
/// left, the open items and those not read yet, in the order they were
/// joined; then what is done, newest first, those whose day is not known
/// after those whose day is; last what was dropped, in the order joined.
/// `states` are the epic's, in the order joined.
pub fn tasks_of(epic: &Epic, states: &[EpicItemState], records: &Records<'_>) -> Vec<PartItem> {
    let entries: Vec<PartItem> = epic
        .items
        .iter()
        .zip(states.iter())
        .map(|(join, state)| PartItem {
            epic: epic.id.clone(),
            item: join.item.clone(),
            title: match &join.seen {
                Some(seen) => Some(seen.title.clone()),
                None => records.title_of(&join.item),
            },
            state: state.state,
            at: state.at,
        })
        .collect();
    let of = |wanted: fn(ItemState) -> bool| {
        entries
            .iter()
            .filter(move |entry| wanted(entry.state))
            .cloned()
    };
    let mut done: Vec<PartItem> = of(|state| state == ItemState::Done).collect();
    // Newest first, those with no day last; the sort is stable, so what is
    // still equal keeps the order of joining.
    done.sort_by_key(|entry| (entry.at.is_none(), std::cmp::Reverse(entry.at)));
    of(|state| matches!(state, ItemState::Open | ItemState::Unseen))
        .chain(done)
        .chain(of(|state| state == ItemState::Dropped))
        .collect()
}

impl PartDetail {
    /// The detail of a part: `parts` are its epics in the part's order,
    /// `in_the_way` what its rollup says is in their way, and `viewer` who
    /// is reading.
    pub fn of(
        parts: &[DetailPart<'_>],
        in_the_way: &InTheWay,
        records: &Records<'_>,
        viewer: &Login,
    ) -> Self {
        let mut detail = PartDetail::default();
        // What is in several epics is listed once.
        let mut listed: HashSet<&Item> = HashSet::new();
        for (epic, states) in parts {
            if epic.is_open() && epic.items.is_empty() {
                detail.empty_epics.push(epic.id.clone());
            }
            for (join, state) in epic.items.iter().zip(states.iter()) {
                if !join.item.in_one_epic_only() && listed.contains(&join.item) {
                    continue;
                }
                let entry = || PartItem {
                    epic: epic.id.clone(),
                    item: join.item.clone(),
                    title: match &join.seen {
                        Some(seen) => Some(seen.title.clone()),
                        None => records.title_of(&join.item),
                    },
                    state: state.state,
                    at: state.at,
                };
                let list = match state.state {
                    ItemState::Done => &mut detail.done,
                    ItemState::Open | ItemState::Unseen if epic.is_open() => &mut detail.left,
                    ItemState::Open | ItemState::Unseen | ItemState::Dropped => continue,
                };
                list.push(entry());
                listed.insert(&join.item);
            }
        }
        // Oldest first, those with no day last; the sort is stable, so what
        // is still equal keeps the order of the epics and of their joining.
        detail
            .done
            .sort_by_key(|entry| (entry.at.is_none(), entry.at));
        detail.yours = in_the_way.decisions.iter().any(|id| {
            records
                .decisions
                .get(id)
                .is_some_and(|decision| decision.is_open() && decision.is_decider(viewer))
        });
        detail
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::{epic, issue, noon, person, pull_request};
    use super::super::way::testing::{asked, waiting};
    use super::super::{EpicChange, GithubState, Sighting, StateKind};
    use super::*;
    use crate::roadmap::progress::StateIndex;
    use crate::status::Status;
    use crate::testing::login;

    fn joined(mut epic: Epic, items: Vec<Item>) -> Epic {
        for item in items {
            let version = epic.version;
            epic.join(item, &person("sam"), version, noon(2026, 12, 18))
                .unwrap();
        }
        epic
    }

    fn closed(mut epic: Epic, kind: StateKind) -> Epic {
        let version = epic.version;
        epic.apply(
            vec![EpicChange::State(kind)],
            &person("sam"),
            version,
            noon(2026, 12, 20),
        )
        .unwrap();
        epic
    }

    fn ids(items: &[PartItem]) -> Vec<String> {
        items
            .iter()
            .map(|entry| format!("{} {}", entry.epic, entry.item.describe()))
            .collect()
    }

    /// Seen at noon on 20 December, and closed at noon on that `december`
    /// day when it is closed and `december` is given.
    fn seen_on(title: &str, state: GithubState, december: Option<u32>) -> Sighting {
        Sighting {
            title: title.to_owned(),
            state,
            closed_at: december
                .filter(|_| state != GithubState::Open)
                .map(|day| noon(2026, 12, day)),
            observed_at: noon(2026, 12, 20),
        }
    }

    #[test]
    fn should_list_what_is_done_oldest_first_and_what_is_left_epic_by_epic() {
        let decision = |number: u64| Item::Decision {
            decision: DecisionId::service(number),
        };
        let mut first = joined(
            epic(1, "sam"),
            vec![issue(1), pull_request(2), decision(1), issue(3), issue(4)],
        );
        first.see_item(
            &issue(1),
            seen_on("Key registry", GithubState::Completed, Some(19)),
        );
        first.see_item(
            &pull_request(2),
            seen_on("Signer", GithubState::Merged, Some(17)),
        );
        first.see_item(&issue(3), seen_on("Migration", GithubState::Open, None));
        first.see_item(
            &issue(4),
            seen_on("Old idea", GithubState::NotPlanned, Some(19)),
        );
        let mut second = joined(
            epic(2, "sam"),
            vec![pull_request(5), pull_request(6), issue(9)],
        );
        second.see_item(
            &pull_request(5),
            seen_on("Witness", GithubState::Merged, Some(18)),
        );
        // Done, but GitHub did not say when.
        second.see_item(&issue(9), seen_on("Fees", GithubState::Completed, None));
        // A done epic: what is still open in it is not left.
        let mut over = joined(epic(3, "sam"), vec![pull_request(7), issue(8)]);
        over.see_item(
            &pull_request(7),
            seen_on("Done there", GithubState::Merged, Some(16)),
        );
        let over = closed(over, StateKind::Done);
        let empty = epic(4, "sam");
        let empty_dropped = closed(epic(5, "sam"), StateKind::Dropped);

        let mut answered = waiting(1, None);
        answered.status = Status::Done;
        answered.updated_at = noon(2026, 12, 21);
        let decisions = [answered];
        let index = StateIndex::new(&decisions, &[], &[]);
        let epics = [first, second, over, empty, empty_dropped];
        let states: Vec<Vec<EpicItemState>> = epics.iter().map(|e| index.states_of(e)).collect();
        let parts: Vec<DetailPart<'_>> = epics
            .iter()
            .zip(states.iter())
            .map(|(epic, states)| (epic, states.as_slice()))
            .collect();
        let records = Records::new(&decisions, &[], &[]);
        let detail = PartDetail::of(&parts, &InTheWay::default(), &records, &login("sam"));

        assert_eq!(
            ids(&detail.done),
            [
                "R-3 pull request dashpay/platform#7",
                "R-1 pull request dashpay/platform#2",
                "R-2 pull request dashpay/platform#5",
                "R-1 issue dashpay/platform#1",
                "R-1 decision D-1",
                "R-2 issue dashpay/platform#9",
            ]
        );
        assert_eq!(detail.done[1].title.as_deref(), Some("Signer"));
        assert_eq!(
            detail.done[4].title.as_deref(),
            Some(decisions[0].question.as_str())
        );
        assert_eq!(detail.done[4].at, Some(noon(2026, 12, 21)));
        assert_eq!(detail.done[5].at, None);
        // Open and not read yet, of open epics only, epic by epic.
        assert_eq!(
            ids(&detail.left),
            [
                "R-1 issue dashpay/platform#3",
                "R-2 pull request dashpay/platform#6"
            ]
        );
        assert_eq!(detail.left[1].state, ItemState::Unseen);
        assert_eq!(detail.left[1].title, None);
        assert_eq!(detail.left[0].at, None);
        assert_eq!(detail.empty_epics, vec![EpicId::numbered(4)]);
        assert!(!detail.yours);

        let json = serde_json::to_value(&detail).unwrap();
        assert_eq!(json["done"][0]["epic"], "R-3");
        assert_eq!(json["done"][0]["state"], "done");
        assert_eq!(json["emptyEpics"], serde_json::json!(["R-4"]));
        assert_eq!(json["left"][1]["title"], serde_json::Value::Null);
    }

    #[test]
    fn should_list_what_is_in_several_epics_once_under_the_first_that_lists_it() {
        let decision = |number: u64| Item::Decision {
            decision: DecisionId::service(number),
        };
        // D-1 is done, D-2 open; both are in a done epic first, then in an
        // open one.
        let over = closed(
            joined(epic(1, "sam"), vec![decision(1), decision(2)]),
            StateKind::Done,
        );
        let open = joined(epic(2, "sam"), vec![decision(2), decision(1)]);
        let also = joined(epic(3, "sam"), vec![decision(2)]);
        let mut answered = waiting(1, None);
        answered.status = Status::Done;
        let decisions = [answered, waiting(2, None)];
        let index = StateIndex::new(&decisions, &[], &[]);
        let epics = [over, open, also];
        let states: Vec<Vec<EpicItemState>> = epics.iter().map(|e| index.states_of(e)).collect();
        let parts: Vec<DetailPart<'_>> = epics
            .iter()
            .zip(states.iter())
            .map(|(epic, states)| (epic, states.as_slice()))
            .collect();
        let records = Records::new(&decisions, &[], &[]);
        let detail = PartDetail::of(&parts, &InTheWay::default(), &records, &login("sam"));
        assert_eq!(ids(&detail.done), ["R-1 decision D-1"]);
        // Not left in the done epic; left once, in the first open one.
        assert_eq!(ids(&detail.left), ["R-2 decision D-2"]);
    }

    #[test]
    fn should_say_it_is_yours_only_when_the_viewer_decides_an_open_decision_in_its_way() {
        let open = waiting(1, None);
        let mut answered = waiting(2, None);
        answered.status = Status::Done;
        let decider = open.decider.clone();
        let decisions = [open, answered.clone()];
        let questions = [asked(1, None)];
        let records = Records::new(&decisions, &questions, &[]);
        let way = |ids: Vec<DecisionId>| InTheWay {
            decisions: ids,
            questions: vec![QuestionId::numbered(1)],
            ..InTheWay::default()
        };
        let yours = |way: &InTheWay, who: &Login| PartDetail::of(&[], way, &records, who).yours;
        assert!(yours(&way(vec![DecisionId::service(1)]), &decider));
        assert!(!yours(
            &way(vec![DecisionId::service(1)]),
            &login("nobody-else")
        ));
        // A closed one, or one the register does not hold, is nobody's.
        assert!(!yours(
            &way(vec![DecisionId::service(2)]),
            &answered.decider
        ));
        assert!(!yours(&way(vec![DecisionId::service(9)]), &decider));
    }
}

/// Pins the JSON of a roadmap read with its detail: the records in, the
/// view out, written exactly as the fixture file shows it. The UI's mock
/// reads the records from the file, lays the roadmap out by its own copy
/// of these rules, and must come out as the file shows it.
#[cfg(test)]
mod wire {
    use chrono::{DateTime, Utc};
    use pretty_assertions::assert_eq;
    use serde::Serialize;

    use super::super::testing::{category, issue, new_epic, noon, person, pull_request};
    use super::super::way::testing::{asked, expected, waiting};
    use super::super::{Area, Category, Epic, EpicChange, GithubState, Item, Sighting, StateKind};
    use crate::api::{EpicFilter, ReadRoadmapQuery, RoadmapView, RoadmapWorld};
    use crate::decision::Decision;
    use crate::expectation::Expectation;
    use crate::expectation::testing::day;
    use crate::ids::{DecisionId, EpicId, ExpectationId, Login, QuestionId};
    use crate::question::{Move as QuestionMove, Question};
    use crate::testing::login;

    const DETAIL_JSON: &str = include_str!("../../tests/fixtures/roadmap-detail.json");

    /// The records, who reads them and when.
    struct Case {
        now: DateTime<Utc>,
        viewer: Login,
        categories: Vec<Category>,
        epics: Vec<Epic>,
        decisions: Vec<Decision>,
        questions: Vec<Question>,
        expectations: Vec<Expectation>,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Wire<'a> {
        now: DateTime<Utc>,
        viewer: &'a Login,
        categories: &'a [Category],
        epics: &'a [Epic],
        decisions: &'a [Decision],
        questions: &'a [Question],
        expectations: &'a [Expectation],
        query: &'a ReadRoadmapQuery,
        view: &'a RoadmapView,
    }

    fn seen(title: &str, state: GithubState, december: Option<u32>) -> Sighting {
        Sighting {
            title: title.to_owned(),
            state,
            closed_at: december.map(|day| noon(2026, 12, day)),
            observed_at: noon(2026, 12, 20),
        }
    }

    /// Two categories and an epic in none. In PQAI: "Identity keys", open,
    /// with a merged pull request, an issue closed as completed, an open
    /// issue, Sam's open decision D-1 and Q-1, answered; "Segwit", done,
    /// with one merged pull request and an issue nobody read; and "Hybrid
    /// signatures", open with nothing in it. In Wallets: "Backups", open,
    /// with an open expectation and an issue not read yet. In none:
    /// "Loose", with an issue closed as not planned. Sam reads it.
    ///
    /// By version: "Identity keys" is planned for "Platform v5.2.0" and
    /// "Segwit" for "platform v5.2.0", which is the same version; "Hybrid
    /// signatures" for "Core v24"; "Backups" and "Loose" for none.
    fn example() -> Case {
        let sam = person("sam");
        let make = |number: u64, title: &str, name: Option<&str>, areas: Vec<Area>| {
            let mut fresh = new_epic(title);
            fresh.category = name.map(category);
            fresh.areas = areas;
            Epic::from_new(
                fresh,
                EpicId::numbered(number),
                sam.clone(),
                noon(2026, 12, 10),
            )
            .unwrap()
        };
        let join = |epic: &mut Epic, items: Vec<Item>| {
            for item in items {
                let version = epic.version;
                epic.join(item, &sam, version, noon(2026, 12, 11)).unwrap();
            }
        };
        let plan = |epic: &mut Epic, release: &str| {
            let version = epic.version;
            epic.apply(
                vec![EpicChange::Release(Some(release.to_owned()))],
                &sam,
                version,
                noon(2026, 12, 12),
            )
            .unwrap();
        };
        let categories = vec![
            Category::put(
                None,
                category("pqai"),
                "PQAI",
                None,
                &sam,
                noon(2026, 12, 10),
            )
            .unwrap(),
            Category::put(
                None,
                category("wallets"),
                "Wallets",
                None,
                &sam,
                noon(2026, 12, 10),
            )
            .unwrap(),
        ];

        let mut keys = make(
            1,
            "Identity keys",
            Some("pqai"),
            vec![Area::Platform, Area::Mobile],
        );
        join(
            &mut keys,
            vec![
                pull_request(6101),
                issue(7101),
                issue(7102),
                Item::Decision {
                    decision: DecisionId::service(1),
                },
                Item::Question {
                    question: QuestionId::numbered(1),
                },
            ],
        );
        keys.see_item(
            &pull_request(6101),
            seen(
                "feat(identity): hybrid signer",
                GithubState::Merged,
                Some(17),
            ),
        );
        keys.see_item(
            &issue(7101),
            seen("Key type registry", GithubState::Completed, Some(19)),
        );
        keys.see_item(
            &issue(7102),
            seen("Wallet migration", GithubState::Open, None),
        );
        plan(&mut keys, "Platform v5.2.0");

        let mut segwit = make(2, "Segwit", Some("pqai"), Vec::new());
        join(&mut segwit, vec![pull_request(6140), issue(7131)]);
        segwit.see_item(
            &pull_request(6140),
            seen(
                "feat(segwit): witness serialization",
                GithubState::Merged,
                Some(14),
            ),
        );
        plan(&mut segwit, "platform v5.2.0");
        let version = segwit.version;
        segwit
            .apply(
                vec![EpicChange::State(StateKind::Done)],
                &sam,
                version,
                noon(2026, 12, 15),
            )
            .unwrap();

        let mut hybrid = make(3, "Hybrid signatures", Some("pqai"), vec![Area::Core]);
        plan(&mut hybrid, "Core v24");

        let mut backups = make(4, "Backups", Some("wallets"), vec![Area::Mobile]);
        join(
            &mut backups,
            vec![
                Item::Expectation {
                    expectation: ExpectationId::numbered(1),
                },
                issue(7150),
            ],
        );

        let mut loose = make(5, "Loose", None, Vec::new());
        join(&mut loose, vec![issue(7160)]);
        loose.see_item(
            &issue(7160),
            seen("An old idea", GithubState::NotPlanned, Some(16)),
        );

        let mut question = asked(1, None);
        question
            .apply(
                QuestionMove::Answer {
                    choice: Some(0),
                    text: None,
                },
                &login("petra"),
                1,
                noon(2026, 12, 18),
            )
            .unwrap();

        Case {
            now: noon(2026, 12, 20),
            viewer: login("sam"),
            categories,
            epics: vec![keys, segwit, hybrid, backups, loose],
            decisions: vec![waiting(1, None)],
            questions: vec![question],
            expectations: vec![expected(1, None, day(2027, 1, 15))],
        }
    }

    fn query() -> ReadRoadmapQuery {
        ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            detail: Some(true),
            releases: Some(true),
            ..ReadRoadmapQuery::default()
        }
    }

    fn view_of(case: &Case) -> RoadmapView {
        let world = RoadmapWorld::new(&case.decisions, &case.questions, &case.expectations);
        RoadmapView::read(
            &case.categories,
            &case.epics,
            &query(),
            &case.viewer,
            &world,
            case.now,
        )
    }

    fn pretty(case: &Case) -> String {
        let view = view_of(case);
        let mut text = serde_json::to_string_pretty(&Wire {
            now: case.now,
            viewer: &case.viewer,
            categories: &case.categories,
            epics: &case.epics,
            decisions: &case.decisions,
            questions: &case.questions,
            expectations: &case.expectations,
            query: &query(),
            view: &view,
        })
        .unwrap();
        text.push('\n');
        text
    }

    #[test]
    fn should_write_the_example_and_its_detail_exactly_as_the_fixture_shows() {
        assert_eq!(pretty(&example()), DETAIL_JSON);
    }

    /// The size of a read today's roadmap gives, with and without the
    /// detail: 32 epics, imported from GitHub, in six categories, with 130
    /// issues and pull requests joined and seen (half of them done) and a
    /// few decisions, questions and expectations. The Goals screen reads it
    /// on a phone, so it is held under a bound.
    #[test]
    fn should_keep_a_read_with_its_detail_small_enough_for_a_phone() {
        let sam = person("sam");
        let names = [
            "pqai",
            "wallets",
            "core-platform",
            "sdk",
            "evonodes",
            "tokens",
        ];
        let categories: Vec<Category> = names
            .iter()
            .map(|name| {
                Category::put(None, category(name), name, None, &sam, noon(2026, 12, 1)).unwrap()
            })
            .collect();
        let mut epics = Vec::new();
        let mut joined = 0;
        for number in 1..=32u64 {
            let mut epic = Epic::from_issue(
                super::super::testing::issue_ref(7000 + number),
                super::super::testing::seen(
                    7000 + number,
                    "Epic: post-quantum identity keys for every wallet and node",
                    true,
                ),
                EpicId::numbered(number),
                noon(2026, 12, 1),
            )
            .unwrap();
            let version = epic.version;
            epic.apply(
                vec![
                    EpicChange::Category(Some(category(names[(number % 6) as usize]))),
                    EpicChange::Summary(Some(
                        "Identity keys that stay safe against a quantum computer, from the protocol to the wallets.".to_owned(),
                    )),
                ],
                &sam,
                version,
                noon(2026, 12, 2),
            )
            .unwrap();
            let count = if number <= 2 { 4 } else { 4 + (number % 2) };
            for index in 0..count {
                if joined == 130 {
                    break;
                }
                joined += 1;
                let item = if index % 2 == 0 {
                    pull_request(6000 + joined)
                } else {
                    issue(8000 + joined)
                };
                let version = epic.version;
                epic.join(item.clone(), &sam, version, noon(2026, 12, 3))
                    .unwrap();
                let state = match (index % 2 == 0, joined % 2 == 0) {
                    (true, true) => GithubState::Merged,
                    (false, true) => GithubState::Completed,
                    _ => GithubState::Open,
                };
                let closed = (state != GithubState::Open).then_some(18);
                epic.see_item(
                    &item,
                    seen(
                        "feat(identity): hybrid signer for identity keys",
                        state,
                        closed,
                    ),
                );
            }
            epics.push(epic);
        }
        assert_eq!(joined, 130);
        let decisions: Vec<Decision> = (1..=6).map(|number| waiting(number, Some(7001))).collect();
        let questions: Vec<Question> = (1..=3).map(|number| asked(number, Some(7002))).collect();
        let expectations: Vec<Expectation> = (1..=3)
            .map(|number| expected(number, Some(7003), day(2027, 1, 15)))
            .collect();
        let world = RoadmapWorld::new(&decisions, &questions, &expectations);
        let size = |query: &ReadRoadmapQuery| {
            let view = RoadmapView::read(
                &categories,
                &epics,
                query,
                &login("sam"),
                &world,
                noon(2026, 12, 20),
            );
            serde_json::to_string(&view).unwrap().len()
        };
        let roadmap = size(&ReadRoadmapQuery::default());
        let goals = size(&query());
        println!(
            "roadmap list (open): {roadmap} bytes; goals read (all, with detail): {goals} bytes"
        );
        // Measured at 81,380 and 104,577 bytes when this was written: the
        // detail adds about a quarter to a read of every epic.
        assert!(roadmap < 100_000, "the roadmap list is {roadmap} bytes");
        assert!(goals < 130_000, "the goals read is {goals} bytes");
    }

    #[test]
    fn should_lay_out_each_part_with_what_it_has_done_and_has_left() {
        let view = view_of(&example());
        let pqai = view.categories[0].detail.as_ref().unwrap();
        let described = |items: &[super::PartItem]| -> Vec<String> {
            items.iter().map(|entry| entry.item.describe()).collect()
        };
        assert_eq!(
            described(&pqai.done),
            [
                "pull request dashpay/platform#6140",
                "pull request dashpay/platform#6101",
                "question Q-1",
                "issue dashpay/platform#7101",
            ]
        );
        assert_eq!(
            described(&pqai.left),
            ["issue dashpay/platform#7102", "decision D-1"]
        );
        assert_eq!(pqai.empty_epics, vec![EpicId::numbered(3)]);
        assert!(pqai.yours);
        let wallets = view.categories[1].detail.as_ref().unwrap();
        assert_eq!(
            described(&wallets.left),
            ["expectation E-1", "issue dashpay/platform#7150"]
        );
        assert!(!wallets.yours);
        // A dropped item is in neither list.
        let loose = view.uncategorized_detail.as_ref().unwrap();
        assert!(loose.done.is_empty() && loose.left.is_empty());

        // Read without it, no part has a detail, and none is written.
        let case = example();
        let world = RoadmapWorld::new(&case.decisions, &case.questions, &case.expectations);
        let plain = RoadmapView::read(
            &case.categories,
            &case.epics,
            &ReadRoadmapQuery::default(),
            &case.viewer,
            &world,
            case.now,
        );
        assert!(plain.categories.iter().all(|part| part.detail.is_none()));
        let json = serde_json::to_value(&plain).unwrap();
        assert!(json["categories"][0].get("detail").is_none());
        assert!(json.get("uncategorizedDetail").is_none());
        assert_eq!(
            serde_json::to_string(&query()).unwrap(),
            r#"{"show":"all","detail":true,"releases":true}"#
        );
    }
}
