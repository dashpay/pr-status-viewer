//! The types the UI defines for the Decisions area, which core has no
//! counterpart for. They mirror the section "Defined by the UI" of
//! `src/decisions/types.ts` field for field: change the two together.
//! Everything else the commands carry is core's own types, unchanged.
//!
//! JSON is camelCase; a Rust `Option` is `T | null`.

use chrono::{DateTime, Utc};
use decisions_client::ConnectionState;
use decisions_core::Action;
use decisions_core::api::{ChangeEvent, ListEventsQuery};
use decisions_core::expectation::About;
use decisions_core::ids::{DecisionId, Login, Repo, ThreadId};
use decisions_core::link::PullRequestState;
use decisions_core::meeting::MeetingSource;
use serde::{Deserialize, Serialize};

/// The Tauri event the backend emits on every change, with a
/// [`DecisionsChange`] payload. Must match `TAURI_EVENT` in
/// `src/decisions/api.ts`.
pub const EVENT_DECISIONS_CHANGED: &str = "decisions-changed";

/// How the app reaches the team's decisions service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionsConnection {
    /// The service's address, or `None` when it is not set up.
    pub address: Option<String>,
    pub state: ConnectionState,
    /// Who the service knows the device as, when connected.
    pub login: Option<Login>,
    /// For every state but connected: one plain sentence saying what is
    /// wrong and what to do.
    pub message: Option<String>,
}

/// The payload of `decisions-changed`: a change in one of the registers, as
/// core's `ChangeEvent`, or a change of the connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum DecisionsChange {
    /// Something changed in the team's service or in the register on this
    /// computer. It says which decision or draft, never what it holds.
    Register(ChangeEvent),
    /// Reaching the service now goes differently.
    Connection {
        /// Always `connection`.
        subject: ConnectionSubject,
        connection: DecisionsConnection,
    },
}

impl DecisionsChange {
    pub fn connection(connection: DecisionsConnection) -> Self {
        DecisionsChange::Connection {
            subject: ConnectionSubject::Connection,
            connection,
        }
    }
}

/// The `subject` of a connection change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionSubject {
    Connection,
}

/// The switch "This computer carries out decisions" and its three
/// settings, as Settings shows them. The grader's provider and its two
/// models are in the config file only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerSettings {
    pub enabled: bool,
    pub max_starts_per_day: u32,
    pub grade_new_decisions: bool,
    /// "Group the roadmap on this computer". Does nothing while `enabled`
    /// is off.
    pub group_roadmap: bool,
    /// "Draft from meetings on this computer". Does nothing while
    /// `enabled` is off.
    pub draft_meetings: bool,
    /// "Answer “What's left?” on this computer". Does nothing while
    /// `enabled` is off.
    pub answer_whats_left: bool,
    /// "Run QA on this computer". Does nothing while `enabled` is off.
    pub run_qa: bool,
}

/// [`RunnerSettings`] as the UI sends it. The cap is read as any number so
/// that one out of range, or not whole, is answered with `invalid_input`
/// and its own sentence.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerSettingsInput {
    pub enabled: bool,
    pub max_starts_per_day: f64,
    pub grade_new_decisions: bool,
    /// Off when a caller written before this setting leaves it out.
    #[serde(default)]
    pub group_roadmap: bool,
    /// Off when a caller written before this setting leaves it out.
    #[serde(default)]
    pub draft_meetings: bool,
    /// Off when a caller written before this setting leaves it out.
    #[serde(default)]
    pub answer_whats_left: bool,
    /// Off when a caller written before this setting leaves it out.
    #[serde(default)]
    pub run_qa: bool,
}

/// Core's `Action`, with why the runner on this computer is holding it
/// back, when it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionView {
    pub action: Action,
    /// One sentence while a confirmed start waits: for a free pull request
    /// slot, or for tomorrow's allowance. `None` otherwise.
    pub queued_reason: Option<String>,
}

/// The answer of `decisions_actions` and `decisions_confirm_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionActionsResponse {
    pub actions: Vec<ActionView>,
}

/// The body of `decisions_ask_follow_up`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUpRequest {
    pub text: String,
}

