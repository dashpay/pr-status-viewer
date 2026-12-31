//! Importance and order: what a decision holds up, the level that follows
//! from it, and the order of "Needs me". All of it is worked out from a set
//! of decisions and the current time, which the caller passes in.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::decision::{Decision, Level, Visibility};
use crate::ids::{DecisionId, Login, StoreKind};
use crate::limits::{CRITICAL_DUE_DAYS, CRITICAL_HELD_UP, HIGH_HELD_UP};
use crate::link::{Direction, LinkTarget, TargetKey};

/// What answering a decision frees: everything it holds up, counted through
/// the decisions that wait on it.
///
/// Each thing is counted once however many links lead to it. Pull requests
/// seen merged or closed, and work that has already been started, are not
/// counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frees {
    /// Open pull requests.
    pub pull_requests: u32,
    /// T3 Code threads that wait for the answer.
    pub threads: u32,
    /// T3 Code question cards.
    pub question_cards: u32,
    /// Pieces of work that would be started as new threads.
    pub work_to_start: u32,
    /// Issues.
    pub issues: u32,
    /// Roadmap epics, release epics included.
    pub epics: u32,
    /// How many of `epics` are release epics.
    pub release_epics: u32,
    /// How many of `epics` have their next step held up.
    pub epic_next_steps: u32,
    /// Other open decisions that wait on this one, directly or through
    /// another decision.
    pub decisions: u32,
}

impl Frees {
    /// The number the level thresholds use: pull requests plus threads,
    /// where a question card and a piece of work to start each count as a
    /// thread.
    pub fn pull_requests_and_threads(&self) -> u32 {
        self.pull_requests + self.threads + self.question_cards + self.work_to_start
    }

    /// Everything held up except other decisions: the number "most freed"
    /// orders by.
    pub fn work_items(&self) -> u32 {
        self.pull_requests_and_threads() + self.issues + self.epics
    }

    /// True when nothing at all is held up.
    pub fn is_nothing(&self) -> bool {
        self.work_items() == 0 && self.decisions == 0
    }

    /// One plain line for a row, such as "Frees: 3 pull requests, 1 epic",
    /// or "Frees nothing right now".
    pub fn sentence(&self) -> String {
        let parts: Vec<String> = [
            (self.pull_requests, "pull request", "pull requests"),
            (self.threads, "thread", "threads"),
            (self.question_cards, "question card", "question cards"),
            (self.work_to_start, "new thread", "new threads"),
            (self.issues, "issue", "issues"),
            (self.epics, "epic", "epics"),
            (self.decisions, "decision", "decisions"),
        ]
        .into_iter()
        .filter(|(count, _, _)| *count > 0)
        .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
        .collect();
        if parts.is_empty() {
            "Frees nothing right now".to_owned()
        } else {
            format!("Frees: {}", parts.join(", "))
        }
    }
}

/// The level the rules give, from what a decision frees and its due date.
///
/// Critical: it holds up a release epic, or five or more pull requests or
/// threads, or its date is within seven days (a date already passed
/// counts). High: it holds up two or more pull requests or threads, or the
/// next step of an epic. Medium: it holds up one thing of any kind other
/// than a decision. Low: it holds up nothing right now.
pub fn level_for(frees: &Frees, due_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Level {
    let waiting = frees.pull_requests_and_threads();
    if frees.release_epics > 0 || waiting >= CRITICAL_HELD_UP || is_due_soon(due_at, now) {
        Level::Critical
    } else if waiting >= HIGH_HELD_UP || frees.epic_next_steps > 0 {
        Level::High
    } else if frees.work_items() >= 1 {
        Level::Medium
    } else {
        Level::Low
    }
}

/// True when `due_at` is within seven days of `now`, or already passed.
pub fn is_due_soon(due_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    let Some(due_at) = due_at else {
        return false;
    };
    let horizon =
        TimeDelta::try_days(CRITICAL_DUE_DAYS).and_then(|days| now.checked_add_signed(days));
    horizon.is_some_and(|horizon| due_at <= horizon)
}

/// One decision with its place in an ordering worked out.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked<'a> {
    /// The decision.
    pub decision: &'a Decision,
    /// Its level now: a person's override when set, otherwise the rules'.
    pub level: Level,
    /// What answering it frees.
    pub frees: Frees,
}

