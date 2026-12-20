//! Calls about what happened: the team log, the change stream, and the
//! reports of what apps saw of linked pull requests.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::event::{CommentKind, Event, EventKind};
use crate::ids::{
    CommitSha, DecisionId, DraftId, EpicId, ExpectationId, Login, MeetingId, QuestionId, Repo,
    RoadmapRunId,
};
use crate::link::{PullRequestObserved, PullRequestState};

/// Which events to list: the team log, or one decision's history. Sent as
/// a query string. Answers with a [`crate::api::Page`] of [`LogEntry`],
/// newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListEventsQuery {
    /// Only events of this decision: its history.
    pub decision: Option<DecisionId>,
    /// Only events by this person.
    pub person: Option<Login>,
    /// Only events of decisions about this repository.
    pub project: Option<Repo>,
    /// Only events of this kind. `decided` gives the log of answers.
    pub kind: Option<EventKind>,
    /// Only events whose summary, or whose decision's question, has these
    /// words.
    pub text: Option<String>,
    /// Only events at or after this time.
    pub from: Option<DateTime<Utc>>,
    /// Only events before this time.
    pub to: Option<DateTime<Utc>>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// One row of the team log: an event, with enough of its decision to show
/// the row without another call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// The event.
    pub event: Event,
    /// The decision's question as it is now.
    pub question: String,
    /// The repository the decision is about.
    pub project: Option<Repo>,
    /// The part of the project.
    pub area: Option<String>,
}

/// Where to pick the change stream up. Sent as a query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamQuery {
    /// Send only changes numbered after this one. A client that lost its
    /// connection passes the last `seq` it saw. Without it the stream
    /// starts with what happens next.
    pub after: Option<u64>,
}

/// One message of the change stream: something changed, go and read it.
/// It is sent as a server-sent event named
/// [`crate::api::routes::STREAM_EVENT_NAME`], with this as its JSON data
/// and `seq` as its id. It carries no content of a decision, only which
/// one changed and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "subject",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChangeEvent {
    /// A decision changed.
    Decision {
        /// The number of this change. Each is one more than the last.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The decision that changed.
        decision: DecisionId,
        /// Its version after the change.
        version: u64,
        /// What happened to it.
        change: ChangeKind,
    },
    /// Someone's inbox changed: a draft arrived, or was confirmed or
    /// dismissed. Sent only to that person.
    Inbox {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The draft that changed.
        draft: DraftId,
    },
    /// An expectation was filed, or one of its two parties made a move.
    Expectation {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The expectation that changed.
        expectation: ExpectationId,
        /// Its version after the change.
        version: u64,
    },
    /// A question was asked, one of the two made a move on it, or a
    /// computer took its answer to tell its threads.
    Question {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The question that changed.
        question: QuestionId,
        /// Its version after the change.
        version: u64,
    },
    /// The roadmap changed: an epic or a category was made, changed or
    /// removed, an item was joined or taken out, or an app saw something
    /// new of an epic's issue, or the automatic grouping ran. Read the
    /// roadmap again.
    Roadmap {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The epic that changed, when the change was to one epic only.
        /// Left out when it was to several, to a category, or to none. A
        /// reader that does not know the field reads the change as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        epic: Option<EpicId>,
    },
    /// A run of a roadmap job ("What's left?") was asked for, taken,
    /// answered, failed or stopped. Read the runs a screen shows again.
    RoadmapRun {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The run that changed.
        run: RoadmapRunId,
    },
    /// One of the owner's meetings changed: it was handed in, or a draft
    /// of it was edited, confirmed, discarded or expired. Sent only to the
    /// owner.
    Meeting {
        /// The number of this change.
        seq: u64,
        /// When it happened.
        at: DateTime<Utc>,
        /// The meeting that changed.
        meeting: MeetingId,
    },
}

impl ChangeEvent {
    /// The number of this change.
    pub fn seq(&self) -> u64 {
        match self {
            ChangeEvent::Decision { seq, .. }
            | ChangeEvent::Inbox { seq, .. }
            | ChangeEvent::Expectation { seq, .. }
            | ChangeEvent::Question { seq, .. }
            | ChangeEvent::Roadmap { seq, .. }
            | ChangeEvent::RoadmapRun { seq, .. }
            | ChangeEvent::Meeting { seq, .. } => *seq,
        }
    }
}

/// How a decision changed, for the change stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    /// It was filed.
    Filed,
    /// Its fields, options or links were edited.
    Edited,
    /// A grading arrived.
    Graded,
    /// Its status moved.
    StatusChanged,
    /// Its decider answered.
    Decided,
    /// Its actions changed: confirmed, taken, done or failed.
    ActionsChanged,
    /// A grading job for it was queued, taken or finished.
    JobsChanged,
    /// A linked pull request was seen in a new state, or its level by the
    /// rules changed. The version did not move.
    Observed,
    /// Someone commented. The version did not move.
    Commented,
}

