//! Goals: each roadmap epic and milestone with its pull requests, the open
//! decisions in its way, and the viewer's next step.
//!
//! [`build_goals`] is pure: it is handed the open decisions as the
//! registers ordered them, the app's snapshot and what GitHub said of the
//! epics, and works nothing out about a decision itself. What a decision
//! frees, its level and its place in the order are the registers' own.
//!
//! There is one goal per epic that an open decision links to, and one per
//! milestone that has open pull requests in the snapshot.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use decisions_core::api::{DecisionView, ListOrder};
use decisions_core::ids::{DecisionId, Login, Repo};
use decisions_core::link::{Direction, LinkTarget, PullRequestState};
use tokio::time::Instant;

use super::types::{Goal, GoalKind, GoalPullRequest, GoalsView};
use crate::github::decisions::{GhIssueTitle, GhRef};
use crate::model::{PullRequest, Snapshot};

/// How many decisions the Goals screen puts at its top.
pub const TOP_DECISIONS: usize = 3;

/// How long an epic's title is reused, and how long one GitHub did not
/// give is not asked for again.
const TITLE_TTL: Duration = Duration::from_secs(30 * 60);
const MISSING_TTL: Duration = Duration::from_secs(5 * 60);

type Key = (String, u64);

fn key(repo: &str, number: u64) -> Key {
    (repo.to_ascii_lowercase(), number)
}

/// The titles of epics, as GitHub gave them, kept between looks at Goals
/// so that opening the screen is at most one small query and usually none.
#[derive(Default)]
pub struct EpicTitles {
    held: Mutex<HashMap<Key, (Option<GhIssueTitle>, Instant)>>,
}

impl EpicTitles {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, (Option<GhIssueTitle>, Instant)>> {
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The epics among `wanted` that GitHub should be asked about now.
    pub(crate) fn to_ask(&self, wanted: &[GhRef], now: Instant) -> Vec<GhRef> {
        let held = self.lock();
        wanted
            .iter()
            .filter(|(repo, number)| match held.get(&key(repo, *number)) {
                None => true,
                Some((Some(_), at)) => now.duration_since(*at) >= TITLE_TTL,
                Some((None, at)) => now.duration_since(*at) >= MISSING_TTL,
            })
            .cloned()
            .collect()
    }

    /// Notes what GitHub said of `asked`. One it gave nothing for keeps the
    /// title it had.
    pub(crate) fn note(&self, asked: &[GhRef], found: Vec<GhIssueTitle>, now: Instant) {
        let mut held = self.lock();
        for (repo, number) in asked {
            let key = key(repo, *number);
            let title = found
                .iter()
                .find(|t| t.number == *number && t.repo.eq_ignore_ascii_case(repo))
                .cloned()
                .or_else(|| held.get(&key).and_then(|(title, _)| title.clone()));
            held.insert(key, (title, now));
        }
    }

    /// Every title held, whatever its age.
    pub(crate) fn known(&self) -> HashMap<Key, GhIssueTitle> {
        self.lock()
            .iter()
            .filter_map(|(key, (title, _))| Some((key.clone(), title.clone()?)))
            .collect()
    }
}

/// The epics the decisions in `open` link to, each once.
pub(crate) fn epics_in(open: &[DecisionView]) -> Vec<GhRef> {
    let mut epics: Vec<GhRef> = Vec::new();
    for link in open.iter().flat_map(|view| &view.decision.links) {
        if let LinkTarget::Epic { repo, number, .. } = &link.target
            && !epics
                .iter()
                .any(|(r, n)| n == number && r.eq_ignore_ascii_case(repo.as_str()))
        {
            epics.push((repo.as_str().to_owned(), *number));
        }
    }
    epics
}

/// What [`build_goals`] is handed.
pub struct GoalsInput<'a> {
    /// The viewer's GitHub login.
    pub viewer: &'a Login,
    /// The open decisions of both registers, in the order of Needs me, as
    /// the registers gave them.
    pub open: &'a [DecisionView],
    /// The app's latest snapshot, when there is one.
    pub snapshot: Option<&'a Snapshot>,
    /// What GitHub said of the epics, by lower-cased repository and number.
    pub epics: &'a HashMap<Key, GhIssueTitle>,
}

