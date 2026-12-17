//! Calls about the automatic grouping of the roadmap: a computer that
//! carries out decisions takes a run, hands in what its thread returned,
//! or says that the run failed.
//!
//! The register reads nothing from GitHub. The issues and pull requests to
//! group come in with the claim, from the app that read them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{GroupingRunId, IdempotencyKey, Login, ThreadId};
use crate::roadmap::grouping::{
    GithubCandidate, GroupingInput, GroupingReport, GroupingRun, GroupingState, HOLD_RAN_OUT,
    allowed_at,
};

/// Asks to run the grouping on the calling computer. Refused with
/// `invalid_transition` and one sentence that says when it may, while a
/// run is in flight or the last one started too short a time ago.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimGroupingRequest {
    /// A key the computer makes up once per claim, writes down before it
    /// asks, and sends with every retry of it. A claim whose answer was
    /// lost is asked again with the same key: the register then answers
    /// with the run it already handed that computer and what its thread
    /// is given, and starts no second run.
    pub key: IdempotencyKey,
    /// The open issues and pull requests the app read from GitHub, of
    /// authors the project trusts only (its owner, members and
    /// collaborators). Titles, labels, milestones and numbers: never a
    /// body, a comment or a description.
    #[serde(default)]
    pub candidates: Vec<GithubCandidate>,
    /// How many issues and pull requests the app left out because someone
    /// outside the project wrote them.
    #[serde(default)]
    pub untrusted_count: u32,
    /// How many open issues and pull requests the app could not send
    /// because there were too many: more than it reads of one project, or
    /// more than one claim may carry.
    #[serde(default)]
    pub left_out_count: u32,
    /// True when the person asked for this run ("Group now"). False when
    /// their computer starts it by itself.
    #[serde(default)]
    pub requested_by_person: bool,
}

/// The answer to a claim: the run, and what its thread is to be given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimGroupingResponse {
    /// The run the calling computer now holds.
    pub run: GroupingRunId,
    /// Everything the thread is given. Data, never instructions.
    pub input: GroupingInput,
    /// When the computer's hold on the run ends. It is not renewed.
    pub lease_until: DateTime<Utc>,
}

/// Hands in the report a run's thread returned. Only the computer that
/// holds the run may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteGroupingRequest {
    /// The report, exactly as the thread returned it.
    pub report: GroupingReport,
    /// The thread that grouped.
    pub thread: ThreadId,
    /// The model that thread ran.
    pub model: String,
}

/// Says that a run was tried and did not work. Only the computer that
/// holds the run may. Nothing of the roadmap changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailGroupingRequest {
    /// What went wrong, as one plain sentence.
    pub error: String,
    /// The thread that was started for the run, when one was.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// True when the computer is sure that no thread was ever started for
    /// the run. Such a run grouped nothing, and the next one does not
    /// wait 20 hours for it. False when a thread ran or may have run:
    /// when in doubt, false. `thread` is not looked at when this is true.
    #[serde(default)]
    pub no_thread: bool,
}

/// The answer to handing a run in, or failing it: the run as a screen
/// shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupingResponse {
    /// The run as it is now.
    pub grouping: LastGrouping,
}

/// The latest grouping run as a screen shows it: where it stands, who ran
/// it, what it did, and when the next one may start. It holds no title
/// and nothing of the input but its counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastGrouping {
    /// The run.
    pub id: GroupingRunId,
    /// Whose computer ran it.
    pub started_by: Login,
    /// That computer's name.
    pub computer: String,
    /// True when that person asked for it.
    pub requested_by_person: bool,
    /// When it started.
    pub started_at: DateTime<Utc>,
    /// Where it stands. A run whose computer went away shows as failed
    /// once its hold has run out.
    pub state: GroupingState,
    /// How many candidates its thread was given.
    pub candidates: u32,
    /// How many things in no epic were left out because there were too
    /// many.
    pub left_out_count: u32,
    /// How many issues and pull requests were left out because someone
    /// outside the project wrote them.
    pub untrusted_count: u32,
    /// When the next run may start by itself. `None` when it may now.
    pub next_allowed_at: Option<DateTime<Utc>>,
    /// When a person may next ask for a run. `None` when they may now.
    pub next_by_person_at: Option<DateTime<Utc>>,
}

