//! Tells the registers what the app sees of the pull requests decisions
//! link to: open, merged or closed, and the head commit. The registers
//! count what a decision frees from it, mark a grading out of date when a
//! head moves, and call a carried-out decision done when its pull requests
//! have landed.
//!
//! It runs after each snapshot of the sync engine. What it reports comes
//! from the snapshot. A linked pull request the snapshot does not hold (it
//! merged or closed, so the list dropped it, or it was never listed) is
//! read from GitHub: all such pull requests in ONE small query, each at
//! most every five minutes, and never again once it is seen merged or
//! closed. The same observation of the same pull request is reported at
//! most every five minutes; a new state or head is reported at once.
//!
//! A report holds only repository names, numbers, states and commit ids,
//! nothing of a decision.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use decisions_client::Hub;
use decisions_core::api::{
    ApiError, DecisionView, ListDecisionsQuery, ListOrder, PullRequestReport,
    ReportPullRequestsRequest, StatusFilter,
};
use decisions_core::ids::{CommitSha, Repo};
use decisions_core::limits::{MAX_PAGE_SIZE, MAX_PULL_REQUEST_REPORTS};
use decisions_core::link::{LinkTarget, PullRequestState};
use decisions_core::status::StatusKind;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::service::{Decisions, api};
use super::source::{AppSide, HubBuilder};
use crate::github::decisions::{BATCH, GhPrLife, GhPrObserved, GhRef};
use crate::model::Snapshot;

/// The least time between two reports of the same observation of a pull
/// request, and between two reads of the same pull request from GitHub.
pub const SAME_PULL_REQUEST_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the list of linked pull requests is reused when no change to a
/// decision was heard of.
const LINKS_TTL: Duration = Duration::from_secs(5 * 60);
/// The most pages of decisions read for their links.
const MAX_LINK_PAGES: usize = 25;

/// Lower-cased repository and number.
type Key = (String, u64);

fn key(repo: &str, number: u64) -> Key {
    (repo.to_ascii_lowercase(), number)
}

/// A pull request some decision that is still followed links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkedPr {
    pub repo: Repo,
    pub number: u64,
    /// Every link to it already holds a merged or closed observation: the
    /// registers need nothing more about it.
    pub settled: bool,
}

/// What was seen of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    state: PullRequestState,
    head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Seen(Seen),
    /// GitHub did not find it, or could not be asked.
    Nothing,
}

#[derive(Default)]
struct State {
    links: Option<(Vec<LinkedPr>, Instant)>,
    /// What was last reported of each pull request, and when.
    reported: HashMap<Key, (Seen, Instant)>,
    /// What GitHub last said of each pull request outside the snapshot,
    /// and when it was asked.
    read: HashMap<Key, (Read, Instant)>,
}

/// What the area remembers between passes.
#[derive(Default)]
pub struct Observer {
    state: Mutex<State>,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Observed {
    /// Pull requests asked of GitHub, in one query.
    pub asked: usize,
    /// Observations reported to the registers.
    pub reported: usize,
}

impl Observer {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A decision changed, or the hub is a new one: read the links again.
    pub(crate) fn forget_links(&self) {
        self.lock().links = None;
    }

    fn links(&self, now: Instant) -> Option<Vec<LinkedPr>> {
        match &self.lock().links {
            Some((links, at)) if now.duration_since(*at) < LINKS_TTL => Some(links.clone()),
            _ => None,
        }
    }

    /// The linked pull requests to ask GitHub about now: the ones outside
    /// the snapshot that are not settled, not seen merged or closed
    /// already, and not asked about in the last five minutes. At most one
    /// query's worth.
    fn to_ask(&self, linked: &[LinkedPr], listed: &HashMap<Key, Seen>, now: Instant) -> Vec<GhRef> {
        let state = self.lock();
        linked
            .iter()
            .filter(|pr| !pr.settled)
            .filter(|pr| !listed.contains_key(&key(pr.repo.as_str(), pr.number)))
            .filter(
                |pr| match state.read.get(&key(pr.repo.as_str(), pr.number)) {
                    None => true,
                    Some((Read::Seen(seen), _)) if seen.state != PullRequestState::Open => false,
                    Some((_, at)) => now.duration_since(*at) >= SAME_PULL_REQUEST_EVERY,
                },
            )
            .take(BATCH)
            .map(|pr| (pr.repo.as_str().to_owned(), pr.number))
            .collect()
    }