/// The body of `decisions_prepare_question`: a question the person wants
/// put to a teammate as a decision, prepared by a thread, in place of the
/// plain question.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareQuestionRequest {
    /// The question, as the person typed it.
    pub question: String,
    /// What whoever is asked needs to know. May be empty.
    #[serde(default)]
    pub context: String,
    /// The person asked, who becomes the decision's decider. A team is
    /// not offered here.
    pub asked_of: Login,
    /// The repository the thread reads, in its T3 Code project here.
    pub project: Repo,
    /// What waits on the answer.
    #[serde(default)]
    pub blocks: Vec<About>,
}

/// The answer of `decisions_prepare_question`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareQuestionResponse {
    /// The thread that prepares the decision.
    pub thread: ThreadId,
}

/// The body of `decisions_move_to_team`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToTeamRequest {
    pub expected_version: u64,
}

/// The query of `decisions_events`: core's, plus the `area` filter the UI
/// defines, which is applied here after the registers answered.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsQuery {
    #[serde(flatten)]
    pub query: ListEventsQuery,
    #[serde(default)]
    pub area: Option<String>,
}

/// The answer of `decisions_goals`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalsView {
    pub goals: Vec<Goal>,
    /// The three open decisions that free the most, most first.
    pub top_decisions: Vec<DecisionId>,
}

/// A roadmap epic or a milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalKind {
    Epic,
    Milestone,
}

/// A roadmap epic or a milestone, and what stands in its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    /// `epic:owner/name#N` or `milestone:owner/name:title`.
    pub id: String,
    pub kind: GoalKind,
    pub title: String,
    pub url: String,
    pub repo: Repo,
    pub pull_requests: Vec<GoalPullRequest>,
    /// Open decisions in its way, in the order of Needs me.
    pub decisions: Vec<DecisionId>,
    /// The viewer's next step towards it, as one sentence, or `None`.
    pub next_step: Option<String>,
    /// True when the viewer is the decider of one of its decisions or the
    /// author of one of its pull requests.
    pub yours: bool,
}

/// A pull request of a goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalPullRequest {
    pub repo: Repo,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PullRequestState,
}

/// The body of `decisions_bring_in_meeting`: a meeting's text the person
/// pasted, kept on this computer until a thread has drafted it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BringInMeetingRequest {
    /// What the meeting was, as one line.
    pub title: String,
    /// When it took place.
    pub held_at: DateTime<Utc>,
    /// The transcript or notes, as pasted.
    pub text: String,
}

/// Where a meeting on this computer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingQueueState {
    /// Waiting for a thread to draft it.
    Waiting,
    /// A thread is drafting it, or its drafts are being handed in.
    Drafting,
    /// Drafting failed. Its text is already deleted.
    Failed,
}

/// A meeting on this computer: waiting to be drafted, being drafted, or
/// whose drafting failed. Never its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingQueueEntry {
    /// This computer's own id for it, such as `mq_3f2a`.
    pub id: String,
    pub title: String,
    pub held_at: DateTime<Utc>,
    pub source: MeetingSource,
    /// How long the text kept here is, in characters. 0 once deleted.
    pub chars: usize,
    pub arrived_at: DateTime<Utc>,
    pub state: MeetingQueueState,
    /// True for a meeting read from Google Meet that waits for the person
    /// to press "Draft it": text they did not choose reaches no thread
    /// before they say so.
    pub needs_approval: bool,
    /// One sentence: why it waits, or why drafting failed.
    pub reason: Option<String>,
    /// When it is deleted from this computer at the latest.
    pub forget_at: DateTime<Utc>,
}

/// The answer of `decisions_meeting_queue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingQueue {
    pub entries: Vec<MeetingQueueEntry>,
}

/// Where the sign-in to Google stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GoogleMeetState {
    /// The team's service hands out no Google client, and the config
    /// names none: the sign-in is not offered.
    NotAvailable,
    SignedOut,
    SignedIn,
    /// Signed in, but Google or the keychain cannot be used just now.
    Unavailable,
}

/// Which meetings are read from Google Meet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReadingSettings {
    /// Every meeting the person organizes.
    pub organized: bool,
    /// Chosen recurring meetings, by meeting code (`abc-mnop-xyz`). The
    /// form also takes a Meet link and sends its code.
    #[serde(default)]
    pub series: Vec<String>,
}