fn pr_url(repo: &str, number: u64) -> String {
    format!("https://github.com/{repo}/pull/{number}")
}

/// A link to the open pull requests of a milestone. The snapshot knows a
/// milestone by its title only, so this is the search GitHub's own
/// milestone filter makes.
fn milestone_url(repo: &str, title: &str) -> String {
    let mut quoted = String::new();
    for byte in title.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                quoted.push(char::from(byte));
            }
            other => quoted.push_str(&format!("%{other:02X}")),
        }
    }
    format!("https://github.com/{repo}/pulls?q=is%3Aopen+is%3Apr+milestone%3A%22{quoted}%22")
}

/// What the gate says is next for a pull request, as one sentence.
fn next_step_of(pr: &PullRequest) -> Option<String> {
    let step = pr.next_step.as_ref()?;
    let text = step
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|detail| !detail.is_empty())
        .unwrap_or(step.label.trim());
    (!text.is_empty()).then(|| format!("{}#{}: {text}", pr.repo, pr.number))
}

/// The pull requests a decision blocks.
fn blocked_pull_requests(
    view: &DecisionView,
) -> impl Iterator<Item = (&Repo, u64, PullRequestState)> {
    view.decision.links.iter().filter_map(|link| {
        let LinkTarget::PullRequest {
            repo,
            number,
            observed,
        } = &link.target
        else {
            return None;
        };
        (link.direction == Direction::Blocks).then(|| {
            let state = observed
                .as_ref()
                .map_or(PullRequestState::Open, |seen| seen.state);
            (repo, *number, state)
        })
    })
}

/// The viewer's next step towards a goal: the first decision in its way
/// when there is one, else what is next for its first pull request.
fn next_step(
    viewer: &Login,
    in_the_way: &[&DecisionView],
    listed: &[&PullRequest],
) -> Option<String> {
    match in_the_way.first() {
        Some(first) if first.decision.is_decider(viewer) => {
            Some(format!("Decide {}", first.decision.id))
        }
        Some(first) => Some(format!(
            "Waiting for {} to decide {}",
            first.decision.decider, first.decision.id
        )),
        None => listed.iter().find_map(|pr| next_step_of(pr)),
    }
}

