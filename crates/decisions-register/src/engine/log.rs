//! Calls about what happened: the team log and a decision's history, and
//! the reports of what apps saw of linked pull requests.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, ChangeKind, ListEventsQuery, LogEntry, Page, PullRequestReport,
    ReportPullRequestsRequest, ReportPullRequestsResponse,
};
use decisions_core::decision::{Actor, Decision};
use decisions_core::event::{Event, EventKind};
use decisions_core::ids::DecisionId;
use decisions_core::limits::{MAX_PULL_REQUEST_REPORTS, MAX_SEARCH_CHARS, chars, page_size};
use decisions_core::link::{LinkTarget, PullRequestObserved, PullRequestState};
use decisions_core::port::{self, Endpoint};
use decisions_core::status::Status;

use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows;
use crate::text::Cursor;

/// What the decision's links last knew of a pull request.
fn known<'d>(
    decision: &'d Decision,
    report: &PullRequestReport,
) -> Option<&'d PullRequestObserved> {
    decision.links.iter().find_map(|link| match &link.target {
        LinkTarget::PullRequest {
            repo,
            number,
            observed,
        } if repo == &report.repo && *number == report.number => observed.as_ref(),
        _ => None,
    })
}

fn links_to(decision: &Decision, report: &PullRequestReport) -> bool {
    decision.links.iter().any(|link| {
        matches!(&link.target, LinkTarget::PullRequest { repo, number, .. }
            if repo == &report.repo && *number == report.number)
    })
}

impl Register {
    /// Lists events, newest first, a page at a time: the team log, or one
    /// decision's history. Comments are among them.
    pub fn list_events(
        &self,
        caller: &Caller,
        query: ListEventsQuery,
    ) -> Result<Page<LogEntry>, ApiError> {
        caller.gate(port::ListEvents::NAME)?;
        self.plain_read(|conn| {
            if let Some(text) = &query.text
                && chars(text) > MAX_SEARCH_CHARS
            {
                return Err(Fail::invalid(
                    "text",
                    format!(
                        "The search text is {} characters long; the most is {MAX_SEARCH_CHARS}.",
                        chars(text)
                    ),
                ));
            }
            let limit = page_size(query.limit) as usize;
            let before = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
                None => None,
                Some(Cursor::Below(seq)) => Some(seq),
                Some(_) => return Err(Cursor::refused()),
            };
            let mut rows = rows::events(conn, caller, &query, before, limit + 1)?;
            let more = rows.len() > limit;
            rows.truncate(limit);
            let next_cursor = match rows.last() {
                Some((seq, _)) if more => Some(Cursor::Below(*seq).encode()),
                _ => None,
            };
            Ok(Page {
                items: rows.into_iter().map(|(_, entry)| entry).collect(),
                next_cursor,
            })
        })
    }

    /// Notes what an app saw of pull requests on every link to them. This
    /// is not an edit: no version moves for it. What follows from it does
    /// go through core's rules: a carried-out decision whose blocked pull
    /// requests have all landed is done. A grading core now calls out of
    /// date (a pull request it read has a new head) shows as out of date;
    /// nothing is queued to grade it again. A report older than what is
    /// already known of a pull request is left aside.
    pub fn report_pull_requests(
        &self,
        caller: &Caller,
        request: ReportPullRequestsRequest,
        now: DateTime<Utc>,
    ) -> Result<ReportPullRequestsResponse, ApiError> {
        caller.gate(port::ReportPullRequests::NAME)?;
        self.write(caller, now, |ctx| {
            if request.pull_requests.len() > MAX_PULL_REQUEST_REPORTS {
                return Err(Fail::invalid(
                    "pullRequests",
                    format!(
                        "There are {} pull requests in this report; the most is {MAX_PULL_REQUEST_REPORTS}.",
                        request.pull_requests.len()
                    ),
                ));
            }
            let actor = caller.actor();
            let mut changed: Vec<DecisionId> = Vec::new();
            for report in &request.pull_requests {
                let linked: Vec<DecisionId> = ctx
                    .world
                    .iter()
                    .filter(|decision| links_to(decision, report))
                    .map(|decision| decision.id.clone())
                    .collect();
                for id in linked {
                    if ctx.observe(&id, report, &actor)? && !changed.contains(&id) {
                        changed.push(id);
                    }
                }
            }
            // What was seen is noted everywhere; the answer names only what
            // the caller may read.
            changed.retain(|id| ctx.find(id).is_ok());
            Ok(ReportPullRequestsResponse { changed })
        })
    }
}

impl Ctx<'_> {
    /// Notes one report on one decision. Returns true when it was news.
    fn observe(&mut self, id: &DecisionId, report: &PullRequestReport, actor: &Actor) -> Run<bool> {
        let now = self.now;
        let mut decision = self.held(id)?.clone();
        let before = known(&decision, report).cloned();
        if before
            .as_ref()
            .is_some_and(|known| known.observed_at > report.observed_at)
        {
            return Ok(false);
        }
        if !decision.observe_pull_request(&report.repo, report.number, &report.observed()) {
            return Ok(false);
        }
        self.put(decision)?;

        let name = format!("{}#{}", report.repo, report.number);
        let state_is_new = before.as_ref().map(|known| known.state) != Some(report.state);
        let summary = match (state_is_new, report.state) {
            (false, _) => format!("Pull request {name} has new commits."),
            (true, PullRequestState::Open) => format!("Pull request {name} was seen open."),
            (true, PullRequestState::Merged) => format!("Pull request {name} was seen merged."),
            (true, PullRequestState::Closed) => format!("Pull request {name} was seen closed."),
        };
        self.history(id, ChangeKind::Observed, |event| {
            Event::new(
                event,
                id.clone(),
                actor.clone(),
                now,
                EventKind::PullRequestObserved,
                summary,
            )
        })?;

        // A grading this puts out of date is shown as out of date; nothing
        // is sent for grading until someone asks.
        if self.held(id)?.status == Status::CarriedOut {
            self.finish_if_landed(id, actor)?;
        }
        Ok(true)
    }
}