/// What Settings shows of Google Meet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleMeetStatus {
    pub state: GoogleMeetState,
    /// The address signed in as, when Google said.
    pub email: Option<String>,
    /// Gemini's notes can be read: the Drive permission was granted.
    pub notes: bool,
    pub reading: GoogleReadingSettings,
    /// When meetings were last read from Google.
    pub last_read_at: Option<DateTime<Utc>>,
    /// One plain sentence for `notAvailable` and `unavailable`.
    pub message: Option<String>,
    /// A Google sign-in is kept on this computer. True while signed in,
    /// and also while it cannot be used because there is no OAuth client
    /// (`notAvailable`): Settings then still offers "Sign out of Google".
    pub sign_in_kept: bool,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn should_write_a_connection_change_as_the_ui_reads_it() {
        let change = DecisionsChange::connection(DecisionsConnection {
            address: Some("https://decisions.example.org".into()),
            state: ConnectionState::SignedOut,
            login: None,
            message: Some("Sign in.".into()),
        });
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            json!({
                "subject": "connection",
                "connection": {
                    "address": "https://decisions.example.org",
                    "state": "signedOut",
                    "login": null,
                    "message": "Sign in."
                }
            })
        );
        for (state, written) in [
            (ConnectionState::Connected, "connected"),
            (ConnectionState::Unreachable, "unreachable"),
            (ConnectionState::NotSetUp, "notSetUp"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), json!(written));
        }
    }

    #[test]
    fn should_write_a_register_change_exactly_as_core_does() {
        let event: ChangeEvent = serde_json::from_value(json!({
            "subject": "decision",
            "seq": 41,
            "at": "2026-12-16T12:00:00Z",
            "decision": "D-7",
            "version": 3,
            "change": "decided"
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(DecisionsChange::Register(event.clone())).unwrap(),
            serde_json::to_value(&event).unwrap()
        );
    }

    #[test]
    fn should_read_the_events_query_with_and_without_an_area() {
        let with: EventsQuery = serde_json::from_value(json!({
            "kind": "decided",
            "project": "dashpay/platform",
            "limit": 20,
            "area": "sdk"
        }))
        .unwrap();
        assert_eq!(with.area.as_deref(), Some("sdk"));
        assert_eq!(with.query.limit, Some(20));
        assert_eq!(
            with.query.project.as_ref().map(Repo::as_str),
            Some("dashpay/platform")
        );
        let without: EventsQuery = serde_json::from_value(json!({"decision": "L-3"})).unwrap();
        assert_eq!(without.area, None);
        assert_eq!(
            without.query.decision.as_ref().map(DecisionId::as_str),
            Some("L-3")
        );
        assert_eq!(
            serde_json::from_value::<EventsQuery>(json!({})).unwrap(),
            EventsQuery::default()
        );
    }

    #[test]
    fn should_write_the_meeting_queue_and_google_status_as_the_ui_reads_them() {
        let at = "2026-12-18T09:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let request: BringInMeetingRequest = serde_json::from_value(json!({
            "title": "Platform standup",
            "heldAt": "2026-12-18T09:00:00Z",
            "text": "Ana: Morning."
        }))
        .unwrap();
        assert_eq!(request.held_at, at);
        let queue = MeetingQueue {
            entries: vec![MeetingQueueEntry {
                id: "mq_3f2a".into(),
                title: "Platform standup".into(),
                held_at: at,
                source: MeetingSource::TranscriptAndNotes,
                chars: 13,
                arrived_at: at,
                state: MeetingQueueState::Waiting,
                needs_approval: true,
                reason: Some("Today's limit of 5 started threads is reached.".into()),
                forget_at: at,
            }],
        };
        assert_eq!(
            serde_json::to_value(&queue).unwrap(),
            json!({"entries": [{
                "id": "mq_3f2a",
                "title": "Platform standup",
                "heldAt": "2026-12-18T09:00:00Z",
                "source": "transcriptAndNotes",
                "chars": 13,
                "arrivedAt": "2026-12-18T09:00:00Z",
                "state": "waiting",
                "needsApproval": true,
                "reason": "Today's limit of 5 started threads is reached.",
                "forgetAt": "2026-12-18T09:00:00Z"
            }]})
        );
        let status = GoogleMeetStatus {
            state: GoogleMeetState::NotAvailable,
            email: None,
            notes: false,
            reading: GoogleReadingSettings {
                organized: true,
                series: vec!["abc-mnop-xyz".into()],
            },
            last_read_at: None,
            message: Some("Google Meet is not set up for the team yet.".into()),
            sign_in_kept: true,
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({
                "state": "notAvailable",
                "email": null,
                "notes": false,
                "reading": {"organized": true, "series": ["abc-mnop-xyz"]},
                "lastReadAt": null,
                "message": "Google Meet is not set up for the team yet.",
                "signInKept": true
            })
        );
        let reading: GoogleReadingSettings =
            serde_json::from_value(json!({"organized": false})).unwrap();
        assert!(reading.series.is_empty());
    }

    #[test]
    fn should_read_a_question_to_prepare_as_the_ui_sends_it() {
        let request: PrepareQuestionRequest = serde_json::from_value(json!({
            "question": "Are we using ML-DSA-44 for voting keys?",
            "context": "",
            "askedOf": "petra",
            "project": "dashpay/platform",
            "blocks": [{"kind": "pullRequest", "repo": "dashpay/platform", "number": 6101}]
        }))
        .unwrap();
        assert_eq!(request.asked_of.as_str(), "petra");
        assert_eq!(request.project.as_str(), "dashpay/platform");
        assert_eq!(request.blocks.len(), 1);
        // The project is needed: there is no thread without one.
        assert!(
            serde_json::from_value::<PrepareQuestionRequest>(json!({
                "question": "Which host?", "askedOf": "petra", "project": null
            }))
            .is_err()
        );
        assert_eq!(
            serde_json::to_value(PrepareQuestionResponse {
                thread: ThreadId::parse("thr_1").unwrap()
            })
            .unwrap(),
            json!({"thread": "thr_1"})
        );
    }

    #[test]
    fn should_write_the_ui_defined_answers_in_camel_case() {
        let settings = RunnerSettings {
            enabled: false,
            max_starts_per_day: 5,
            grade_new_decisions: true,
            group_roadmap: false,
            draft_meetings: true,
            answer_whats_left: false,
            run_qa: true,
        };
        assert_eq!(
            serde_json::to_value(settings).unwrap(),
            json!({
                "enabled": false,
                "maxStartsPerDay": 5,
                "gradeNewDecisions": true,
                "groupRoadmap": false,
                "draftMeetings": true,
                "answerWhatsLeft": false,
                "runQa": true
            })
        );
        // Sent without the newer settings, they are off.
        let input: RunnerSettingsInput = serde_json::from_value(
            json!({"enabled": true, "maxStartsPerDay": 5, "gradeNewDecisions": true}),
        )
        .unwrap();
        assert!(!input.group_roadmap);
        assert!(!input.draft_meetings);
        assert!(!input.answer_whats_left);
        assert!(!input.run_qa);
        let goals = GoalsView {
            goals: vec![Goal {
                id: "milestone:dashpay/platform:v5.1.0".into(),
                kind: GoalKind::Milestone,
                title: "v5.1.0".into(),
                url: "https://github.com/dashpay/platform/milestones".into(),
                repo: Repo::parse("dashpay/platform").unwrap(),
                pull_requests: vec![GoalPullRequest {
                    repo: Repo::parse("dashpay/platform").unwrap(),
                    number: 7,
                    title: "fix".into(),
                    url: "https://github.com/dashpay/platform/pull/7".into(),
                    state: PullRequestState::Open,
                }],
                decisions: vec![DecisionId::service(12)],
                next_step: None,
                yours: true,
            }],
            top_decisions: vec![DecisionId::service(12)],
        };
        let written = serde_json::to_value(&goals).unwrap();
        assert_eq!(written["topDecisions"], json!(["D-12"]));
        assert_eq!(written["goals"][0]["kind"], "milestone");
        assert_eq!(written["goals"][0]["nextStep"], json!(null));
        assert_eq!(written["goals"][0]["pullRequests"][0]["state"], "open");
    }
}