/// Comments on a decision. Anyone who is signed in may.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommentRequest {
    /// The comment, in plain words.
    pub text: String,
    /// What the comment is: a note (when left out), a question to the
    /// grader, or the grader's reply. Only a person asks a question: a
    /// register refuses one from an agent's tool.
    #[serde(default, skip_serializing_if = "CommentKind::is_note")]
    pub kind: CommentKind,
}

/// The answer to commenting: the comment, as the history event it became
/// (kind `commented`, with the whole comment as `detail.text`, and
/// `detail.kind` when it is a question or a reply).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentResponse {
    /// The event.
    pub event: Event,
}

/// Reports what an app saw of pull requests on GitHub, so that what
/// decisions free can be counted where GitHub is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPullRequestsRequest {
    /// One entry per pull request seen.
    pub pull_requests: Vec<PullRequestReport>,
}

/// What an app saw of one pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestReport {
    /// The repository.
    pub repo: Repo,
    /// The pull request's number.
    pub number: u64,
    /// Open, merged or closed.
    pub state: PullRequestState,
    /// Its head commit, when the app knew it.
    pub head: Option<CommitSha>,
    /// When the app saw it.
    pub observed_at: DateTime<Utc>,
}

impl PullRequestReport {
    /// The observation to note on the links to this pull request (see
    /// [`crate::decision::Decision::observe_pull_request`]).
    pub fn observed(&self) -> PullRequestObserved {
        PullRequestObserved {
            state: self.state,
            head: self.head.clone(),
            observed_at: self.observed_at,
        }
    }
}

/// The answer to a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPullRequestsResponse {
    /// The decisions on which something new was noted.
    pub changed: Vec<DecisionId>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::{at, repo, sha};

    #[test]
    fn should_write_a_change_tagged_by_its_subject() {
        let change = ChangeEvent::Decision {
            seq: 41,
            at: at(0),
            decision: DecisionId::service(7),
            version: 3,
            change: ChangeKind::Decided,
        };
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            serde_json::json!({
                "subject": "decision",
                "seq": 41,
                "at": "2026-12-16T12:00:00Z",
                "decision": "D-7",
                "version": 3,
                "change": "decided"
            })
        );
        assert_eq!(change.seq(), 41);
        let inbox = ChangeEvent::Inbox {
            seq: 42,
            at: at(1),
            draft: DraftId::parse("i1").unwrap(),
        };
        assert_eq!(serde_json::to_value(&inbox).unwrap()["subject"], "inbox");
        assert_eq!(inbox.seq(), 42);
        let question = ChangeEvent::Question {
            seq: 43,
            at: at(2),
            question: QuestionId::numbered(3),
            version: 2,
        };
        assert_eq!(
            serde_json::to_value(&question).unwrap(),
            serde_json::json!({
                "subject": "question",
                "seq": 43,
                "at": "2026-12-16T12:02:00Z",
                "question": "Q-3",
                "version": 2
            })
        );
        assert_eq!(question.seq(), 43);
        let roadmap = ChangeEvent::Roadmap {
            seq: 44,
            at: at(3),
            epic: None,
        };
        assert_eq!(
            serde_json::to_value(&roadmap).unwrap(),
            serde_json::json!({
                "subject": "roadmap",
                "seq": 44,
                "at": "2026-12-16T12:03:00Z"
            })
        );
        assert_eq!(roadmap.seq(), 44);
        // A change to one epic names it. One written before the field
        // existed reads as a change that names none.
        let one = ChangeEvent::Roadmap {
            seq: 45,
            at: at(3),
            epic: Some(EpicId::numbered(3)),
        };
        assert_eq!(
            serde_json::to_value(&one).unwrap(),
            serde_json::json!({
                "subject": "roadmap",
                "seq": 45,
                "at": "2026-12-16T12:03:00Z",
                "epic": "R-3"
            })
        );
        assert_eq!(
            serde_json::from_str::<ChangeEvent>(
                r#"{"subject":"roadmap","seq":44,"at":"2026-12-16T12:03:00Z"}"#
            )
            .unwrap(),
            roadmap
        );
        let meeting = ChangeEvent::Meeting {
            seq: 46,
            at: at(4),
            meeting: MeetingId::numbered(4),
        };
        assert_eq!(
            serde_json::to_value(&meeting).unwrap(),
            serde_json::json!({
                "subject": "meeting",
                "seq": 46,
                "at": "2026-12-16T12:04:00Z",
                "meeting": "M-4"
            })
        );
        assert_eq!(meeting.seq(), 46);
    }

    #[test]
    fn should_turn_a_report_into_an_observation() {
        let report = PullRequestReport {
            repo: repo("dashpay/platform"),
            number: 5,
            state: PullRequestState::Merged,
            head: Some(sha('a')),
            observed_at: at(3),
        };
        assert_eq!(
            report.observed(),
            PullRequestObserved {
                state: PullRequestState::Merged,
                head: Some(sha('a')),
                observed_at: at(3),
            }
        );
    }
}