/// The order of "Needs me": the team's decisions (`D-`) first, then the
/// restricted ones (`S-`), then the local ones (`L-`), and within each the
/// higher level first, then the lower number first. The id settles what is still equal, so the
/// order never flickers.
///
/// What a decision frees and its date are not in the order themselves:
/// they are what its level is worked out from ([`level_for`]).
pub fn compare_ranked(a: &Ranked<'_>, b: &Ranked<'_>) -> Ordering {
    let place = |ranked: &Ranked<'_>| match ranked.decision.visibility {
        _ if ranked.decision.store() == StoreKind::Local => 2,
        Visibility::Local => 2,
        Visibility::Restricted => 1,
        Visibility::Team => 0,
    };
    place(a)
        .cmp(&place(b))
        .then_with(|| b.level.rank().cmp(&a.level.rank()))
        .then_with(|| a.decision.id.number().cmp(&b.decision.id.number()))
        .then_with(|| a.decision.id.cmp(&b.decision.id))
}

/// A set of decisions, indexed so that questions across them are cheap.
///
/// Build one from every decision at hand (team and local together on
/// the computer that has both) and ask it what each holds up.
#[derive(Debug, Clone)]
pub struct Register<'a> {
    by_id: HashMap<&'a DecisionId, &'a Decision>,
    /// For each decision, the decisions that wait on it.
    waiting_on: HashMap<&'a DecisionId, Vec<&'a DecisionId>>,
}

impl<'a> Register<'a> {
    /// Indexes the decisions. "A blocks B" can be written on A (a link to B
    /// that blocks) or on B (a link to A that it is blocked by); both are
    /// read. When an id appears twice, the first decision wins.
    pub fn new(decisions: &'a [Decision]) -> Self {
        Self::of(decisions)
    }

    /// The same over the decisions `decisions` gives: some of a store's, as
    /// when a person may not read them all. One that is left out does not
    /// count and is never named, whatever the others say about it.
    pub fn of(decisions: impl IntoIterator<Item = &'a Decision>) -> Self {
        let decisions: Vec<&'a Decision> = decisions.into_iter().collect();
        let mut by_id: HashMap<&DecisionId, &Decision> = HashMap::new();
        for &decision in &decisions {
            by_id.entry(&decision.id).or_insert(decision);
        }
        let mut waiting_on: HashMap<&DecisionId, Vec<&DecisionId>> = HashMap::new();
        for &decision in &decisions {
            for link in &decision.links {
                let LinkTarget::Decision { decision: other } = &link.target else {
                    continue;
                };
                let (blocker, blocked) = match link.direction {
                    Direction::Blocks => (&decision.id, other),
                    Direction::BlockedBy => (other, &decision.id),
                };
                if blocker == blocked {
                    continue;
                }
                let list = waiting_on.entry(blocker).or_default();
                if !list.contains(&blocked) {
                    list.push(blocked);
                }
            }
        }
        Self { by_id, waiting_on }
    }

