//! Tells the team's register where the issues and pull requests that
//! belong to epics stand on GitHub: their titles, and whether each is
//! open, done or dropped. The register shows how far each epic and each
//! category has got from it, and never closes an epic for it.
//!
//! The decisions service reads nothing from GitHub, so an app does, as it
//! does for the epic issues (`roadmap.rs`) and the pull requests decisions
//! link to (`observe.rs`). It runs after a snapshot of the sync engine,
//! and only while GitHub could be read, the service is set up and the
//! viewer is signed in to it. What it costs:
//!
//! - one read of the whole roadmap from the register (every epic, open,
//!   done or dropped, since a category's progress counts them all), at
//!   most every [`ITEMS_EVERY`];
//! - nothing from GitHub for a pull request the snapshot already holds:
//!   it is open, with its title, as of the snapshot, even when the
//!   register holds it merged or closed (it was reopened);
//! - for every other issue or pull request of any epic that is not known
//!   done or dropped, ONE GitHub query per [`BATCH`] of them (an alias
//!   each, no connection: GitHub counts each query as one point of the
//!   5,000 an hour), at most [`MAX_ITEM_QUERIES`] queries a pass, those of
//!   open epics first, each item at most every [`ITEM_READ_EVERY`], and
//!   never again once it is seen done or dropped. The items of a done or
//!   dropped epic cost the same as those of an open one until each is
//!   settled, and most are by the time their epic closes;
//! - an item GitHub gave no answer for [`MISSES_BEFORE_BACKING_OFF`] times
//!   in a row (deleted, transferred, joined as the other kind, or in a
//!   repository this viewer cannot read) is asked at most every
//!   [`MISSING_ITEM_READ_EVERY`] after, and stays "Not read yet".
//!
//! An item counts as asked only once GitHub answered and the register took
//! what was reported of it: one in a query that failed, or in a report the
//! register did not take, is asked again on a later pass, at most
//! [`ITEMS_EVERY`] after.
//!
//! A reopened issue, and a reopened pull request the snapshot does not
//! hold, keep the done or dropped state they were last seen in: they are
//! never asked about again.
//!
//! What is sent is only what changed from what the register holds. A
//! report holds repository names, numbers, titles and states, and the log
//! holds counts only. Nothing here writes to GitHub.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use decisions_client::ConnectionState;
use decisions_core::api::{
    ApiError, EpicFilter, EpicItemReport, EpicView, ReadRoadmapQuery, ReportEpicItemsRequest,
    RoadmapView,
};
use decisions_core::limits::{MAX_EPIC_ITEM_REPORTS, MAX_OBSERVED_TEXT_CHARS};
use decisions_core::roadmap::{GithubState, Item, Sighting, StateKind};
use tokio::time::Instant;

use super::service::{Decisions, api};
use super::source::{AppSide, HubBuilder};
use crate::github::decisions::{BATCH, GhRef};
use crate::github::roadmap::GhItemState;
use crate::model::Snapshot;

/// The least time between two passes, each of which reads the roadmap
/// from the register once.
pub const ITEMS_EVERY: Duration = Duration::from_secs(5 * 60);
/// The least time between two reads of the same issue or pull request
/// from GitHub.
pub const ITEM_READ_EVERY: Duration = Duration::from_secs(30 * 60);
/// The most GitHub queries one pass makes. What is left waits for the next
/// pass.
pub const MAX_ITEM_QUERIES: usize = 4;
/// How many answers in a row with nothing for an item before it is asked
/// about only every [`MISSING_ITEM_READ_EVERY`].
pub const MISSES_BEFORE_BACKING_OFF: u32 = 3;
/// The least time between two reads of an item GitHub gave no answer for
/// [`MISSES_BEFORE_BACKING_OFF`] times in a row.
pub const MISSING_ITEM_READ_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// An issue or a pull request: lower-cased repository, number, and true
/// for a pull request.
type Key = (String, u64, bool);

fn key_of(item: &Item) -> Option<Key> {
    match item {
        Item::Issue { repo, number } => Some((repo.as_str().to_ascii_lowercase(), *number, false)),
        Item::PullRequest { repo, number } => {
            Some((repo.as_str().to_ascii_lowercase(), *number, true))
        }
        Item::Decision { .. } | Item::Question { .. } | Item::Expectation { .. } => None,
    }
}