/// Builds the Goals view.
pub fn build_goals(input: &GoalsInput<'_>) -> GoalsView {
    let viewer = input.viewer;
    let listed: Vec<&PullRequest> = input
        .snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.projects)
        .flat_map(|project| &project.prs)
        .collect();
    let find_listed = |repo: &str, number: u64| {
        listed
            .iter()
            .copied()
            .find(|pr| pr.number == number && pr.repo.eq_ignore_ascii_case(repo))
    };
    let is_viewer = |login: &str| login.eq_ignore_ascii_case(viewer.as_str());
    let mut goals: Vec<Goal> = Vec::new();

    // One goal per epic an open decision links to, in the order the
    // decisions come: the epic of the most important decision first.
    for (repo_text, number) in epics_in(input.open) {
        let Ok(repo) = Repo::parse(&repo_text) else {
            continue;
        };
        let in_the_way: Vec<&DecisionView> = input
            .open
            .iter()
            .filter(|view| {
                view.decision.links.iter().any(|link| {
                    matches!(&link.target,
                        LinkTarget::Epic { repo: r, number: n, .. } if r == &repo && *n == number)
                })
            })
            .collect();
        let mut pull_requests: Vec<GoalPullRequest> = Vec::new();
        for (pr_repo, pr_number, state) in in_the_way
            .iter()
            .flat_map(|view| blocked_pull_requests(view))
        {
            if pull_requests
                .iter()
                .any(|pr| &pr.repo == pr_repo && pr.number == pr_number)
            {
                continue;
            }
            let on_list = find_listed(pr_repo.as_str(), pr_number);
            pull_requests.push(GoalPullRequest {
                repo: pr_repo.clone(),
                number: pr_number,
                title: on_list
                    .map_or_else(|| format!("{pr_repo}#{pr_number}"), |pr| pr.title.clone()),
                url: on_list
                    .map_or_else(|| pr_url(pr_repo.as_str(), pr_number), |pr| pr.url.clone()),
                // A pull request on the app's list is open, whatever was
                // last reported of it.
                state: if on_list.is_some() {
                    PullRequestState::Open
                } else {
                    state
                },
            });
        }
        let of_goal: Vec<&PullRequest> = pull_requests
            .iter()
            .filter_map(|pr| find_listed(pr.repo.as_str(), pr.number))
            .collect();
        let known = input.epics.get(&key(repo.as_str(), number));
        goals.push(Goal {
            id: format!("epic:{repo}#{number}"),
            kind: GoalKind::Epic,
            title: known.map_or_else(|| format!("{repo}#{number}"), |title| title.title.clone()),
            url: known.map_or_else(
                || format!("https://github.com/{repo}/issues/{number}"),
                |title| title.url.clone(),
            ),
            next_step: next_step(viewer, &in_the_way, &of_goal),
            yours: in_the_way
                .iter()
                .any(|view| view.decision.is_decider(viewer))
                || of_goal.iter().any(|pr| is_viewer(&pr.author)),
            decisions: in_the_way
                .iter()
                .map(|view| view.decision.id.clone())
                .collect(),
            pull_requests,
            repo,
        });
    }

    // One goal per milestone with open pull requests in the snapshot, in
    // the snapshot's order of projects, then by title.
    let mut milestones: Vec<(Repo, String)> = Vec::new();
    for pr in &listed {
        let (Some(title), Ok(repo)) = (pr.milestone.as_deref(), Repo::parse(&pr.repo)) else {
            continue;
        };
        let title = title.trim();
        if !title.is_empty() && !milestones.iter().any(|(r, t)| r == &repo && t == title) {
            milestones.push((repo, title.to_owned()));
        }
    }
    let mut by_repo: Vec<Repo> = Vec::new();
    for (repo, _) in &milestones {
        if !by_repo.contains(repo) {
            by_repo.push(repo.clone());
        }
    }
    milestones.sort_by(|a, b| {
        let place = |repo: &Repo| by_repo.iter().position(|r| r == repo);
        place(&a.0).cmp(&place(&b.0)).then_with(|| a.1.cmp(&b.1))
    });
    for (repo, title) in milestones {
        let of_goal: Vec<&PullRequest> = listed
            .iter()
            .copied()
            .filter(|pr| {
                pr.repo.eq_ignore_ascii_case(repo.as_str())
                    && pr.milestone.as_deref().map(str::trim) == Some(title.as_str())
            })
            .collect();
        let in_the_way: Vec<&DecisionView> = input
            .open
            .iter()
            .filter(|view| {
                blocked_pull_requests(view).any(|(pr_repo, pr_number, _)| {
                    of_goal.iter().any(|pr| {
                        pr.number == pr_number && pr.repo.eq_ignore_ascii_case(pr_repo.as_str())
                    })
                })
            })
            .collect();
        goals.push(Goal {
            id: format!("milestone:{repo}:{title}"),
            kind: GoalKind::Milestone,
            url: milestone_url(repo.as_str(), &title),
            next_step: next_step(viewer, &in_the_way, &of_goal),
            yours: in_the_way
                .iter()
                .any(|view| view.decision.is_decider(viewer))
                || of_goal.iter().any(|pr| is_viewer(&pr.author)),
            decisions: in_the_way
                .iter()
                .map(|view| view.decision.id.clone())
                .collect(),
            pull_requests: of_goal
                .iter()
                .map(|pr| GoalPullRequest {
                    repo: repo.clone(),
                    number: pr.number,
                    title: pr.title.clone(),
                    url: pr.url.clone(),
                    state: PullRequestState::Open,
                })
                .collect(),
            title,
            repo,
        });
    }

    GoalsView {
        goals,
        top_decisions: top_decisions(input.open),
    }
}

/// The open decisions that free the most, most first. How much one frees
/// is the registers' count, from its view; what is still equal keeps the
/// order of Needs me.
pub(crate) fn top_decisions(open: &[DecisionView]) -> Vec<DecisionId> {
    let mut ranked: Vec<&DecisionView> = open.iter().collect();
    ranked.sort_by(|a, b| {
        b.frees
            .work_items()
            .cmp(&a.frees.work_items())
            .then_with(|| ListOrder::Importance.compare(a, b))
    });
    ranked
        .into_iter()
        .take(TOP_DECISIONS)
        .map(|view| view.decision.id.clone())
        .collect()
}