    /// The decision with this id, if it is in the set.
    pub fn get(&self, id: &DecisionId) -> Option<&'a Decision> {
        self.by_id.get(id).copied()
    }

    /// The open decisions that wait directly on this one.
    pub fn waiting_on(&self, id: &DecisionId) -> Vec<&'a Decision> {
        self.waiting_on
            .get(id)
            .into_iter()
            .flatten()
            .filter_map(|other| self.get(other))
            .filter(|other| other.is_open())
            .collect()
    }

    /// The decisions whose answers must agree with this one's, whichever of
    /// the two names the other, in any status. Decisions outside the set
    /// are left out.
    pub fn must_agree_with(&self, id: &DecisionId) -> Vec<&'a Decision> {
        let Some(decision) = self.get(id) else {
            return Vec::new();
        };
        let mut found: Vec<&'a Decision> = Vec::new();
        let mut seen: HashSet<&DecisionId> = HashSet::from([id]);
        for other in &decision.linked_decisions {
            if let Some(other) = self.get(other)
                && seen.insert(&other.id)
            {
                found.push(other);
            }
        }
        let mut reverse: Vec<&'a Decision> = self
            .by_id
            .values()
            .copied()
            .filter(|other| other.linked_decisions.contains(id) && !seen.contains(&other.id))
            .collect();
        reverse.sort_by(|a, b| a.id.cmp(&b.id));
        found.extend(reverse);
        found
    }

    /// What answering this decision frees.
    ///
    /// It counts what the decision blocks and, through every open decision
    /// that waits on it, what those block in turn. A loop of decisions
    /// waiting on each other is walked once. A decision that is not open,
    /// or not in the set, frees nothing.
    pub fn frees(&self, id: &DecisionId) -> Frees {
        let Some(start) = self.get(id) else {
            return Frees::default();
        };
        if !start.is_open() {
            return Frees::default();
        }
        let mut seen: HashSet<&DecisionId> = HashSet::from([&start.id]);
        let mut stack: Vec<&Decision> = vec![start];
        // Per target: is it a release epic, and is its next step held up.
        let mut held: HashMap<TargetKey, (bool, bool)> = HashMap::new();
        let mut decisions = 0u32;
        while let Some(decision) = stack.pop() {
            for link in &decision.links {
                if link.direction != Direction::Blocks {
                    continue;
                }
                let flags = match &link.target {
                    LinkTarget::Decision { .. } => continue,
                    LinkTarget::Work {
                        started: Some(_), ..
                    } => continue,
                    target if target.is_settled_pull_request() => continue,
                    LinkTarget::Epic {
                        release, next_step, ..
                    } => (*release, *next_step),
                    _ => (false, false),
                };
                let entry = held.entry(link.target_key(&decision.id)).or_default();
                entry.0 |= flags.0;
                entry.1 |= flags.1;
            }
            for next in self.waiting_on(&decision.id) {
                if seen.insert(&next.id) {
                    decisions += 1;
                    stack.push(next);
                }
            }
        }
        let mut frees = Frees {
            decisions,
            ..Frees::default()
        };
        for (key, (release, next_step)) in &held {
            match key {
                TargetKey::PullRequest(..) => frees.pull_requests += 1,
                TargetKey::Issue(..) => frees.issues += 1,
                TargetKey::Epic(..) => {
                    frees.epics += 1;
                    frees.release_epics += u32::from(*release);
                    frees.epic_next_steps += u32::from(*next_step);
                }
                TargetKey::Thread(..) => frees.threads += 1,
                TargetKey::QuestionCard(..) => frees.question_cards += 1,
                TargetKey::Work(..) => frees.work_to_start += 1,
                TargetKey::Decision(..) => {}
            }
        }
        frees
    }

    /// The open decisions in whose way `target` stands: each has a link
    /// saying it blocks the target (for a decision target, either way of
    /// writing "blocks" counts). A pull request row uses it to say "waits
    /// on a decision", and work must not be started while it is not empty.
    pub fn blocking(&self, target: &TargetKey) -> Vec<&'a Decision> {
        let mut found: Vec<&'a Decision> = self
            .by_id
            .values()
            .copied()
            .filter(|decision| decision.is_open())
            .filter(|decision| match target {
                TargetKey::Decision(blocked) => self
                    .waiting_on
                    .get(&decision.id)
                    .is_some_and(|list| list.contains(&blocked)),
                _ => decision.links.iter().any(|link| {
                    link.direction == Direction::Blocks && &link.target_key(&decision.id) == target
                }),
            })
            .collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }

    /// The level the rules give this decision now, ignoring any override.
    /// Low for a decision that is not open or not in the set.
    pub fn computed_level(&self, id: &DecisionId, now: DateTime<Utc>) -> Level {
        match self.get(id) {
            Some(decision) if decision.is_open() => {
                level_for(&self.frees(id), decision.due_at, now)
            }
            _ => Level::Low,
        }
    }

    /// The decision with its level and what it frees, or `None` when it is
    /// not in the set. A person's override wins over the rules' level.
    pub fn rank(&self, id: &DecisionId, now: DateTime<Utc>) -> Option<Ranked<'a>> {
        let decision = self.get(id)?;
        let frees = self.frees(id);
        let computed = if decision.is_open() {
            level_for(&frees, decision.due_at, now)
        } else {
            Level::Low
        };
        let level = decision
            .importance
            .overridden
            .as_ref()
            .map_or(computed, |overridden| overridden.level);
        Some(Ranked {
            decision,
            level,
            frees,
        })
    }

    /// The given decisions in importance order (see [`compare_ranked`]).
    /// Ids that are not in the set are dropped.
    pub fn in_order<'i>(
        &self,
        ids: impl IntoIterator<Item = &'i DecisionId>,
        now: DateTime<Utc>,
    ) -> Vec<Ranked<'a>> {
        let mut ranked: Vec<Ranked<'a>> = ids
            .into_iter()
            .filter_map(|id| self.rank(id, now))
            .collect();
        ranked.sort_by(compare_ranked);
        ranked
    }

    /// "Needs me" for `who`: the decisions waiting on them, as decider, as a
    /// colleague who was involved or as one asked to agree to an override
    /// ([`Decision::waits_on`]), most important first.
    pub fn needs_me(&self, who: &Login, now: DateTime<Utc>) -> Vec<Ranked<'a>> {
        let mine: Vec<&DecisionId> = self
            .by_id
            .values()
            .filter(|decision| decision.waits_on().contains(&who))
            .map(|decision| &decision.id)
            .collect();
        self.in_order(mine, now)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::LevelOverride;
    use crate::link::{NewLink, PullRequestObserved, PullRequestState};
    use crate::status::Status;
    use crate::testing::{at, brief, card, decision, link_id, login, repo, sha, thread};

    fn pr(number: u64) -> LinkTarget {
        LinkTarget::pull_request(repo("dashpay/platform"), number)
    }

    fn pr_in(number: u64, state: PullRequestState) -> LinkTarget {
        LinkTarget::PullRequest {
            repo: repo("dashpay/platform"),
            number,
            observed: Some(PullRequestObserved {
                state,
                head: Some(sha('a')),
                observed_at: at(0),
            }),
        }
    }

    fn epic(number: u64, release: bool, next_step: bool) -> LinkTarget {
        LinkTarget::Epic {
            repo: repo("dashpay/platform"),
            number,
            release,
            next_step,
        }
    }

    fn to(id: u64) -> LinkTarget {
        LinkTarget::Decision {
            decision: DecisionId::service(id),
        }
    }

    /// A decision waiting for its decider that blocks the given targets.
    fn blocking(id: u64, targets: Vec<LinkTarget>) -> Decision {
        let mut record = decision(id);
        record.status = Status::NeedsYou;
        add(&mut record, targets, Direction::Blocks);
        record
    }

    fn add(record: &mut Decision, targets: Vec<LinkTarget>, direction: Direction) {
        for target in targets {
            let id = link_id(&format!("{}", record.links.len() + 1));
            let mut link = NewLink::blocks(target).into_link(id, login("ana"));
            link.direction = direction;
            record.links.push(link);
        }
    }

    fn frees_of(id: u64, all: &[Decision]) -> Frees {
        Register::new(all).frees(&DecisionId::service(id))
    }

    #[test]
    fn should_count_what_a_decision_blocks_by_kind() {
        let all = [blocking(
            1,
            vec![
                pr(10),
                pr(11),
                LinkTarget::Issue {
                    repo: repo("dashpay/platform"),
                    number: 12,
                },
                epic(13, false, false),
                LinkTarget::Thread {
                    thread: thread("t1"),
                },
                LinkTarget::QuestionCard {
                    thread: thread("t2"),
                    card: card("c1"),
                },
                LinkTarget::Work {
                    brief: brief("Start it"),
                    started: None,
                },
            ],
        )];
        assert_eq!(
            frees_of(1, &all),
            Frees {
                pull_requests: 2,
                threads: 1,
                question_cards: 1,
                work_to_start: 1,
                issues: 1,
                epics: 1,
                release_epics: 0,
                epic_next_steps: 0,
                decisions: 0,
            }
        );
    }

    #[test]
    fn should_not_count_what_blocks_the_decision() {
        let mut record = blocking(1, vec![pr(10)]);
        add(&mut record, vec![pr(11)], Direction::BlockedBy);
        assert_eq!(frees_of(1, &[record]).pull_requests, 1);
    }

    #[test]
    fn should_stop_counting_merged_and_closed_pull_requests() {
        let all = [blocking(
            1,
            vec![
                pr_in(10, PullRequestState::Open),
                pr_in(11, PullRequestState::Merged),
                pr_in(12, PullRequestState::Closed),
                pr(13),
            ],
        )];
        assert_eq!(frees_of(1, &all).pull_requests, 2);
    }

    #[test]
    fn should_stop_counting_work_once_it_is_started() {
        let all = [blocking(
            1,
            vec![
                LinkTarget::Work {
                    brief: brief("Started"),
                    started: Some(thread("t9")),
                },
                LinkTarget::Work {
                    brief: brief("Not yet"),
                    started: None,
                },
            ],
        )];
        assert_eq!(frees_of(1, &all).work_to_start, 1);
    }

    #[test]
    fn should_inherit_what_a_waiting_decision_blocks() {
        // 1 must be answered before 2, and 2 before 3.
        let all = [
            blocking(1, vec![pr(10), to(2)]),
            blocking(2, vec![pr(20), to(3)]),
            blocking(3, vec![pr(30), pr(31)]),
        ];
        let first = frees_of(1, &all);
        assert_eq!(first.pull_requests, 4);
        assert_eq!(first.decisions, 2);
        assert_eq!(frees_of(2, &all).pull_requests, 3);
        assert_eq!(frees_of(2, &all).decisions, 1);
        assert_eq!(frees_of(3, &all).pull_requests, 2);
        assert_eq!(frees_of(3, &all).decisions, 0);
    }

    #[test]
    fn should_read_blocked_by_links_on_the_waiting_decision_too() {
        let first = blocking(1, vec![]);
        let mut second = blocking(2, vec![pr(20)]);
        add(&mut second, vec![to(1)], Direction::BlockedBy);
        let all = [first, second];
        assert_eq!(frees_of(1, &all).pull_requests, 1);
        assert_eq!(frees_of(1, &all).decisions, 1);
        assert_eq!(frees_of(2, &all).decisions, 0);
    }

    #[test]
    fn should_count_a_thing_once_however_many_links_lead_to_it() {
        let mut second = blocking(2, vec![pr(10), pr(20)]);
        // Both ways of writing "1 blocks 2".
        add(&mut second, vec![to(1)], Direction::BlockedBy);
        let all = [blocking(1, vec![pr(10), pr(10), to(2)]), second];
        let frees = frees_of(1, &all);
        assert_eq!(frees.pull_requests, 2);
        assert_eq!(frees.decisions, 1);
    }

    #[test]
    fn should_walk_a_loop_of_decisions_once() {
        let all = [
            blocking(1, vec![pr(10), to(2)]),
            blocking(2, vec![pr(20), to(3)]),
            blocking(3, vec![pr(30), to(1)]),
        ];
        for id in 1..=3 {
            let frees = frees_of(id, &all);
            assert_eq!(frees.pull_requests, 3, "decision {id}");
            assert_eq!(frees.decisions, 2, "decision {id}");
        }
    }

    #[test]
    fn should_ignore_a_decision_that_says_it_blocks_itself() {
        let all = [blocking(1, vec![pr(10), to(1)])];
        let frees = frees_of(1, &all);
        assert_eq!(frees.pull_requests, 1);
        assert_eq!(frees.decisions, 0);
    }

    #[test]
    fn should_not_pass_through_a_decision_that_is_already_answered() {
        let mut answered = blocking(2, vec![pr(20)]);
        answered.status = Status::Decided;
        let all = [blocking(1, vec![pr(10), to(2)]), answered];
        let frees = frees_of(1, &all);
        assert_eq!(frees.pull_requests, 1);
        assert_eq!(frees.decisions, 0);
    }

    #[test]
    fn should_pass_through_a_deferred_decision() {
        let mut deferred = blocking(2, vec![pr(20)]);
        deferred.status = Status::NeedsYou
            .deferred(crate::status::DeferUntil::Date { at: at(600) })
            .unwrap();
        let all = [blocking(1, vec![to(2)]), deferred];
        assert_eq!(frees_of(1, &all).pull_requests, 1);
    }

    #[test]
    fn should_free_nothing_once_answered_or_when_unknown() {
        let mut answered = blocking(1, vec![pr(10)]);
        answered.status = Status::CarriedOut;
        assert!(frees_of(1, &[answered]).is_nothing());
        assert!(frees_of(42, &[]).is_nothing());
    }

    #[test]
    fn should_skip_links_to_decisions_outside_the_set() {
        let all = [blocking(1, vec![pr(10), to(77)])];
        assert_eq!(frees_of(1, &all).decisions, 0);
    }

    #[test]
    fn should_note_release_epics_and_next_steps() {
        let all = [blocking(
            1,
            vec![
                epic(1, true, false),
                epic(2, false, true),
                epic(3, false, false),
            ],
        )];
        let frees = frees_of(1, &all);
        assert_eq!(frees.epics, 3);
        assert_eq!(frees.release_epics, 1);
        assert_eq!(frees.epic_next_steps, 1);
    }

    fn frees(pull_requests: u32, threads: u32) -> Frees {
        Frees {
            pull_requests,
            threads,
            ..Frees::default()
        }
    }

    #[test]
    fn should_call_a_release_epic_critical() {
        let held = Frees {
            epics: 1,
            release_epics: 1,
            ..Frees::default()
        };
        assert_eq!(level_for(&held, None, at(0)), Level::Critical);
    }

    #[test]
    fn should_call_five_pull_requests_or_threads_critical() {
        assert_eq!(level_for(&frees(5, 0), None, at(0)), Level::Critical);
        assert_eq!(level_for(&frees(2, 3), None, at(0)), Level::Critical);
        assert_eq!(level_for(&frees(4, 0), None, at(0)), Level::High);
        let mixed = Frees {
            pull_requests: 2,
            threads: 1,
            question_cards: 1,
            work_to_start: 1,
            ..Frees::default()
        };
        assert_eq!(level_for(&mixed, None, at(0)), Level::Critical);
    }

    #[test]
    fn should_call_a_date_within_seven_days_critical() {
        let now = at(0);
        let days = |n: i64| Some(now + TimeDelta::days(n));
        assert_eq!(level_for(&Frees::default(), days(7), now), Level::Critical);
        assert_eq!(level_for(&Frees::default(), days(3), now), Level::Critical);
        assert_eq!(level_for(&Frees::default(), days(-2), now), Level::Critical);
        assert_eq!(
            level_for(
                &Frees::default(),
                Some(now + TimeDelta::days(7) + TimeDelta::seconds(1)),
                now
            ),
            Level::Low
        );
        assert_eq!(level_for(&Frees::default(), None, now), Level::Low);
    }

    #[test]
    fn should_call_two_pull_requests_or_threads_high() {
        assert_eq!(level_for(&frees(2, 0), None, at(0)), Level::High);
        assert_eq!(level_for(&frees(1, 1), None, at(0)), Level::High);
        assert_eq!(level_for(&frees(0, 2), None, at(0)), Level::High);
    }

    #[test]
    fn should_call_the_next_step_of_an_epic_high() {
        let held = Frees {
            epics: 1,
            epic_next_steps: 1,
            ..Frees::default()
        };
        assert_eq!(level_for(&held, None, at(0)), Level::High);
    }

    #[test]
    fn should_call_one_thing_medium() {
        assert_eq!(level_for(&frees(1, 0), None, at(0)), Level::Medium);
        assert_eq!(level_for(&frees(0, 1), None, at(0)), Level::Medium);
        let issue = Frees {
            issues: 1,
            ..Frees::default()
        };
        assert_eq!(level_for(&issue, None, at(0)), Level::Medium);
        let later_epic = Frees {
            epics: 1,
            ..Frees::default()
        };
        assert_eq!(level_for(&later_epic, None, at(0)), Level::Medium);
        // Issues do not add up to High: the rule counts pull requests and
        // threads.
        let issues = Frees {
            issues: 6,
            ..Frees::default()
        };
        assert_eq!(level_for(&issues, None, at(0)), Level::Medium);
    }

    #[test]
    fn should_call_nothing_low_even_with_decisions_waiting() {
        assert_eq!(level_for(&Frees::default(), None, at(0)), Level::Low);
        let only_decisions = Frees {
            decisions: 3,
            ..Frees::default()
        };
        assert_eq!(level_for(&only_decisions, None, at(0)), Level::Low);
    }

    #[test]
    fn should_raise_the_level_through_waiting_decisions() {
        let all = [
            blocking(1, vec![to(2)]),
            blocking(2, vec![pr(1), pr(2), pr(3), pr(4), pr(5)]),
        ];
        let register = Register::new(&all);
        assert_eq!(
            register.computed_level(&DecisionId::service(1), at(0)),
            Level::Critical
        );
    }

    #[test]
    fn should_say_what_is_freed_in_one_line() {
        let held = Frees {
            pull_requests: 3,
            epics: 1,
            ..Frees::default()
        };
        assert_eq!(held.sentence(), "Frees: 3 pull requests, 1 epic");
        let one_of_each = Frees {
            pull_requests: 1,
            threads: 1,
            question_cards: 1,
            work_to_start: 2,
            issues: 1,
            epics: 2,
            release_epics: 1,
            epic_next_steps: 0,
            decisions: 1,
        };
        assert_eq!(
            one_of_each.sentence(),
            "Frees: 1 pull request, 1 thread, 1 question card, 2 new threads, 1 issue, 2 epics, 1 decision"
        );
        assert_eq!(Frees::default().sentence(), "Frees nothing right now");
    }

    #[test]
    fn should_order_needs_me_by_level_then_number() {
        let now = at(0);
        // Low, the lowest number of all.
        let low = blocking(1, vec![]);
        // High, frees two, no date, the newest filed.
        let mut high_two_new = blocking(2, vec![pr(41), pr(42)]);
        high_two_new.created_at = at(-100);
        // High, frees two, has a date.
        let mut high_two_dated = blocking(3, vec![pr(21), pr(22)]);
        high_two_dated.due_at = Some(now + TimeDelta::days(30));
        // High, frees three, the oldest filed.
        let mut high_three_old = blocking(4, vec![pr(11), pr(12), pr(13)]);
        high_three_old.created_at = at(-500);
        // Critical by count, the highest number of all.
        let critical = blocking(5, vec![pr(1), pr(2), pr(3), pr(4), pr(5)]);
        let all = [high_three_old, low, critical, high_two_dated, high_two_new];
        let register = Register::new(&all);
        let order: Vec<(u64, Level)> = register
            .needs_me(&login("sam"), now)
            .iter()
            .map(|ranked| (ranked.decision.id.number(), ranked.level))
            .collect();
        // The level first. Within High the lower number, whatever each
        // frees, whether it has a date and whenever it was filed.
        assert_eq!(
            order,
            vec![
                (5, Level::Critical),
                (2, Level::High),
                (3, Level::High),
                (4, Level::High),
                (1, Level::Low),
            ]
        );
    }

    #[test]
    fn should_put_the_lower_number_first_within_a_level_whatever_the_date() {
        let now = at(0);
        let mut far = blocking(1, vec![pr(3), pr(4)]);
        far.due_at = Some(now + TimeDelta::days(20));
        let mut near = blocking(2, vec![pr(1), pr(2)]);
        near.due_at = Some(now + TimeDelta::days(10));
        let all = [near, far];
        let order: Vec<u64> = Register::new(&all)
            .needs_me(&login("sam"), now)
            .iter()
            .map(|ranked| ranked.decision.id.number())
            .collect();
        assert_eq!(order, vec![1, 2]);
        // A date within seven days still counts: it makes the level.
        let mut soon = blocking(3, vec![]);
        soon.due_at = Some(now + TimeDelta::days(2));
        let all = [blocking(1, vec![pr(3), pr(4)]), soon];
        let order: Vec<u64> = Register::new(&all)
            .needs_me(&login("sam"), now)
            .iter()
            .map(|ranked| ranked.decision.id.number())
            .collect();
        assert_eq!(order, vec![3, 1]);
    }

    #[test]
    fn should_put_team_decisions_first_then_restricted_then_local_ones() {
        let now = at(0);
        let kept_local = |number: u64, targets: Vec<LinkTarget>| {
            let mut record = blocking(number, targets);
            record.id = DecisionId::local(number);
            record.visibility = Visibility::Local;
            record
        };
        // Between the two: restricted, whatever its level.
        let mut restricted = blocking(1, vec![pr(6), pr(7), pr(8), pr(9), pr(10)]);
        restricted.id = DecisionId::restricted(4);
        restricted.visibility = Visibility::Restricted;
        // Critical, and with the lowest number, but local.
        let critical_local = kept_local(1, vec![pr(1), pr(2), pr(3), pr(4), pr(5)]);
        let low_local = kept_local(2, vec![]);
        let low_team = blocking(7, vec![]);
        let high_team = blocking(9, vec![pr(11), pr(12)]);
        let all = [low_local, low_team, critical_local, restricted, high_team];
        let register = Register::new(&all);
        let order: Vec<(String, Level)> = register
            .needs_me(&login("sam"), now)
            .iter()
            .map(|ranked| (ranked.decision.id.to_string(), ranked.level))
            .collect();
        assert_eq!(
            order,
            vec![
                ("D-9".to_owned(), Level::High),
                ("D-7".to_owned(), Level::Low),
                ("S-4".to_owned(), Level::Critical),
                ("L-1".to_owned(), Level::Critical),
                ("L-2".to_owned(), Level::Low),
            ]
        );
    }

    #[test]
    fn should_let_an_override_move_a_decision_in_the_order() {
        let now = at(0);
        let busy = blocking(1, vec![pr(1), pr(2)]);
        let mut raised = blocking(2, vec![]);
        raised.importance.overridden = Some(LevelOverride {
            level: Level::Critical,
            by: login("sam"),
            at: now,
        });
        let mut lowered = blocking(3, vec![pr(5), pr(6), pr(7), pr(8), pr(9)]);
        lowered.importance.overridden = Some(LevelOverride {
            level: Level::Low,
            by: login("sam"),
            at: now,
        });
        let all = [busy, raised, lowered];
        let register = Register::new(&all);
        let ranked = register.needs_me(&login("sam"), now);
        let order: Vec<(u64, Level)> = ranked
            .iter()
            .map(|ranked| (ranked.decision.id.number(), ranked.level))
            .collect();
        assert_eq!(
            order,
            vec![(2, Level::Critical), (1, Level::High), (3, Level::Low)]
        );
        // The rules' own level is still there to show beside the override.
        assert_eq!(
            register.computed_level(&DecisionId::service(3), now),
            Level::Critical
        );
    }

    #[test]
    fn should_list_only_what_waits_on_that_decider() {
        let mine = blocking(1, vec![]);
        let mut someone_elses = blocking(2, vec![]);
        someone_elses.decider = login("ana");
        let mut still_grading = blocking(3, vec![]);
        still_grading.status = Status::Grading;
        let mut answered = blocking(4, vec![]);
        answered.status = Status::Decided;
        let all = [mine, someone_elses, still_grading, answered];
        let register = Register::new(&all);
        let ids = |who: &str| -> Vec<u64> {
            register
                .needs_me(&login(who), at(0))
                .iter()
                .map(|ranked| ranked.decision.id.number())
                .collect()
        };
        assert_eq!(ids("SAM"), vec![1]);
        assert_eq!(ids("ana"), vec![2]);
        assert!(ids("bob").is_empty());
    }

    #[test]
    fn should_order_any_set_and_drop_unknown_ids() {
        let all = [blocking(1, vec![]), blocking(2, vec![pr(1)])];
        let register = Register::new(&all);
        let wanted = [
            DecisionId::service(1),
            DecisionId::service(9),
            DecisionId::service(2),
        ];
        let order: Vec<u64> = register
            .in_order(&wanted, at(0))
            .iter()
            .map(|ranked| ranked.decision.id.number())
            .collect();
        assert_eq!(order, vec![2, 1]);
    }

    #[test]
    fn should_find_the_open_decisions_in_the_way_of_a_pull_request() {
        let mut answered = blocking(3, vec![pr(10)]);
        answered.status = Status::Done;
        let all = [
            blocking(2, vec![pr(10)]),
            blocking(1, vec![pr(10), pr(11)]),
            answered,
        ];
        let register = Register::new(&all);
        let ids = |number: u64| -> Vec<u64> {
            register
                .blocking(&TargetKey::PullRequest(repo("DASHPAY/platform"), number))
                .iter()
                .map(|decision| decision.id.number())
                .collect()
        };
        assert_eq!(ids(10), vec![1, 2]);
        assert_eq!(ids(11), vec![1]);
        assert!(ids(12).is_empty());
    }

    #[test]
    fn should_find_the_decisions_another_decision_waits_on() {
        let first = blocking(1, vec![to(3)]);
        let second = blocking(2, vec![]);
        let mut third = blocking(3, vec![]);
        add(&mut third, vec![to(2)], Direction::BlockedBy);
        let all = [first, second, third];
        let register = Register::new(&all);
        let blockers: Vec<u64> = register
            .blocking(&TargetKey::Decision(DecisionId::service(3)))
            .iter()
            .map(|decision| decision.id.number())
            .collect();
        assert_eq!(blockers, vec![1, 2]);
        let waiting: Vec<u64> = register
            .waiting_on(&DecisionId::service(2))
            .iter()
            .map(|decision| decision.id.number())
            .collect();
        assert_eq!(waiting, vec![3]);
    }

    #[test]
    fn should_find_linked_decisions_from_either_side() {
        let mut first = blocking(1, vec![]);
        first.linked_decisions = vec![DecisionId::service(2), DecisionId::service(50)];
        let second = blocking(2, vec![]);
        let mut third = blocking(3, vec![]);
        third.status = Status::Done;
        third.linked_decisions = vec![DecisionId::service(1)];
        let all = [first, second, third];
        let register = Register::new(&all);
        let linked: Vec<u64> = register
            .must_agree_with(&DecisionId::service(1))
            .iter()
            .map(|decision| decision.id.number())
            .collect();
        assert_eq!(linked, vec![2, 3]);
        let back: Vec<u64> = register
            .must_agree_with(&DecisionId::service(2))
            .iter()
            .map(|decision| decision.id.number())
            .collect();
        assert_eq!(back, vec![1]);
    }

    #[test]
    fn should_tell_when_a_date_is_near() {
        let now = at(0);
        assert!(is_due_soon(Some(now), now));
        assert!(is_due_soon(Some(now + TimeDelta::days(7)), now));
        assert!(!is_due_soon(Some(now + TimeDelta::days(8)), now));
        assert!(!is_due_soon(None, now));
    }
}