#[derive(Default)]
struct State {
    /// When the next pass may run.
    next_pass: Option<Instant>,
    /// When GitHub last answered for each item, and the register took what
    /// was reported of it.
    asked: HashMap<Key, Instant>,
    /// How many answers in a row GitHub gave nothing for each item.
    misses: HashMap<Key, u32>,
}

/// What the pass remembers between snapshots.
#[derive(Default)]
pub struct ItemWatcher {
    state: Mutex<State>,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ItemsReported {
    /// Whether the pass ran at all (it was due, and could).
    pub ran: bool,
    /// GitHub queries made.
    pub queries: usize,
    /// Issues and pull requests asked about in them.
    pub asked: usize,
    /// Sightings sent to the register.
    pub reported: usize,
}

/// An issue or a pull request of an epic, with what the register last
/// heard of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub item: Item,
    pub seen: Option<Sighting>,
}

impl Wanted {
    /// True when it was last seen done or dropped: GitHub is not asked
    /// about it again.
    fn settled(&self) -> bool {
        self.seen
            .as_ref()
            .is_some_and(|seen| seen.state.progress() != StateKind::Open)
    }
}

impl ItemWatcher {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The hub is a new one: start again, at once.
    pub(crate) fn forget(&self) {
        *self.lock() = State::default();
    }

    /// True when a pass may run at `now`, and notes that one did.
    fn take_pass(&self, now: Instant) -> bool {
        let mut state = self.lock();
        if state.next_pass.is_some_and(|at| now < at) {
            return false;
        }
        state.next_pass = Some(now + ITEMS_EVERY);
        true
    }

    /// The items among `wanted` to ask GitHub about now: not known done or
    /// dropped, not on the snapshot's list, and not asked in the last
    /// [`ITEM_READ_EVERY`] ([`MISSING_ITEM_READ_EVERY`] for one GitHub
    /// keeps giving nothing for), at most [`MAX_ITEM_QUERIES`] queries'
    /// worth. Nothing is noted: [`ItemWatcher::answered`] does that.
    pub(crate) fn to_ask(
        &self,
        wanted: &[Wanted],
        listed: &HashMap<Key, String>,
        now: Instant,
    ) -> Vec<Item> {
        let state = self.lock();
        let mut ask = Vec::new();
        for entry in wanted {
            if ask.len() >= BATCH * MAX_ITEM_QUERIES {
                break;
            }
            let Some(key) = key_of(&entry.item) else {
                continue;
            };
            if entry.settled() || listed.contains_key(&key) {
                continue;
            }
            let every = if state
                .misses
                .get(&key)
                .is_some_and(|misses| *misses >= MISSES_BEFORE_BACKING_OFF)
            {
                MISSING_ITEM_READ_EVERY
            } else {
                ITEM_READ_EVERY
            };
            if state
                .asked
                .get(&key)
                .is_some_and(|at| now.duration_since(*at) < every)
            {
                continue;
            }
            ask.push(entry.item.clone());
        }
        ask
    }

    /// Notes that GitHub answered at `now` for each of `answers`, and the
    /// register took what was reported of it: the item with whether GitHub
    /// had it.
    pub(crate) fn answered(&self, answers: impl IntoIterator<Item = (Key, bool)>, now: Instant) {
        let mut state = self.lock();
        for (key, found) in answers {
            if found {
                state.misses.remove(&key);
            } else {
                let misses = state.misses.entry(key.clone()).or_default();
                *misses = misses.saturating_add(1);
            }
            state.asked.insert(key, now);
        }
    }

    /// Lets the next pass run at once, keeping what was asked.
    #[cfg(test)]
    pub(crate) fn allow_pass(&self) {
        self.lock().next_pass = None;
    }
}

/// The issues and pull requests of every epic in `roadmap`, each once:
/// those of open epics first, then those of done and dropped ones, each in
/// the order of the roadmap. Settled ones too: the snapshot can show one
/// open again.
pub(crate) fn wanted_in(roadmap: &RoadmapView) -> Vec<Wanted> {
    let views: Vec<&EpicView> = roadmap
        .categories
        .iter()
        .flat_map(|category| &category.epics)
        .chain(&roadmap.uncategorized)
        .collect();
    let (open, closed): (Vec<&EpicView>, Vec<&EpicView>) =
        views.into_iter().partition(|view| view.epic.is_open());
    let mut wanted: Vec<Wanted> = Vec::new();
    for view in open.into_iter().chain(closed) {
        for join in &view.epic.items {
            if key_of(&join.item).is_none() || wanted.iter().any(|known| known.item == join.item) {
                continue;
            }
            wanted.push(Wanted {
                item: join.item.clone(),
                seen: join.seen.clone(),
            });
        }
    }
    wanted
}

