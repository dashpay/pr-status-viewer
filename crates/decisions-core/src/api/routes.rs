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
/// Cancel the grading that waits for a computer (POST).
pub const DECISION_GRADING_CANCEL: &str = "/api/v1/decisions/{decision}/grading/cancel";
/// What an answer would run, without recording it (POST).
pub const DECISION_PLAN: &str = "/api/v1/decisions/{decision}/plan";
/// Record the decider's answer (POST).
pub const DECISION_OUTCOME: &str = "/api/v1/decisions/{decision}/outcome";
/// Make one step of deciding with colleagues (POST).
pub const DECISION_TOGETHER: &str = "/api/v1/decisions/{decision}/together";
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
/// Change who can read the decision (POST).
pub const DECISION_TYPE: &str = "/api/v1/decisions/{decision}/type";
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

/// All expectations: file one (POST), list them (GET).
pub const EXPECTATIONS: &str = "/api/v1/expectations";
/// One expectation: read it (GET).
pub const EXPECTATION: &str = "/api/v1/expectations/{expectation}";
/// Make a move on an expectation: agree, decline, ask, counter and the
/// rest (POST).
pub const EXPECTATION_MOVES: &str = "/api/v1/expectations/{expectation}/moves";
/// Why an expectation is late or was not met (GET).
pub const EXPECTATION_TRACE: &str = "/api/v1/expectations/{expectation}/trace";
/// The teams an expectation can be of (GET).
pub const TEAMS: &str = "/api/v1/teams";
/// One team: create or replace it (PUT), remove it (DELETE).
pub const TEAM: &str = "/api/v1/teams/{team}";

/// All questions: ask one (POST), list them (GET).
pub const QUESTIONS: &str = "/api/v1/questions";
/// One question: read it (GET).
pub const QUESTION: &str = "/api/v1/questions/{question}";
/// Make a move on a question: answer, ask back, clarify, add context or
/// withdraw (POST).
pub const QUESTION_MOVES: &str = "/api/v1/questions/{question}/moves";
/// Take a question's answer to tell its threads (POST).
pub const QUESTION_NOTICE_CLAIM: &str = "/api/v1/questions/{question}/notice/claim";
/// Give that answer back after sending failed (POST).
pub const QUESTION_NOTICE_RELEASE: &str = "/api/v1/questions/{question}/notice/release";

/// The roadmap: every category with its epics (GET).
pub const ROADMAP: &str = "/api/v1/roadmap";
/// All epics: make one by hand (POST).
pub const EPICS: &str = "/api/v1/epics";
/// One epic: read it (GET), change its fields (PATCH).
pub const EPIC: &str = "/api/v1/epics/{epic}";
/// An epic's items: join one (POST).
pub const EPIC_ITEMS: &str = "/api/v1/epics/{epic}/items";
/// Take an item out of an epic (POST).
pub const EPIC_ITEMS_REMOVE: &str = "/api/v1/epics/{epic}/items/remove";
/// Report what an app saw of the epic issues on GitHub (POST).
pub const EPICS_OBSERVED: &str = "/api/v1/epics/observed";
/// Report what an app saw on GitHub of the issues and pull requests that
/// belong to epics (POST).
pub const EPIC_ITEMS_OBSERVED: &str = "/api/v1/epics/observed/items";
/// One category of the roadmap: create or replace it (PUT), remove it
/// (DELETE).
pub const CATEGORY: &str = "/api/v1/categories/{category}";
/// Ask to run the automatic grouping of the roadmap on the calling
/// computer (POST).
pub const ROADMAP_GROUPING_CLAIM: &str = "/api/v1/roadmap/grouping/claim";
/// Hand in the report a grouping run's thread returned (POST).
pub const ROADMAP_GROUPING_COMPLETE: &str = "/api/v1/roadmap/grouping/{run}/complete";
/// Report that a grouping run failed (POST).
pub const ROADMAP_GROUPING_FAIL: &str = "/api/v1/roadmap/grouping/{run}/fail";

/// Runs of roadmap jobs, such as "What's left?": ask for one (POST), list
/// them (GET).
pub const ROADMAP_RUNS: &str = "/api/v1/roadmap/runs";
/// One run: read it (GET).
pub const ROADMAP_RUN: &str = "/api/v1/roadmap/runs/{run}";
/// Take a run that waits, for the calling computer (POST).
pub const ROADMAP_RUN_CLAIM: &str = "/api/v1/roadmap/runs/{run}/claim";
/// Hand in the report a run's thread returned (POST).
pub const ROADMAP_RUN_COMPLETE: &str = "/api/v1/roadmap/runs/{run}/complete";
/// Report that a run failed (POST).
pub const ROADMAP_RUN_FAIL: &str = "/api/v1/roadmap/runs/{run}/fail";
/// Stop a run that waits or runs (POST).
pub const ROADMAP_RUN_STOP: &str = "/api/v1/roadmap/runs/{run}/stop";
/// What QA has shown of the epics of one scope (GET).
pub const ROADMAP_QA: &str = "/api/v1/roadmap/qa";

/// The feed: the team's open and recently closed decisions, questions and
/// expectations, for other tools (GET).
pub const FEED: &str = "/api/v1/feed";
/// The caller's meetings: hand one in with its drafts (POST), list them
/// (GET).
pub const MEETINGS: &str = "/api/v1/meetings";
/// One of the caller's meetings: read it (GET).
pub const MEETING: &str = "/api/v1/meetings/{meeting}";
/// One draft of a meeting: replace what it proposes (PUT).
pub const MEETING_DRAFT: &str = "/api/v1/meetings/{meeting}/drafts/{draft}";
/// Confirm a draft: file the record it proposes (POST).
pub const MEETING_DRAFT_CONFIRM: &str = "/api/v1/meetings/{meeting}/drafts/{draft}/confirm";
/// Throw a draft away (POST).
pub const MEETING_DRAFT_DISCARD: &str = "/api/v1/meetings/{meeting}/drafts/{draft}/discard";

/// The caller's own Slack nudges: read the settings and what was last
/// sent (GET), change the settings (PUT).
pub const MY_NUDGES: &str = "/api/v1/me/nudges";

/// The team's Google OAuth client, for a person's own app to sign them in
/// to Google with (GET).
pub const GOOGLE_CLIENT: &str = "/api/v1/google-client";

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
