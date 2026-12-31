//! The decisions register's shared contract: the record of one decision,
//! the rules that govern it, and the types of the API that serves it.
//!
//! Three programs build on this crate and must never disagree: the team's
//! service, the command line tool that agents file decisions with, and the
//! app. So everything they have in common is here, once.
//!
//! - [`decision`], [`link`], [`outcome`], [`filing`]: the record.
//! - [`ids`]: checked identifiers. A decision id says which store it
//!   belongs to (`D-` the team's service, `L-` a local store).
//! - [`status`]: the statuses and the one table of allowed moves.
//! - [`edit`]: every way a stored decision changes, and who may change it.
//! - [`moving`]: moving a local decision to the team's register: what
//!   goes along, what stays behind, and which ones an agent may move.
//! - [`validate`], [`limits`]: what a filing must hold, and the size limits.
//! - [`importance`]: what a decision holds up, its level, and the order of
//!   "Needs me".
//! - [`grading`]: the grader's report, the letter, which grader grades and
//!   how hard, and staleness.
//! - [`models`]: the newest model of each family, and the rule that a
//!   thread never runs an older one of a family.
//! - [`action`], [`job`], [`claim`]: what runs after an answer, grading
//!   jobs, and how a computer takes either.
//! - [`event`], [`inbox`]: the history, and drafts found by a sweeper.
//! - [`expectation`]: what one person expects of another person or team by
//!   a date, the moves between the two, and the trace of one that was not
//!   met.
//! - [`question`]: a plain question one person asks another, the moves
//!   between the two, and telling the threads that wait on the answer.
//! - [`nudge`]: Slack nudges about expectations and questions: a person's
//!   settings, which nudges are due, and their wording.
//! - [`roadmap`]: the team's epics and the categories they are in, what
//!   belongs to each epic, and what is in its way.
//! - [`feed`]: a read-only view of the team's open and recently closed
//!   decisions, questions and expectations for other tools, with whose
//!   move each is and what waits on it.
//! - [`meeting`]: what was said in a meeting, drafted by a thread into
//!   decisions, expectations and questions for one person to confirm,
//!   edit or throw away, and the strict check of what that thread returns.
//! - [`api`], [`port`]: the body of every call, the paths, the error body,
//!   and each call described as a type.
//! - [`agent`]: what a token that a tool keeps in a file may do: an
//!   agent's, and a feed token's, which reads the feed and nothing else.
//! - [`schema`]: the JSON Schemas generated from the types.
//!
//! The crate is pure: no I/O, no network, no async, and no clock. Every
//! function that needs the current time takes it as a parameter. All JSON
//! is camelCase, and times are RFC 3339 strings in UTC.

#![warn(missing_docs)]

pub mod action;
pub mod agent;
pub mod api;
pub mod claim;
pub mod decision;
pub mod edit;
pub mod event;
pub mod expectation;
pub mod feed;
pub mod filing;
pub mod grading;
pub mod ids;
pub mod importance;
pub mod inbox;
pub mod job;
pub mod limits;
pub mod link;
pub mod meeting;
pub mod models;
pub mod moving;
pub mod nudge;
pub mod outcome;
pub mod port;
pub mod question;
pub mod roadmap;
pub mod schema;
pub mod status;
pub mod together;
pub mod validate;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod wire;

pub use action::{Action, ActionKind, ActionPlan, ActionResult, ActionState, plan_actions};
pub use decision::{Actor, Decision, DecisionOption, Importance, Level, Pick, ReadAt, Visibility};
pub use edit::{FieldChange, RuleError};
pub use event::{CommentKind, Event, EventKind};
pub use expectation::{Expectation, NewExpectation, SetByAgent, Team};
pub use filing::NewDecision;
pub use grading::{
    GraderTier, Grading, GradingDepth, GradingEffort, GradingPlan, GradingReport, Letter, Scores,
};
pub use ids::{
    ActionId, CardId, CategoryName, CommitSha, DecisionId, DeviceId, DraftId, EpicId, EventId,
    ExpectationId, GroupingRunId, IdempotencyKey, JobId, LinkId, Login, MeetingDraftId, MeetingId,
    OptionId, QuestionId, Repo, RoadmapRunId, SlackUserId, StoreKind, TeamName, ThreadId,
};
pub use importance::{Frees, Register};
pub use inbox::InboxDraft;
pub use job::GradingJob;
pub use link::{Direction, Link, LinkTarget, NewLink};
pub use meeting::{Meeting, NewMeeting};
pub use outcome::{Answer, Outcome};
pub use question::{NewQuestion, Question};
pub use roadmap::{Category, Epic, NewEpic};
pub use status::{Status, StatusKind, TransitionError, check_transition};
pub use validate::{Problem, validate_filing};

/// The version of this contract: the record, the API bodies and the two
/// schemas. It goes up when a change would break a reader of the old form.
pub const SCHEMA_VERSION: u32 = 1;