/// The open pull requests the snapshot holds, with their titles.
fn listed_in(snapshot: &Snapshot) -> HashMap<Key, String> {
    snapshot
        .projects
        .iter()
        .flat_map(|project| &project.prs)
        .map(|pr| {
            (
                (pr.repo.to_ascii_lowercase(), pr.number, true),
                pr.title.clone(),
            )
        })
        .collect()
}

fn kept(text: &str) -> String {
    text.trim()
        .chars()
        .take(MAX_OBSERVED_TEXT_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The report of `item` in `state`, when it is one the register takes
/// (core's own check) and it says something the register does not hold.
pub(crate) fn report_of(
    item: &Item,
    known: Option<&Sighting>,
    title: &str,
    state: GithubState,
    closed_at: Option<DateTime<Utc>>,
    observed_at: DateTime<Utc>,
) -> Option<EpicItemReport> {
    let report = EpicItemReport {
        item: item.clone(),
        title: kept(title),
        state,
        closed_at: if state == GithubState::Open {
            None
        } else {
            closed_at
        },
        observed_at,
    };
    if known.is_some_and(|known| known.same_sight(&report.sighting())) {
        return None;
    }
    let one = ReportEpicItemsRequest {
        items: vec![report],
    };
    if one.problems().is_empty() {
        one.items.into_iter().next()
    } else {
        None
    }
}

/// What GitHub said of the item `key`, when it said anything of that kind.
fn found_for<'a>(key: &Key, found: &'a [GhItemState]) -> Option<&'a GhItemState> {
    found.iter().find(|state| {
        state.number == key.1
            && state.pull_request == key.2
            && state.repo.eq_ignore_ascii_case(&key.0)
    })
}

/// What GitHub said of the items asked about, as reports: one whose kind
/// on GitHub is not the kind joined (an issue joined as a pull request)
/// is left out.
pub(crate) fn reports_from(
    asked: &[Wanted],
    found: &[GhItemState],
    observed_at: DateTime<Utc>,
) -> Vec<EpicItemReport> {
    asked
        .iter()
        .filter_map(|wanted| {
            let key = key_of(&wanted.item)?;
            let state = found_for(&key, found)?;
            report_of(
                &wanted.item,
                wanted.seen.as_ref(),
                &state.title,
                state.state,
                state.closed_at,
                observed_at,
            )
        })
        .collect()
}

