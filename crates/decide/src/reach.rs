//! What the tool can reach in a register, written down so that it can be
//! checked: every call of the contract the tool ever makes. None of them
//! answers a decision, and none changes a question or the roadmap. Of an
//! expectation it makes one write: it sets one in its person's name
//! (decision D-42), and no move on one. A test holds the tool to the list.

use decisions_core::port::{self, Endpoint};

/// Every call the tool makes, on the service or on this computer's
/// register. A test runs every command and every MCP tool and fails when
/// one reaches a call that is not here, and another fails when one of
/// these is a call an agent's device is denied.
pub const REACHES: &[&str] = &[
    port::WhoAmI::NAME,
    port::FindDecisions::NAME,
    port::FileDecision::NAME,
    port::ReadDecision::NAME,
    port::ListDecisions::NAME,
    port::UpdateDecision::NAME,
    port::AddOption::NAME,
    port::EditOption::NAME,
    port::RemoveOption::NAME,
    port::AddLink::NAME,
    port::RemoveLink::NAME,
    port::AddComment::NAME,
    port::FileDraft::NAME,
    port::RequestRegrade::NAME,
    port::CancelGrading::NAME,
    port::ListJobs::NAME,
    // Setting an expectation in the person's name: the one write on a
    // record between two people. The register marks it as set by an agent
    // and holds agents to so many a day.
    port::FileExpectation::NAME,
    // Otherwise expectations, questions and the roadmap: reading only.
    port::ListExpectations::NAME,
    port::ReadExpectation::NAME,
    port::TraceExpectation::NAME,
    port::ListTeams::NAME,
    port::ListQuestions::NAME,
    port::ReadQuestion::NAME,
    port::ReadRoadmap::NAME,
    port::ReadEpic::NAME,
    // The answers to "What's left?" and QA a person asked for, one run
    // (the thread of a QA run reads its own, to know when it was
    // stopped), and what QA has shown of an epic: reading only.
    port::ListRoadmapRuns::NAME,
    port::ReadRoadmapRun::NAME,
    port::ReadQaCoverage::NAME,
];

/// Words no command and no MCP tool may have in its name: each names
/// something only a person does to a decision.
pub const ANSWERING_WORDS: &[&str] = &[
    "outcome",
    "answer",
    "choose",
    "confirm",
    "defer",
    "resume",
    "withdraw",
    "replace",
    "dismiss",
    "close",
    "not-a-decision",
    "not_a_decision",
    "notadecision",
    "decided",
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use decisions_core::agent::{AgentAccess, agent_access};
    use decisions_core::port::ENDPOINTS;

    use super::*;

    #[test]
    fn should_reach_no_call_an_agents_device_is_denied() {
        let mut seen = HashSet::new();
        for call in REACHES {
            assert!(seen.insert(*call), "{call} is listed twice");
            assert!(
                ENDPOINTS.iter().any(|endpoint| endpoint.name == *call),
                "{call} is not a call of the contract"
            );
            let access = agent_access(call).unwrap_or_else(|| panic!("{call} has no class"));
            assert_ne!(
                access,
                AgentAccess::Denied,
                "the tool reaches {call}, which an agent's device may not make"
            );
        }
    }

    #[test]
    fn should_reach_nothing_that_answers_or_closes_a_decision() {
        for denied in [
            port::RecordOutcome::NAME,
            port::ConfirmPlan::NAME,
            port::Defer::NAME,
            port::Resume::NAME,
            port::Withdraw::NAME,
            port::Replace::NAME,
            port::MarkNotADecision::NAME,
            port::ConfirmDraft::NAME,
            port::DismissDraft::NAME,
            port::PreviewPlan::NAME,
            port::Export::NAME,
            port::CreateDevice::NAME,
            port::AddPerson::NAME,
            // Every move on an expectation, and every write on a question
            // or the roadmap, is the person's word to others.
            port::MoveExpectation::NAME,
            port::PutTeam::NAME,
            port::RemoveTeam::NAME,
            port::FileQuestion::NAME,
            port::MoveQuestion::NAME,
            port::ClaimQuestionNotice::NAME,
            port::ReleaseQuestionNotice::NAME,
            port::CreateEpic::NAME,
            port::UpdateEpic::NAME,
            port::JoinEpic::NAME,
            port::LeaveEpic::NAME,
            port::PutCategory::NAME,
            port::RemoveCategory::NAME,
            port::ReportEpicIssues::NAME,
            port::ReportEpicItems::NAME,
            port::ClaimGrouping::NAME,
            port::CompleteGrouping::NAME,
            port::FailGrouping::NAME,
        ] {
            assert!(!REACHES.contains(&denied), "{denied}");
        }
        // Every call the table denies is absent, whatever it is.
        for endpoint in ENDPOINTS {
            if agent_access(endpoint.name) == Some(AgentAccess::Denied) {
                assert!(!REACHES.contains(&endpoint.name), "{}", endpoint.name);
            }
        }
    }
}
