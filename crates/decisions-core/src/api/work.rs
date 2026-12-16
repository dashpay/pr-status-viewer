//! Calls for the computers that carry work out: actions and grading jobs.
//! The device that calls is known from its token, so no request names it.

use serde::{Deserialize, Serialize};

use crate::action::{Action, ActionResult};
use crate::api::DecisionView;
use crate::decision::ReadAt;
use crate::grading::{GraderInput, GradingReport};
use crate::ids::ThreadId;
use crate::job::GradingJob;

/// A list of actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionsResponse {
    /// The actions, oldest first.
    pub actions: Vec<Action>,
}

/// One action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResponse {
    /// The action as it is now.
    pub action: Action,
}

/// The decider's "confirm once": the actions the answer planned may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPlanRequest {
    /// The version of the decision the decider was looking at.
    pub expected_version: u64,
}

/// Which actions to list for the calling computer. Sent as a query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListActionsQuery {
    /// True (the default): only the actions the calling device could take
    /// right now. False: every action that is for the caller's computers,
    /// in any state.
    pub claimable: Option<bool>,
}

/// Takes an action or a grading job, or renews the caller's hold on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimRequest {
    /// How long to hold it, in seconds. The store's default when not
    /// given, and held within the store's limits either way (see
    /// [`crate::claim::lease`]).
    pub lease_seconds: Option<u32>,
}

/// Reports that an action ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteActionRequest {
    /// What came of it. It must fit the kind of action.
    pub result: ActionResult,
}

/// Reports that an action or a grading job was tried and did not work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailRequest {
    /// What went wrong, in a sentence or two. Never a token.
    pub error: String,
}

/// Which grading jobs to list for the calling computer. Sent as a query
/// string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListJobsQuery {
    /// True (the default): only the jobs the calling device should take
    /// now, most important first, and no more than it has room for (see
    /// [`crate::job::next_jobs`]). False: every job that is for the
    /// caller's computers, in any state.
    pub claimable: Option<bool>,
}

/// A list of grading jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobsResponse {
    /// The jobs, in the order to take them.
    pub jobs: Vec<GradingJob>,
}

/// One grading job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobResponse {
    /// The job as it is now.
    pub job: GradingJob,
}

/// The answer to taking a grading job: the job, and what the grader may
/// see of the decision. The computer builds the grader's brief from
/// `input` and from nothing else, so the author's pick never reaches the
/// grader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimJobResponse {
    /// The job, now held by the caller.
    pub job: GradingJob,
    /// The decision as the grader may see it.
    pub input: GraderInput,
}

/// Hands in the grading a job produced. The effort is the job's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteJobRequest {
    /// What the grader returned.
    pub report: GradingReport,
    /// The model that graded.
    pub model: String,
    /// The "read at" list the job's input gave, sent back as it was, so
    /// the grading records what was really read even if the decision's
    /// list has changed since.
    pub read_at: Vec<ReadAt>,
    /// The T3 Code thread that produced it.
    pub thread: ThreadId,
}

/// The answer to handing in a grading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteJobResponse {
    /// The job, now done.
    pub job: GradingJob,
    /// The decision with its new grading.
    pub decision: DecisionView,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::thread;

    #[test]
    fn should_read_a_claim_with_or_without_a_lease() {
        assert_eq!(
            serde_json::from_str::<ClaimRequest>("{}").unwrap(),
            ClaimRequest {
                lease_seconds: None
            }
        );
        assert_eq!(
            serde_json::from_str::<ClaimRequest>(r#"{"leaseSeconds":900}"#).unwrap(),
            ClaimRequest {
                lease_seconds: Some(900)
            }
        );
    }

    #[test]
    fn should_write_a_completion_with_its_result() {
        let request = CompleteActionRequest {
            result: ActionResult::ThreadStarted {
                thread: thread("t9"),
            },
        };
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"result":{"kind":"threadStarted","thread":"t9"}}"#
        );
    }
}