    /// Notes what GitHub said of `asked`. One it did not answer for keeps
    /// what was known of it, and is not asked again for five minutes.
    fn note_read(&self, asked: &[GhRef], found: &[GhPrObserved], now: Instant) {
        let mut state = self.lock();
        for (repo, number) in asked {
            let key = key(repo, *number);
            let seen = found
                .iter()
                .find(|pr| pr.number == *number && pr.repo.eq_ignore_ascii_case(repo))
                .map(|pr| Seen {
                    state: match pr.state {
                        GhPrLife::Open => PullRequestState::Open,
                        GhPrLife::Merged => PullRequestState::Merged,
                        GhPrLife::Closed => PullRequestState::Closed,
                    },
                    head: pr.head_sha.clone(),
                });
            let read = match (seen, state.read.remove(&key)) {
                (Some(seen), _) => Read::Seen(seen),
                (None, Some((known @ Read::Seen(_), _))) => known,
                (None, _) => Read::Nothing,
            };
            state.read.insert(key, (read, now));
        }
    }

    /// The observations to report now: of each linked pull request that
    /// something is known of, unless the same was reported in the last
    /// five minutes.
    fn due(
        &self,
        linked: &[LinkedPr],
        listed: &HashMap<Key, Seen>,
        now: Instant,
        observed_at: DateTime<Utc>,
    ) -> Vec<(PullRequestReport, Seen)> {
        let state = self.lock();
        linked
            .iter()
            .filter_map(|pr| {
                let key = key(pr.repo.as_str(), pr.number);
                let seen = match (listed.get(&key), state.read.get(&key)) {
                    (Some(seen), _) => seen.clone(),
                    // Already known to the registers as merged or closed.
                    (None, _) if pr.settled => return None,
                    (None, Some((Read::Seen(seen), _))) => seen.clone(),
                    (None, _) => return None,
                };
                if let Some((before, at)) = state.reported.get(&key)
                    && before == &seen
                    && now.duration_since(*at) < SAME_PULL_REQUEST_EVERY
                {
                    return None;
                }
                let report = PullRequestReport {
                    repo: pr.repo.clone(),
                    number: pr.number,
                    state: seen.state,
                    head: seen
                        .head
                        .as_deref()
                        .and_then(|sha| CommitSha::parse(sha).ok()),
                    observed_at,
                };
                Some((report, seen))
            })
            .collect()
    }

