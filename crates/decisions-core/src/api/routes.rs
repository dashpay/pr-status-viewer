//! The path of every call, as a template. A name in braces is one path
//! segment that the caller fills in with an id (see
//! [`crate::port::fill`]). The templates are in the form axum's router
//! takes.

/// The prefix of every path. A change that breaks callers gets a new one.
pub const PREFIX: &str = "/api/v1";

/// All decisions: file one (POST), list them (GET).
pub const DECISIONS: &str = "/api/v1/decisions";
/// Search before filing (GET).
pub const DECISIONS_FIND: &str = "/api/v1/decisions/find";
/// One decision: read it (GET), change its fields (PATCH).
pub const DECISION: &str = "/api/v1/decisions/{decision}";
/// A decision's options: add one (POST).
pub const DECISION_OPTIONS: &str = "/api/v1/decisions/{decision}/options";
/// One option: replace it (PUT), remove it (DELETE).
pub const DECISION_OPTION: &str = "/api/v1/decisions/{decision}/options/{option}";
/// A decision's links: add one (POST).
pub const DECISION_LINKS: &str = "/api/v1/decisions/{decision}/links";
/// One link: remove it (DELETE).
pub const DECISION_LINK: &str = "/api/v1/decisions/{decision}/links/{link}";
/// Submit a grading (POST).
pub const DECISION_GRADING: &str = "/api/v1/decisions/{decision}/grading";
/// Ask for the decision to be graded again (POST).
pub const DECISION_REGRADE: &str = "/api/v1/decisions/{decision}/regrade";
/// What an answer would run, without recording it (POST).
pub const DECISION_PLAN: &str = "/api/v1/decisions/{decision}/plan";
/// Record the decider's answer (POST).
pub const DECISION_OUTCOME: &str = "/api/v1/decisions/{decision}/outcome";
/// The actions a decision's answer planned (GET).
pub const DECISION_ACTIONS: &str = "/api/v1/decisions/{decision}/actions";
/// The decider's "confirm once": let the planned actions run (POST).
pub const DECISION_ACTIONS_CONFIRM: &str = "/api/v1/decisions/{decision}/actions/confirm";
/// Put the decision aside (POST).
pub const DECISION_DEFER: &str = "/api/v1/decisions/{decision}/defer";
/// Bring a deferred decision back (POST).
pub const DECISION_RESUME: &str = "/api/v1/decisions/{decision}/resume";
/// Withdraw the decision (POST).
pub const DECISION_WITHDRAW: &str = "/api/v1/decisions/{decision}/withdraw";
/// Say another decision took its place (POST).
pub const DECISION_REPLACE: &str = "/api/v1/decisions/{decision}/replace";
/// Comment on a decision (POST).
pub const DECISION_COMMENTS: &str = "/api/v1/decisions/{decision}/comments";
/// Mark it "not a decision" (POST).
pub const DECISION_NOT_A_DECISION: &str = "/api/v1/decisions/{decision}/not-a-decision";

/// The actions the caller's computers may run (GET).
pub const ACTIONS: &str = "/api/v1/actions";
/// Take an action, or renew the hold on it (POST).
pub const ACTION_CLAIM: &str = "/api/v1/actions/{action}/claim";
/// Report that an action ran (POST).
pub const ACTION_COMPLETE: &str = "/api/v1/actions/{action}/complete";
/// Report that an action failed (POST).
pub const ACTION_FAIL: &str = "/api/v1/actions/{action}/fail";

/// The grading jobs the caller's computers may run (GET).
pub const JOBS: &str = "/api/v1/jobs";
/// Take a grading job, or renew the hold on it (POST).
pub const JOB_CLAIM: &str = "/api/v1/jobs/{job}/claim";
/// Hand in the grading a job produced (POST).
pub const JOB_COMPLETE: &str = "/api/v1/jobs/{job}/complete";
/// Report that a grading job failed (POST).
pub const JOB_FAIL: &str = "/api/v1/jobs/{job}/fail";

/// The inbox: file a draft (POST), list drafts (GET).
pub const INBOX: &str = "/api/v1/inbox";
/// Confirm a draft into a decision (POST).
pub const INBOX_CONFIRM: &str = "/api/v1/inbox/{draft}/confirm";
/// Dismiss a draft (POST).
pub const INBOX_DISMISS: &str = "/api/v1/inbox/{draft}/dismiss";

/// Report what an app saw of linked pull requests (POST).
pub const PULL_REQUESTS_OBSERVED: &str = "/api/v1/pull-requests/observed";

/// The team log and a decision's history (GET).
pub const EVENTS: &str = "/api/v1/events";
/// Changes as they happen, as server-sent events (GET).
pub const STREAM: &str = "/api/v1/stream";

/// Who the caller is (GET).
pub const ME: &str = "/api/v1/me";
/// The people who may sign in: list (GET), add (POST).
pub const PEOPLE: &str = "/api/v1/people";
/// One person: remove them (DELETE).
pub const PERSON: &str = "/api/v1/people/{login}";
/// Devices and their tokens: list (GET), create (POST).
pub const DEVICES: &str = "/api/v1/devices";
/// One device: revoke its token (DELETE).
pub const DEVICE: &str = "/api/v1/devices/{device}";

/// Whether the service is up (GET). The only call that needs no sign-in.
pub const HEALTH: &str = "/api/v1/health";
/// Everything, as one JSON document (GET).
pub const EXPORT: &str = "/api/v1/export";

/// The name of the server-sent event that carries a
/// [`crate::api::ChangeEvent`].
pub const STREAM_EVENT_NAME: &str = "change";
