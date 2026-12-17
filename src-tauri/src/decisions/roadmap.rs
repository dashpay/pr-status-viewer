//! The import of the roadmap's epic issues: tells the team's register what
//! the app sees of the GitHub issues labelled as roadmap epics in each
//! tracked project. The register makes one epic for each issue it has
//! none for, and keeps what was last seen of the others.
//!
//! The decisions service reads nothing from GitHub, so an app does, as it
//! does for the pull requests decisions link to (`observe.rs`). It runs
//! after a snapshot of the sync engine, and only while GitHub could be
//! read, the service is set up and the viewer is signed in to it. Each
//! project is read in ONE small query (`github/roadmap.rs`), at most once
//! every thirty minutes; a read or a report that failed is tried again
//! after five. Nothing is reported for a project that could not be read.
//!
//! Nothing here writes to GitHub. A report holds what GitHub shows of an
//! issue (its number, title, state, milestone and sub-issue counts), and
//! the log holds none of it: one line with the counts.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use decisions_client::ConnectionState;
use decisions_core::api::{ApiError, EpicIssueReport, ReportEpicIssuesRequest};
use decisions_core::ids::Repo;
use decisions_core::limits::{MAX_EPIC_ISSUE_REPORTS, MAX_OBSERVED_TEXT_CHARS};
use decisions_core::roadmap::SubIssues;
use tokio::time::Instant;

use super::service::{Decisions, api};
use super::source::{AppSide, HubBuilder};
use crate::github::roadmap::GhEpicIssue;

/// The least time between two reads of one project's epic issues.
pub const EPIC_ISSUES_EVERY: Duration = Duration::from_secs(30 * 60);
/// How long a project is left alone after its read, or the report of it,
/// failed.
pub const EPIC_ISSUES_RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// When each project may be read next, by lower-cased repository.
#[derive(Default)]
pub struct EpicImporter {
    next: Mutex<HashMap<String, Instant>>,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Imported {
    /// Projects whose epic issues were read from GitHub, one query each.
    pub read: usize,
    /// Epic issues reported to the register.
    pub reported: usize,
    /// Epics the register made for issues it had none for.
    pub created: usize,
    /// Epic issues GitHub has that one query could not hold, and so were
    /// left out.
    pub left_out: u64,
}

impl EpicImporter {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Instant>> {
        self.next
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The hub is a new one (another service, or another sign-in): it has
    /// to be told of every project again.
    pub(crate) fn forget(&self) {
        self.lock().clear();
    }

    /// The projects among `repos` whose epic issues may be read now, each
    /// once, in the order given.
    pub(crate) fn due(&self, repos: &[String], now: Instant) -> Vec<String> {
        let next = self.lock();
        let mut due: Vec<String> = Vec::new();
        for repo in repos {
            let key = repo.to_ascii_lowercase();
            let waits = next.get(&key).is_some_and(|at| now < *at);
            if !waits && !due.iter().any(|known| known.eq_ignore_ascii_case(repo)) {
                due.push(repo.clone());
            }
        }
        due
    }