    fn note_reported(&self, reports: &[(PullRequestReport, Seen)], now: Instant) {
        let mut state = self.lock();
        for (report, seen) in reports {
            state.reported.insert(
                key(report.repo.as_str(), report.number),
                (seen.clone(), now),
            );
        }
    }
}

/// The statuses whose decisions are still followed: everything that has
/// not ended. A carried-out decision is among them, because it is done
/// only when the pull requests it blocked have landed.
fn followed_statuses() -> StatusFilter {
    StatusFilter(
        StatusKind::ALL
            .into_iter()
            .filter(|kind| !kind.is_final() && *kind != StatusKind::Done)
            .collect(),
    )
}

/// The pull requests `views` link to, each once.
pub(crate) fn linked_in(views: &[DecisionView]) -> Vec<LinkedPr> {
    let mut linked: Vec<LinkedPr> = Vec::new();
    for link in views.iter().flat_map(|view| &view.decision.links) {
        let LinkTarget::PullRequest { repo, number, .. } = &link.target else {
            continue;
        };
        let settled = link.target.is_settled_pull_request();
        match linked
            .iter_mut()
            .find(|pr| &pr.repo == repo && pr.number == *number)
        {
            Some(seen) => seen.settled &= settled,
            None => linked.push(LinkedPr {
                repo: repo.clone(),
                number: *number,
                settled,
            }),
        }
    }
    linked
}

/// The open pull requests the snapshot lists, with their head commits.
fn listed_in(snapshot: &Snapshot) -> HashMap<Key, Seen> {
    snapshot
        .projects
        .iter()
        .flat_map(|project| &project.prs)
        .map(|pr| {
            let head = Some(pr.head_sha.trim().to_owned()).filter(|sha| !sha.is_empty());
            (
                key(&pr.repo, pr.number),
                Seen {
                    state: PullRequestState::Open,
                    head,
                },
            )
        })
        .collect()
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    /// The pull requests the decisions still followed link to, from both
    /// registers. Reused until a decision changes, or for five minutes.
    async fn linked_pull_requests(&self, hub: &Hub) -> Result<Vec<LinkedPr>, ApiError> {
        let now = Instant::now();
        if let Some(links) = self.observer.links(now) {
            return Ok(links);
        }
        let mut views: Vec<DecisionView> = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_LINK_PAGES {
            let query = ListDecisionsQuery {
                status: Some(followed_statuses()),
                order: Some(ListOrder::Recent),
                cursor,
                limit: Some(MAX_PAGE_SIZE),
                ..ListDecisionsQuery::default()
            };
            let page = self.part(hub.list(query).await.map_err(api)?);
            views.extend(page.items);
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let links = linked_in(&views);
        self.observer.lock().links = Some((links.clone(), now));
        Ok(links)
    }

    /// One pass: read what is missing from GitHub in one query, then report
    /// what is due. Nothing happens before the first snapshot, or while
    /// GitHub cannot be read: an empty list then says nothing about what
    /// merged.
    pub async fn observe_once(&self) -> Result<Observed, ApiError> {
        let Some(snapshot) = self.app.snapshot().filter(|snapshot| snapshot.github.ok) else {
            return Ok(Observed::default());
        };
        let hub = self.hub().await?;
        let linked = self.linked_pull_requests(&hub).await?;
        if linked.is_empty() {
            return Ok(Observed::default());
        }
        let listed = listed_in(&snapshot);

        let ask = self.observer.to_ask(&linked, &listed, Instant::now());
        if !ask.is_empty() {
            let found = match self.app.pull_request_states(&ask).await {
                Ok(found) => found,
                Err(error) => {
                    log::debug!("decisions: linked pull requests were not read: {error}");
                    Vec::new()
                }
            };
            self.observer.note_read(&ask, &found, Instant::now());
        }

        let now = Instant::now();
        let due = self.observer.due(&linked, &listed, now, Utc::now());
        for chunk in due.chunks(MAX_PULL_REQUEST_REPORTS) {
            let request = ReportPullRequestsRequest {
                pull_requests: chunk.iter().map(|(report, _)| report.clone()).collect(),
            };
            self.part(hub.report_pull_requests(request).await.map_err(api)?);
            self.observer.note_reported(chunk, now);
        }
        Ok(Observed {
            asked: ask.len(),
            reported: due.len(),
        })
    }

    /// Runs a pass after each snapshot the sync engine publishes. Spawned
    /// once; it lives as long as the app.
    pub async fn watch_snapshots(self: Arc<Self>, snapshots: Arc<Notify>) {
        loop {
            snapshots.notified().await;
            match self.observe_once().await {
                Ok(done) if done.reported > 0 => log::debug!(
                    "decisions: reported {} pull requests ({} read from GitHub)",
                    done.reported,
                    done.asked
                ),
                Ok(_) => {}
                Err(error) => {
                    log::debug!("decisions: pull requests not reported: {}", error.message)
                }
            }
            // The roadmap's epic issues, at most every thirty minutes a
            // project (`roadmap.rs`).
            self.import_epics_after_snapshot().await;
            // Where the issues and pull requests of open epics stand, at
            // most every five minutes, each read at most every thirty
            // (`items.rs`).
            self.report_epic_items_after_snapshot().await;
        }
    }
}

/// The rules above, for a test that makes up its own times.
#[cfg(test)]
impl Observer {
    pub(crate) fn test_to_ask(
        &self,
        linked: &[LinkedPr],
        listed: &HashMap<Key, ()>,
        now: Instant,
    ) -> Vec<GhRef> {
        self.to_ask(linked, &test_listed(listed), now)
    }

    pub(crate) fn test_note_read(&self, asked: &[GhRef], found: &[GhPrObserved], now: Instant) {
        self.note_read(asked, found, now);
    }

    pub(crate) fn test_due(
        &self,
        linked: &[LinkedPr],
        listed: &HashMap<Key, ()>,
        now: Instant,
        observed_at: DateTime<Utc>,
    ) -> Vec<PullRequestReport> {
        self.due(linked, &test_listed(listed), now, observed_at)
            .into_iter()
            .map(|(report, _)| report)
            .collect()
    }

    pub(crate) fn test_note_reported(
        &self,
        linked: &[LinkedPr],
        listed: &HashMap<Key, ()>,
        now: Instant,
    ) {
        let due = self.due(linked, &test_listed(listed), now, Utc::now());
        self.note_reported(&due, now);
    }
}

/// Pull requests on the app's list, each open with no head known.
#[cfg(test)]
fn test_listed(listed: &HashMap<Key, ()>) -> HashMap<Key, Seen> {
    listed
        .keys()
        .map(|key| {
            (
                key.clone(),
                Seen {
                    state: PullRequestState::Open,
                    head: None,
                },
            )
        })
        .collect()
}