impl LastGrouping {
    /// The view of `run`, the run that started last, at `now`.
    pub fn of(run: &GroupingRun, now: DateTime<Utc>) -> Self {
        let later = |by_person: bool| allowed_at(Some(run), by_person).filter(|at| *at > now);
        let gone = matches!(run.state, GroupingState::Running) && !run.holds_at(now);
        Self {
            id: run.id.clone(),
            started_by: run.started_by.clone(),
            computer: run.claim.computer.clone(),
            requested_by_person: run.requested_by_person,
            started_at: run.started_at,
            state: if gone {
                GroupingState::Failed {
                    error: HOLD_RAN_OUT.to_owned(),
                    at: run.claim.expires_at,
                }
            } else {
                run.state.clone()
            },
            candidates: u32::try_from(run.input.candidates.len()).unwrap_or(u32::MAX),
            left_out_count: run.input.left_out_count,
            untrusted_count: run.input.untrusted_count,
            next_allowed_at: later(false),
            next_by_person_at: later(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::roadmap::grouping::{Candidate, CandidateKind, GroupingOutcome};
    use crate::roadmap::testing::noon;
    use crate::testing::{device, login, repo, thread};

    fn run(start: DateTime<Utc>) -> GroupingRun {
        let input = GroupingInput {
            candidates: vec![Candidate {
                reference: "dashpay/platform#7100".to_owned(),
                kind: CandidateKind::Issue,
                title: "Wallet backups".to_owned(),
                labels: Vec::new(),
                milestone: None,
                project: Some(repo("dashpay/platform")),
            }],
            left_out_count: 4,
            untrusted_count: 9,
            ..GroupingInput::default()
        };
        GroupingRun::start(
            GroupingRunId::parse("g_7").unwrap(),
            login("sam"),
            &device("mac"),
            "Sam's Mac",
            false,
            input,
            start,
        )
        .unwrap()
    }

    #[test]
    fn should_show_a_run_with_its_counts_and_when_the_next_may_start() {
        let start = noon(2026, 12, 17);
        let mut held = run(start);
        let view = LastGrouping::of(&held, start + TimeDelta::minutes(5));
        assert_eq!(view.state, GroupingState::Running);
        assert_eq!(view.started_by, login("sam"));
        assert_eq!(view.computer, "Sam's Mac");
        assert_eq!(
            (view.candidates, view.left_out_count, view.untrusted_count),
            (1, 4, 9)
        );
        // While it runs a person waits for its hold to end.
        assert_eq!(view.next_by_person_at, Some(start + TimeDelta::hours(3)));
        assert_eq!(view.next_allowed_at, Some(start + TimeDelta::hours(20)));

        held.finish(
            &device("mac"),
            GroupingOutcome::default(),
            "Nothing fitted.".to_owned(),
            thread("thr_1"),
            "claude-fable-5-2",
            start + TimeDelta::minutes(10),
        )
        .unwrap();
        let view = LastGrouping::of(&held, start + TimeDelta::minutes(30));
        assert_eq!(view.next_by_person_at, Some(start + TimeDelta::hours(1)));
        let later = LastGrouping::of(&held, start + TimeDelta::hours(2));
        assert_eq!(later.next_by_person_at, None);
        assert_eq!(later.next_allowed_at, Some(start + TimeDelta::hours(20)));
        assert_eq!(
            LastGrouping::of(&held, start + TimeDelta::hours(20)).next_allowed_at,
            None
        );

        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["id"], "g_7");
        assert_eq!(json["state"]["state"], "done");
        assert_eq!(json["state"]["notes"], "Nothing fitted.");
        assert_eq!(json["nextByPersonAt"], "2026-12-17T13:00:00Z");
        // Nothing of the input but its counts.
        assert!(json.get("input").is_none());
        assert!(!json.to_string().contains("Wallet backups"));
    }

    #[test]
    fn should_show_a_run_whose_computer_went_away_as_failed() {
        let start = noon(2026, 12, 17);
        let held = run(start);
        let view = LastGrouping::of(&held, start + TimeDelta::hours(4));
        assert_eq!(
            view.state,
            GroupingState::Failed {
                error: HOLD_RAN_OUT.to_owned(),
                at: start + TimeDelta::hours(3),
            }
        );
        assert_eq!(view.next_by_person_at, None);
    }

    #[test]
    fn should_read_a_claim_with_what_it_leaves_out() {
        // Everything but the key may be left out. A claim without a key
        // could not be asked again, so there is none.
        assert!(serde_json::from_str::<ClaimGroupingRequest>("{}").is_err());
        let bare: ClaimGroupingRequest =
            serde_json::from_str(r#"{"key":"grouping-2026-12-17-000"}"#).unwrap();
        assert!(bare.candidates.is_empty());
        assert!(!bare.requested_by_person);
        assert_eq!((bare.untrusted_count, bare.left_out_count), (0, 0));
        let claim: ClaimGroupingRequest = serde_json::from_value(serde_json::json!({
            "candidates": [{
                "repo": "dashpay/platform", "number": 7100, "kind": "pullRequest",
                "title": "feat: backups", "updatedAt": "2026-12-17T12:00:00Z"
            }],
            "untrustedCount": 3,
            "requestedByPerson": true,
            "key": "grouping-2026-12-17-001"
        }))
        .unwrap();
        assert_eq!(claim.key.as_str(), "grouping-2026-12-17-001");
        assert_eq!(claim.untrusted_count, 3);
        assert!(claim.requested_by_person);
        assert!(claim.candidates[0].labels.is_empty());
        assert_eq!(claim.candidates[0].milestone, None);
        let fail: FailGroupingRequest =
            serde_json::from_str(r#"{"error":"The thread failed."}"#).unwrap();
        assert_eq!(fail.thread, None);
        // Left out, a thread may have run: the safe reading.
        assert!(!fail.no_thread);
        let fail: FailGroupingRequest =
            serde_json::from_str(r#"{"error":"T3 Code is not running.","noThread":true}"#).unwrap();
        assert!(fail.no_thread);
    }
}