    /// Notes that `repo` is not to be read again for `wait`.
    pub(crate) fn note(&self, repo: &str, now: Instant, wait: Duration) {
        self.lock().insert(repo.to_ascii_lowercase(), now + wait);
    }
}

/// `text` cut to what the register keeps of an issue's title or milestone,
/// so that one very long title cannot have a whole report refused.
fn kept(text: &str) -> String {
    text.chars().take(MAX_OBSERVED_TEXT_CHARS).collect()
}

/// The report of one issue of `repo`, as the register takes it.
pub(crate) fn report_of(
    repo: &Repo,
    issue: &GhEpicIssue,
    observed_at: DateTime<Utc>,
) -> EpicIssueReport {
    EpicIssueReport {
        repo: repo.clone(),
        number: issue.number,
        title: kept(&issue.title),
        open: issue.open,
        milestone: issue.milestone.as_deref().map(kept),
        sub_issues: issue
            .sub_issues
            .map(|(total, done)| SubIssues { total, done }),
        url: issue.url.clone(),
        observed_at,
    }
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    /// One pass: read the epic issues of each tracked project that is due
    /// and report them to the team's register. Nothing happens before the
    /// first snapshot, while GitHub cannot be read, or while the service
    /// is not set up or the viewer is signed out of it.
    pub async fn import_epics_once(&self) -> Result<Imported, ApiError> {
        let Some(snapshot) = self.app.snapshot().filter(|snapshot| snapshot.github.ok) else {
            return Ok(Imported::default());
        };
        let hub = self.hub().await?;
        if hub.address().is_none() || hub.connection_state() != ConnectionState::Connected {
            return Ok(Imported::default());
        }
        let tracked: Vec<String> = snapshot
            .projects
            .iter()
            .filter(|project| project.error.is_none())
            .map(|project| project.repo.clone())
            .collect();
        let mut done = Imported::default();
        for name in self.importer.due(&tracked, Instant::now()) {
            let Ok(repo) = Repo::parse(&name) else {
                continue;
            };
            done.read += 1;
            let found = match self.app.epic_issues(&name).await {
                Ok(found) => found,
                Err(error) => {
                    log::debug!("decisions: the epic issues of a project were not read: {error}");
                    self.importer
                        .note(&name, Instant::now(), EPIC_ISSUES_RETRY_AFTER);
                    continue;
                }
            };
            let seen_at = Utc::now();
            let reports: Vec<EpicIssueReport> = found
                .issues
                .iter()
                .map(|issue| report_of(&repo, issue, seen_at))
                .collect();
            let mut sent = true;
            for chunk in reports.chunks(MAX_EPIC_ISSUE_REPORTS) {
                let request = ReportEpicIssuesRequest {
                    issues: chunk.to_vec(),
                };
                match hub.report_epic_issues(request).await.map_err(api) {
                    Ok(answer) => {
                        done.reported += chunk.len();
                        done.created += answer.created.len();
                    }
                    Err(error) => {
                        log::debug!(
                            "decisions: epic issues were not reported: {}",
                            error.message
                        );
                        sent = false;
                        break;
                    }
                }
            }
            done.left_out += found.total.saturating_sub(found.issues.len() as u64);
            let wait = if sent {
                EPIC_ISSUES_EVERY
            } else {
                EPIC_ISSUES_RETRY_AFTER
            };
            self.importer.note(&name, Instant::now(), wait);
        }
        Ok(done)
    }

    /// A pass of the import after a snapshot, with its one line in the
    /// log: counts only, nothing from an issue.
    pub(crate) async fn import_epics_after_snapshot(&self) {
        match self.import_epics_once().await {
            Ok(done) if done.read > 0 => log::debug!(
                "decisions: read the epic issues of {} projects, reported {} ({} new epics, {} \
                 left out)",
                done.read,
                done.reported,
                done.created,
                done.left_out
            ),
            Ok(_) => {}
            Err(error) => log::debug!("decisions: epic issues not imported: {}", error.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn should_report_an_issue_as_github_showed_it_with_long_text_cut_to_what_is_kept() {
        let repo = Repo::parse("dashpay/platform").unwrap();
        let seen_at = Utc::now();
        let issue = GhEpicIssue {
            number: 7012,
            title: "Epic: post-quantum identity keys".into(),
            open: false,
            url: "https://github.com/dashpay/platform/issues/7012".into(),
            milestone: Some("v5.2".into()),
            sub_issues: Some((8, 3)),
        };
        let report = report_of(&repo, &issue, seen_at);
        assert_eq!(report.repo, repo);
        assert_eq!(report.number, 7012);
        assert_eq!(report.title, "Epic: post-quantum identity keys");
        assert!(!report.open);
        assert_eq!(report.milestone.as_deref(), Some("v5.2"));
        assert_eq!(report.sub_issues, Some(SubIssues { total: 8, done: 3 }));
        assert_eq!(report.url, issue.url);
        assert_eq!(report.observed_at, seen_at);

        let long = GhEpicIssue {
            title: "é".repeat(MAX_OBSERVED_TEXT_CHARS + 40),
            milestone: Some("m".repeat(MAX_OBSERVED_TEXT_CHARS + 1)),
            sub_issues: None,
            ..issue
        };
        let report = report_of(&repo, &long, seen_at);
        assert_eq!(report.title.chars().count(), MAX_OBSERVED_TEXT_CHARS);
        assert_eq!(
            report.milestone.map(|m| m.chars().count()),
            Some(MAX_OBSERVED_TEXT_CHARS)
        );
        // What the register is sent passes its own check.
        let request = ReportEpicIssuesRequest {
            issues: vec![report_of(&repo, &long, seen_at)],
        };
        assert!(request.problems().is_empty());
    }
}
