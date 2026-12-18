//! The types the UI defines for the Decisions area, which core has no
//! counterpart for. They mirror the section "Defined by the UI" of
//! `src/decisions/types.ts` field for field: change the two together.
//! Everything else the commands carry is core's own types, unchanged.
//!
//! JSON is camelCase; a Rust `Option` is `T | null`.

use decisions_client::ConnectionState;
use decisions_core::Action;
use decisions_core::api::{ChangeEvent, ListEventsQuery};
use decisions_core::expectation::About;
use decisions_core::ids::{DecisionId, Login, Repo, ThreadId};
use decisions_core::link::PullRequestState;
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
        };
        assert_eq!(
            serde_json::to_value(settings).unwrap(),
            json!({
                "enabled": false,
                "maxStartsPerDay": 5,
                "gradeNewDecisions": true,
                "groupRoadmap": false
            })
        );
        // Sent without the newer setting, it is off.
        let input: RunnerSettingsInput = serde_json::from_value(
            json!({"enabled": true, "maxStartsPerDay": 5, "gradeNewDecisions": true}),
        )
        .unwrap();
        assert!(!input.group_roadmap);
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