fn reference(item: &Item) -> Option<GhRef> {
    match item {
        Item::Issue { repo, number } | Item::PullRequest { repo, number } => {
            Some((repo.as_str().to_owned(), *number))
        }
        Item::Decision { .. } | Item::Question { .. } | Item::Expectation { .. } => None,
    }
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    /// One pass: read every epic from the register, then report where
    /// their issues and pull requests stand. Nothing happens before the
    /// first snapshot, while GitHub cannot be read, while the service is
    /// not set up or the viewer is signed out of it, or sooner than
    /// [`ITEMS_EVERY`] after the last pass.
    pub async fn report_epic_items_once(&self) -> Result<ItemsReported, ApiError> {
        let Some(snapshot) = self.app.snapshot().filter(|snapshot| snapshot.github.ok) else {
            return Ok(ItemsReported::default());
        };
        let hub = self.hub().await?;
        if hub.address().is_none() || hub.connection_state() != ConnectionState::Connected {
            return Ok(ItemsReported::default());
        }
        if !self.items.take_pass(Instant::now()) {
            return Ok(ItemsReported::default());
        }
        // Every epic: a category's progress counts done and dropped ones
        // too, and their items may not all have been seen settled.
        let roadmap = hub
            .roadmap(ReadRoadmapQuery {
                show: Some(EpicFilter::All),
                area: None,
                detail: None,
                releases: None,
                category: None,
            })
            .await
            .map_err(api)?;
        let wanted = wanted_in(&roadmap);
        let listed = listed_in(&snapshot);
        // As of the snapshot, so that one a few minutes old never passes
        // for newer than what another app saw since.
        let seen_at = snapshot.generated_at;
        let mut done = ItemsReported {
            ran: true,
            ..ItemsReported::default()
        };

        // The pull requests the snapshot holds are open, even one the
        // register holds merged or closed (it was reopened): no query.
        let mut reports: Vec<EpicItemReport> = wanted
            .iter()
            .filter_map(|entry| {
                let title = listed.get(&key_of(&entry.item)?)?;
                report_of(
                    &entry.item,
                    entry.seen.as_ref(),
                    title,
                    GithubState::Open,
                    None,
                    seen_at,
                )
            })
            .collect();

        // The rest from GitHub, one query a batch. What GitHub answered is
        // noted as asked only once the register took its report.
        let now = Instant::now();
        let ask = self.items.to_ask(&wanted, &listed, now);
        let mut answers: Vec<(Key, bool)> = Vec::new();
        for batch in ask.chunks(BATCH) {
            let refs: Vec<GhRef> = batch.iter().filter_map(reference).collect();
            done.queries += 1;
            done.asked += refs.len();
            let found = match self.app.epic_item_states(&refs).await {
                Ok(found) => found,
                Err(error) => {
                    log::debug!("decisions: the items of epics were not read: {error}");
                    break;
                }
            };
            let asked: Vec<Wanted> = wanted
                .iter()
                .filter(|entry| batch.contains(&entry.item))
                .cloned()
                .collect();
            reports.extend(reports_from(&asked, &found, Utc::now()));
            answers.extend(batch.iter().filter_map(key_of).map(|key| {
                let had = found_for(&key, &found).is_some();
                (key, had)
            }));
        }

        let mut failed: Option<ApiError> = None;
        let mut unsent: HashSet<Key> = HashSet::new();
        for chunk in reports.chunks(MAX_EPIC_ITEM_REPORTS) {
            if failed.is_none() {
                let request = ReportEpicItemsRequest {
                    items: chunk.to_vec(),
                };
                match hub.report_epic_items(request).await {
                    Ok(_) => {
                        done.reported += chunk.len();
                        continue;
                    }
                    Err(error) => failed = Some(api(error)),
                }
            }
            unsent.extend(chunk.iter().filter_map(|report| key_of(&report.item)));
        }
        self.items.answered(
            answers.into_iter().filter(|(key, _)| !unsent.contains(key)),
            now,
        );
        match failed {
            Some(error) => Err(error),
            None => Ok(done),
        }
    }

    /// A pass after a snapshot, with its one line in the log: counts only,
    /// nothing of an issue or a pull request.
    pub(crate) async fn report_epic_items_after_snapshot(&self) {
        match self.report_epic_items_once().await {
            Ok(done) if done.ran && (done.queries > 0 || done.reported > 0) => log::debug!(
                "decisions: asked GitHub about {} items of epics in {} queries, reported {}",
                done.asked,
                done.queries,
                done.reported
            ),
            Ok(_) => {}
            Err(error) => log::debug!(
                "decisions: the items of epics were not reported: {}",
                error.message
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    use super::*;

    fn repo() -> decisions_core::ids::Repo {
        "dashpay/platform".parse().unwrap()
    }

    fn issue(number: u64) -> Item {
        Item::Issue {
            repo: repo(),
            number,
        }
    }

    fn pull_request(number: u64) -> Item {
        Item::PullRequest {
            repo: repo(),
            number,
        }
    }

    fn noon(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    fn wanted(item: Item) -> Wanted {
        Wanted { item, seen: None }
    }

    fn key(item: &Item) -> Key {
        key_of(item).unwrap()
    }

    #[test]
    fn should_ask_each_item_at_most_every_thirty_minutes_and_skip_the_listed_ones() {
        let watcher = ItemWatcher::default();
        let start = Instant::now();
        let settled = Wanted {
            item: issue(4),
            seen: Some(Sighting {
                title: "Done".into(),
                state: GithubState::Completed,
                closed_at: None,
                observed_at: noon(18),
            }),
        };
        let all = vec![
            wanted(issue(1)),
            wanted(pull_request(2)),
            wanted(pull_request(3)),
            settled,
        ];
        let listed: HashMap<Key, String> = [(
            ("dashpay/platform".to_owned(), 3, true),
            "Listed".to_owned(),
        )]
        .into();
        assert_eq!(
            watcher.to_ask(&all, &listed, start),
            vec![issue(1), pull_request(2)]
        );
        // Not noted until GitHub answered and the register took it.
        assert_eq!(watcher.to_ask(&all, &listed, start).len(), 2);
        watcher.answered(
            [(key(&issue(1)), true), (key(&pull_request(2)), true)],
            start,
        );
        assert!(watcher.to_ask(&all, &listed, start).is_empty());
        let nearly = start + ITEM_READ_EVERY - Duration::from_secs(1);
        assert!(watcher.to_ask(&all, &listed, nearly).is_empty());
        assert_eq!(
            watcher.to_ask(&all, &listed, start + ITEM_READ_EVERY).len(),
            2
        );

        // At most four queries' worth in one pass.
        let many: Vec<Wanted> = (1..=500).map(|n| wanted(issue(n))).collect();
        let fresh = ItemWatcher::default();
        assert_eq!(
            fresh.to_ask(&many, &HashMap::new(), start).len(),
            BATCH * MAX_ITEM_QUERIES
        );

        // One pass every five minutes.
        assert!(watcher.take_pass(start));
        assert!(!watcher.take_pass(start + ITEMS_EVERY - Duration::from_secs(1)));
        assert!(watcher.take_pass(start + ITEMS_EVERY));
        watcher.forget();
        assert!(watcher.take_pass(start));
    }

    #[test]
    fn should_ask_less_often_about_an_item_github_keeps_giving_nothing_for() {
        let watcher = ItemWatcher::default();
        let start = Instant::now();
        let gone = vec![wanted(issue(1))];
        let none = HashMap::new();
        let mut at = start;
        for _ in 0..MISSES_BEFORE_BACKING_OFF {
            assert_eq!(watcher.to_ask(&gone, &none, at), vec![issue(1)]);
            watcher.answered([(key(&issue(1)), false)], at);
            at += ITEM_READ_EVERY;
        }
        // Three empty answers in a row: once a day after.
        assert!(watcher.to_ask(&gone, &none, at).is_empty());
        let last = at - ITEM_READ_EVERY;
        let nearly = last + MISSING_ITEM_READ_EVERY - Duration::from_secs(1);
        assert!(watcher.to_ask(&gone, &none, nearly).is_empty());
        let day = last + MISSING_ITEM_READ_EVERY;
        assert_eq!(watcher.to_ask(&gone, &none, day), vec![issue(1)]);
        // Found again: back to every thirty minutes.
        watcher.answered([(key(&issue(1)), true)], day);
        assert_eq!(
            watcher.to_ask(&gone, &none, day + ITEM_READ_EVERY),
            vec![issue(1)]
        );
        // Two empty answers are not yet enough.
        let other = vec![wanted(issue(2))];
        watcher.answered([(key(&issue(2)), false)], start);
        watcher.answered([(key(&issue(2)), false)], start);
        assert_eq!(
            watcher.to_ask(&other, &none, start + ITEM_READ_EVERY),
            vec![issue(2)]
        );
    }

    #[test]
    fn should_report_only_what_is_new_and_what_the_register_takes() {
        let read = |number: u64, pull_request: bool, state: GithubState| GhItemState {
            repo: "DashPay/Platform".into(),
            number,
            pull_request,
            title: format!(" Item {number} "),
            state,
            closed_at: Some(noon(18)),
        };
        let known = Sighting {
            title: "Item 4".into(),
            state: GithubState::Merged,
            closed_at: Some(noon(18)),
            observed_at: noon(17),
        };
        let asked = vec![
            wanted(issue(1)),
            wanted(pull_request(2)),
            // Joined as a pull request, an issue on GitHub: left out.
            wanted(pull_request(3)),
            Wanted {
                item: pull_request(4),
                seen: Some(known),
            },
            // Not found on GitHub: left out.
            wanted(issue(5)),
        ];
        let found = vec![
            read(1, false, GithubState::NotPlanned),
            read(2, true, GithubState::Open),
            read(3, false, GithubState::Completed),
            read(4, true, GithubState::Merged),
        ];
        let reports = reports_from(&asked, &found, noon(19));
        let summary: Vec<(Item, GithubState, Option<DateTime<Utc>>)> = reports
            .iter()
            .map(|report| (report.item.clone(), report.state, report.closed_at))
            .collect();
        assert_eq!(
            summary,
            [
                (issue(1), GithubState::NotPlanned, Some(noon(18))),
                // Open: no time it was closed.
                (pull_request(2), GithubState::Open, None),
            ]
        );
        assert_eq!(reports[0].title, "Item 1");
        assert!(
            ReportEpicItemsRequest { items: reports }
                .problems()
                .is_empty()
        );
    }
}
