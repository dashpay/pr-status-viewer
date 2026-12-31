//! Agent devices: what a token that a tool keeps in a file may do.
//!
//! The command line tool that agents file decisions with keeps its token in
//! a file, where any program the person runs could read it. Such a token
//! belongs to a device of kind [`DeviceKind::Agent`]. A caller on one can
//! put decisions in the register and describe them, and can take the work a
//! headless runner would take, but it can never answer a decision that
//! anyone but its decider reads, confirm what an answer runs, or change who
//! may sign in.
//!
//! An agent may record an answer its person gave somewhere else, such as in
//! a chat with it, on a decision that only its person reads: a local one
//! today (decided in chat on 2026-12-28: "Decide Answer should only be able
//! to do P and L decisions"; P joins when that type exists). Which ones is
//! [`Decision::record_outcome_by_agent`]'s to say: only those its own
//! person decides, only while they wait for the answer, only at the version
//! it read, and only with the person's own words, which are kept on the
//! answer ([`crate::outcome::RecordedByAgent`]). What the answer plans
//! still waits for the person's own "confirm once".
//!
//! An agent may close a decision in its person's name: withdraw it, mark it
//! "not a decision" or say which one replaced it. It does so only when its
//! person asked for it, never on its own judgment, and never as a way to
//! answer one or to get around waiting. Which ones it can close is
//! [`Decision::close_by_agent`]'s to say: only those its own person decides,
//! only while they are open, only at the version it read, and only with a
//! reason. The record keeps that an agent did it
//! ([`crate::decision::ClosedByAgent`]).
//!
//! An agent may set an expectation or make a move in its person's name.
//! Each step says so. Agents may set at most [`MAX_AGENT_EXPECTATIONS_PER_DAY`]
//! for one person in a day ([`check_expectation_budget`]).
//!
//! [`AGENT_ACCESS`] is the one table of which call is open to it. Both
//! stores refuse by it, through [`check_call`] and [`check_changes`], and a
//! tool for agents is tested against it.
//!
//! A feed token ([`DeviceKind::Feed`]) is narrower still: another tool of
//! the team's, on a machine that is no person's own, reads the feed with
//! it and does nothing else. [`FEED_TOKEN_CALLS`] is everything it may
//! call.

use chrono::{DateTime, TimeDelta, Utc};

use crate::api::{ApiError, ChangeEvent, DeviceKind, ErrorCode};
#[cfg(doc)]
use crate::decision::Decision;
use crate::edit::FieldChange;
use crate::expectation::Expectation;
use crate::ids::Login;
use crate::limits::MAX_AGENT_EXPECTATIONS_PER_DAY;
use crate::port::{self, Endpoint};

/// What a caller on an agent device may do with one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentAccess {
    /// The call is open to it, as to anyone signed in.
    Allowed,
    /// The call is open to it, but not everything the call can do: see
    /// [`agent_may_set`] for a decision's fields,
    /// [`Decision::close_by_agent`] for closing one,
    /// [`Decision::record_outcome_by_agent`] for recording an answer and
    /// [`check_expectation_budget`] for setting an expectation.
    Limited,
    /// The call is refused, whatever it asks.
    Denied,
}

use AgentAccess::{Allowed, Denied, Limited};

/// Every call of the contract with what an agent device may do with it.
///
/// Denied: the "confirm once" of an answer, every step of deciding with
/// colleagues, putting a decision
/// aside or bringing it back, changing who can read one, settling an inbox draft, asking a question of
/// someone,
/// every move on one and telling
/// its threads the answer (only a person asks or answers, and only a
/// person's own computer acts in T3 Code), every change to the roadmap
/// (making and changing epics, joining and taking out items, categories,
/// and reporting the epic issues an app saw and the issues and pull
/// requests in epics: the roadmap is the team's plan, and a token in a
/// file is not a person on the team's list),
/// taking a run of the roadmap's automatic grouping, handing one in and
/// failing one (the thread that groups could reach a token in a file, and
/// must never be able to hand in a grouping of its own), asking for a run
/// of a roadmap job ("What's left?", QA), taking, handing in, failing and
/// stopping one (each costs a model run on a person's own computer, and
/// the thread that answers could reach a token in a file: it must never
/// hand in an answer of its own; reading runs, their answers and what QA
/// has shown of each epic is open, so a QA thread reads its own run's
/// state to know when it was stopped),
/// a person's own
/// Slack nudge settings, reading them or changing them (where a person is
/// messaged is theirs, and a token in a file is not them), everything
/// about meetings and their drafts (what was said in a meeting is its
/// owner's alone, and the thread that drafts it could reach a token in a
/// file: only the owner's own computer hands a meeting in, and only the
/// owner reads, edits, confirms or discards its drafts),
/// changing teams, everything about people and devices, and the export. Limited: changing fields, where the decider and
/// the importance set by hand stay a person's; closing a decision
/// (withdraw, replace, "not a decision"), which
/// [`Decision::close_by_agent`] allows only for one that is open and the
/// agent's own person decides, with a reason, and which the register marks
/// as closed by an agent; and setting an expectation in the person's name
/// (decision D-42), which the register marks as set by an agent and holds
/// to [`MAX_AGENT_EXPECTATIONS_PER_DAY`] a person a day; and recording an
/// answer, which [`Decision::record_outcome_by_agent`] allows only on a
/// decision that only the agent's own person reads (a local one), with the
/// person's own words, and which the register marks as recorded by an
/// agent. Everything else is
/// open:
/// filing, finding, reading, describing, commenting, asking for a grading,
/// moving an expectation, and taking and reporting on work.
///
/// A call that is not in this table is refused to an agent device. A test
/// fails when the table and [`port::ENDPOINTS`] differ.
pub const AGENT_ACCESS: &[(&str, AgentAccess)] = &[
    (port::FileDecision::NAME, Allowed),
    (port::FindDecisions::NAME, Allowed),
    (port::ListDecisions::NAME, Allowed),
    (port::ReadDecision::NAME, Allowed),
    (port::UpdateDecision::NAME, Limited),
    (port::AddOption::NAME, Allowed),
    (port::EditOption::NAME, Allowed),
    (port::RemoveOption::NAME, Allowed),
    (port::AddLink::NAME, Allowed),
    (port::RemoveLink::NAME, Allowed),
    (port::SubmitGrading::NAME, Allowed),
    (port::RequestRegrade::NAME, Allowed),
    (port::CancelGrading::NAME, Allowed),
    (port::PreviewPlan::NAME, Allowed),
    (port::RecordOutcome::NAME, Limited),
    (port::DecideTogether::NAME, Denied),
    (port::ListDecisionActions::NAME, Allowed),
    (port::ConfirmPlan::NAME, Denied),
    (port::Defer::NAME, Denied),
    (port::Resume::NAME, Denied),
    (port::Withdraw::NAME, Limited),
    (port::Replace::NAME, Limited),
    (port::MarkNotADecision::NAME, Limited),
    (port::ChangeDecisionType::NAME, Denied),
    (port::AddComment::NAME, Allowed),
    (port::ListActions::NAME, Allowed),
    (port::ClaimAction::NAME, Allowed),
    (port::CompleteAction::NAME, Allowed),
    (port::FailAction::NAME, Allowed),
    (port::ListJobs::NAME, Allowed),
    (port::ClaimJob::NAME, Allowed),
    (port::CompleteJob::NAME, Allowed),
    (port::FailJob::NAME, Allowed),
    (port::FileDraft::NAME, Allowed),
    (port::ListDrafts::NAME, Allowed),
    (port::ConfirmDraft::NAME, Denied),
    (port::DismissDraft::NAME, Denied),
    (port::FileExpectation::NAME, Limited),
    (port::ListExpectations::NAME, Allowed),
    (port::ReadExpectation::NAME, Allowed),
    (port::MoveExpectation::NAME, Allowed),
    (port::TraceExpectation::NAME, Allowed),
    (port::ListTeams::NAME, Allowed),
    (port::PutTeam::NAME, Denied),
    (port::RemoveTeam::NAME, Denied),
    (port::FileQuestion::NAME, Denied),
    (port::ListQuestions::NAME, Allowed),
    (port::ReadQuestion::NAME, Allowed),
    (port::MoveQuestion::NAME, Denied),
    (port::ClaimQuestionNotice::NAME, Denied),
    (port::ReleaseQuestionNotice::NAME, Denied),
    (port::ReadRoadmap::NAME, Allowed),
    (port::ReadEpic::NAME, Allowed),
    (port::CreateEpic::NAME, Denied),
    (port::UpdateEpic::NAME, Denied),
    (port::JoinEpic::NAME, Denied),
    (port::LeaveEpic::NAME, Denied),
    (port::PutCategory::NAME, Denied),
    (port::RemoveCategory::NAME, Denied),
    (port::ReportEpicIssues::NAME, Denied),
    (port::ReportEpicItems::NAME, Denied),
    (port::ClaimGrouping::NAME, Denied),
    (port::CompleteGrouping::NAME, Denied),
    (port::FailGrouping::NAME, Denied),
    (port::AskRoadmapRun::NAME, Denied),
    (port::ListRoadmapRuns::NAME, Allowed),
    (port::ReadRoadmapRun::NAME, Allowed),
    (port::ClaimRoadmapRun::NAME, Denied),
    (port::CompleteRoadmapRun::NAME, Denied),
    (port::FailRoadmapRun::NAME, Denied),
    (port::StopRoadmapRun::NAME, Denied),
    (port::ReadQaCoverage::NAME, Allowed),
    (port::ReadNudgeSettings::NAME, Denied),
    (port::PutNudgeSettings::NAME, Denied),
    (port::ReadGoogleClient::NAME, Denied),
    (port::FileMeeting::NAME, Denied),
    (port::ListMeetings::NAME, Denied),
    (port::ReadMeeting::NAME, Denied),
    (port::EditMeetingDraft::NAME, Denied),
    (port::ConfirmMeetingDraft::NAME, Denied),
    (port::DiscardMeetingDraft::NAME, Denied),
    (port::ReportPullRequests::NAME, Allowed),
    (port::ReadFeed::NAME, Allowed),
    (port::ListEvents::NAME, Allowed),
    (port::ChangeStream::NAME, Allowed),
    (port::WhoAmI::NAME, Allowed),
    (port::ListPeople::NAME, Denied),
    (port::AddPerson::NAME, Denied),
    (port::RemovePerson::NAME, Denied),
    (port::ListDevices::NAME, Denied),
    (port::CreateDevice::NAME, Denied),
    (port::RevokeDevice::NAME, Denied),
    (port::Health::NAME, Allowed),
    (port::Export::NAME, Denied),
];

/// Every call a feed token may make: reading the feed, and nothing else.
/// Not who it is, not the change stream: a tool that reads the feed pulls
/// it, and a token that leaks reads no more than the feed.
pub const FEED_TOKEN_CALLS: &[&str] = &[port::ReadFeed::NAME];

/// What an agent device may do with the call named `call` (an
/// [`Endpoint::NAME`]). `None` for a name the table does not hold.
pub fn agent_access(call: &str) -> Option<AgentAccess> {
    AGENT_ACCESS
        .iter()
        .find(|(name, _)| *name == call)
        .map(|(_, access)| *access)
}

/// True when an agent device may make this change to a field. The decider
/// and the importance set by hand are a person's to change. A feed token
/// makes no change at all: [`check_call`] refuses it the call.
pub fn agent_may_set(change: &FieldChange) -> bool {
    !matches!(change, FieldChange::Decider(_) | FieldChange::Level(_))
}

/// The refusal an agent device gets for a call that is not open to it.
pub fn refusal(call: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotAllowed,
        format!(
            "An agent's token cannot do this ({call}). Only a person can, signed in on a device of their own."
        ),
    )
}

/// The refusal a feed token gets for any call but the feed.
pub fn feed_refusal(call: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotAllowed,
        format!("A feed token can only read the feed ({call} is something else)."),
    )
}

/// True when a caller on a device of `kind` may be told of `event` on
/// the change stream. Only a person's own device is told that one of
/// their meetings changed: a meeting is its owner's alone, and an agent's
/// device (or a feed token) can do nothing with one, not even learn that
/// it exists.
pub fn sees_change(kind: DeviceKind, event: &ChangeEvent) -> bool {
    kind == DeviceKind::Person || !matches!(event, ChangeEvent::Meeting { .. })
}

/// Decides whether a caller on a device of this kind may make the call
/// named `call`. A person's device may make any call; who the person is
/// and what they may do is checked elsewhere. An agent's device is refused
/// every call that [`AGENT_ACCESS`] denies, and every call it does not
/// name. A feed token is refused every call that [`FEED_TOKEN_CALLS`]
/// does not name.
pub fn check_call(kind: DeviceKind, call: &str) -> Result<(), ApiError> {
    match kind {
        DeviceKind::Person => Ok(()),
        DeviceKind::Agent => match agent_access(call) {
            Some(Allowed | Limited) => Ok(()),
            Some(Denied) | None => Err(refusal(call)),
        },
        DeviceKind::Feed if FEED_TOKEN_CALLS.contains(&call) => Ok(()),
        DeviceKind::Feed => Err(feed_refusal(call)),
    }
}

/// Refuses `step` to anyone but a person on a device of their own. For a
/// step that is not one call of the contract, so that [`AGENT_ACCESS`] has
/// no row for it: a program that offers one asks here before it reads or
/// sends anything. `moveToTeam`, which takes a local decision off the
/// computer it is on, is one.
pub fn check_person(kind: DeviceKind, step: &str) -> Result<(), ApiError> {
    match kind {
        DeviceKind::Person => Ok(()),
        DeviceKind::Agent => Err(refusal(step)),
        DeviceKind::Feed => Err(feed_refusal(step)),
    }
}

/// Decides whether agents may set one more expectation in `by`'s name at
/// `now`: the limit on `fileExpectation`.
///
/// `all` is every expectation the register holds. Those agents set for
/// `by` in the last 24 hours are counted, whatever became of them since: a
/// withdrawn one still reached someone. At
/// [`MAX_AGENT_EXPECTATIONS_PER_DAY`] the next is refused as
/// `rate_limited`, with how long until the oldest of them is a day old.
/// What the person sets themselves is never counted and never refused.
pub fn check_expectation_budget(
    all: &[Expectation],
    by: &Login,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let day = TimeDelta::hours(24);
    let mut set_at: Vec<DateTime<Utc>> = all
        .iter()
        .filter(|expectation| expectation.set_by_agent.is_some() && &expectation.expected_by == by)
        .map(|expectation| expectation.created_at)
        .filter(|at| now - *at < day)
        .collect();
    if set_at.len() < MAX_AGENT_EXPECTATIONS_PER_DAY {
        return Ok(());
    }
    set_at.sort();
    // Room opens when the oldest of the last `MAX` leaves the window.
    let frees_at = set_at[set_at.len() - MAX_AGENT_EXPECTATIONS_PER_DAY] + day;
    let seconds = (frees_at - now).num_seconds().clamp(1, i64::from(u32::MAX));
    Err(ApiError {
        retry_after_seconds: Some(u32::try_from(seconds).unwrap_or(u32::MAX)),
        ..ApiError::new(
            ErrorCode::RateLimited,
            format!(
                "Agents have already set {MAX_AGENT_EXPECTATIONS_PER_DAY} expectations for {by} \
                 in the last 24 hours, which is the most they may. {by} can set more in PR \
                 Status."
            ),
        )
    })
}

/// Decides whether a caller on a device of this kind may make these
/// changes to a decision's fields: the limit on `updateDecision`.
pub fn check_changes(kind: DeviceKind, changes: &[FieldChange]) -> Result<(), ApiError> {
    match kind {
        DeviceKind::Person => return Ok(()),
        DeviceKind::Feed => return Err(feed_refusal(port::UpdateDecision::NAME)),
        DeviceKind::Agent => {}
    }
    match changes.iter().find(|change| !agent_may_set(change)) {
        None => Ok(()),
        Some(change) => Err(ApiError::new(
            ErrorCode::NotAllowed,
            format!(
                "An agent's token cannot change {} of a decision. Only a person can.",
                change.label()
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::Level;
    use crate::port::ENDPOINTS;
    use crate::testing::login;

    /// The class of every call, written out a second time on purpose: a
    /// change to the table has to be made here too, by someone who means
    /// it.
    fn expected(call: &str) -> AgentAccess {
        match call {
            "fileDecision"
            | "findDecisions"
            | "listDecisions"
            | "readDecision"
            | "addOption"
            | "editOption"
            | "removeOption"
            | "addLink"
            | "removeLink"
            | "submitGrading"
            | "requestRegrade"
            | "cancelGrading"
            | "previewPlan"
            | "listDecisionActions"
            | "addComment"
            | "listActions"
            | "claimAction"
            | "completeAction"
            | "failAction"
            | "listJobs"
            | "claimJob"
            | "completeJob"
            | "failJob"
            | "fileDraft"
            | "listDrafts"
            | "reportPullRequests"
            | "listEvents"
            | "changeStream"
            | "whoAmI"
            | "moveExpectation"
            | "listExpectations"
            | "readExpectation"
            | "traceExpectation"
            | "listTeams"
            | "listQuestions"
            | "readQuestion"
            | "readRoadmap"
            | "readEpic"
            | "listRoadmapRuns"
            | "readRoadmapRun"
            | "readQaCoverage"
            | "readFeed"
            | "health" => Allowed,
            "updateDecision" | "fileExpectation" | "withdraw" | "replace" | "markNotADecision"
            | "recordOutcome" => Limited,
            "decideTogether"
            | "changeDecisionType"
            | "confirmPlan"
            | "defer"
            | "resume"
            | "confirmDraft"
            | "dismissDraft"
            | "listPeople"
            | "addPerson"
            | "removePerson"
            | "listDevices"
            | "createDevice"
            | "revokeDevice"
            | "export"
            | "putTeam"
            | "removeTeam"
            | "fileQuestion"
            | "moveQuestion"
            | "claimQuestionNotice"
            | "releaseQuestionNotice"
            | "createEpic"
            | "updateEpic"
            | "joinEpic"
            | "leaveEpic"
            | "putCategory"
            | "removeCategory"
            | "reportEpicIssues"
            | "reportEpicItems"
            | "claimGrouping"
            | "completeGrouping"
            | "failGrouping"
            | "askRoadmapRun"
            | "claimRoadmapRun"
            | "completeRoadmapRun"
            | "failRoadmapRun"
            | "stopRoadmapRun"
            | "readNudgeSettings"
            | "putNudgeSettings" => Denied,
            // The Google client is for a person's own app: an agent reads
            // no meeting from Google, so it has no use for it.
            "readGoogleClient" => Denied,
            "fileMeeting"
            | "listMeetings"
            | "readMeeting"
            | "editMeetingDraft"
            | "confirmMeetingDraft"
            | "discardMeetingDraft" => Denied,
            other => {
                panic!("{other} has no class here: decide what an agent device may do with it")
            }
        }
    }

    #[test]
    fn should_give_every_call_of_the_contract_its_class() {
        for endpoint in ENDPOINTS {
            assert_eq!(
                agent_access(endpoint.name),
                Some(expected(endpoint.name)),
                "{}",
                endpoint.name
            );
        }
    }

    #[test]
    fn should_hold_each_call_once_and_nothing_that_is_not_a_call() {
        let calls: HashSet<&str> = ENDPOINTS.iter().map(|endpoint| endpoint.name).collect();
        let mut seen = HashSet::new();
        for (name, _) in AGENT_ACCESS {
            assert!(calls.contains(name), "{name} is not a call of the contract");
            assert!(seen.insert(*name), "{name} is in the table twice");
        }
        assert_eq!(AGENT_ACCESS.len(), ENDPOINTS.len());
    }

    #[test]
    fn should_deny_an_agent_confirming_an_answer_and_putting_a_decision_aside() {
        for call in [
            "confirmPlan",
            "defer",
            "resume",
            "confirmDraft",
            "dismissDraft",
        ] {
            let error = check_call(DeviceKind::Agent, call).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotAllowed, "{call}");
            assert!(error.message.contains(call), "{}", error.message);
            assert!(error.message.contains("agent"), "{}", error.message);
            assert_eq!(check_call(DeviceKind::Person, call), Ok(()));
        }
    }

    #[test]
    fn should_let_an_agent_close_a_decision_within_limits_and_keep_the_rest_a_persons() {
        // What it may close is `Decision::close_by_agent`'s to say; the
        // call itself is open to it.
        for call in ["withdraw", "replace", "markNotADecision"] {
            assert_eq!(agent_access(call), Some(Limited), "{call}");
            assert_eq!(check_call(DeviceKind::Agent, call), Ok(()), "{call}");
            assert!(check_call(DeviceKind::Feed, call).is_err(), "{call}");
        }
        // A step that is made of open calls and is still a person's.
        assert_eq!(check_person(DeviceKind::Person, "moveToTeam"), Ok(()));
        let error = check_person(DeviceKind::Agent, "moveToTeam").unwrap_err();
        assert_eq!(error.code, ErrorCode::NotAllowed);
        assert_eq!(
            error.message,
            "An agent's token cannot do this (moveToTeam). Only a person can, signed in on a device of their own."
        );
        assert_eq!(
            check_person(DeviceKind::Feed, "moveToTeam")
                .unwrap_err()
                .code,
            ErrorCode::NotAllowed
        );
    }

    #[test]
    fn should_let_an_agent_record_an_answer_within_limits_and_never_confirm_it() {
        // Which decisions, and with what, is
        // `Decision::record_outcome_by_agent`'s to say; the call itself is
        // open to it.
        assert_eq!(agent_access("recordOutcome"), Some(Limited));
        assert_eq!(check_call(DeviceKind::Agent, "recordOutcome"), Ok(()));
        assert!(check_call(DeviceKind::Feed, "recordOutcome").is_err());
        // Letting what the answer planned run stays the person's.
        assert_eq!(agent_access("confirmPlan"), Some(Denied));
        assert!(check_call(DeviceKind::Agent, "confirmPlan").is_err());
    }

    #[test]
    fn should_let_an_agent_set_and_move_an_expectation() {
        assert_eq!(agent_access("fileExpectation"), Some(Limited));
        assert_eq!(check_call(DeviceKind::Agent, "fileExpectation"), Ok(()));
        assert_eq!(agent_access("moveExpectation"), Some(Allowed));
        assert_eq!(check_call(DeviceKind::Agent, "moveExpectation"), Ok(()));
        for call in ["putTeam", "removeTeam"] {
            assert!(check_call(DeviceKind::Agent, call).is_err(), "{call}");
        }
        for call in [
            "listExpectations",
            "readExpectation",
            "traceExpectation",
            "listTeams",
        ] {
            assert_eq!(check_call(DeviceKind::Agent, call), Ok(()), "{call}");
        }
        // Only these calls are limited: another is a change to make here,
        // by someone who means it.
        let limited: Vec<&str> = AGENT_ACCESS
            .iter()
            .filter(|(_, access)| *access == Limited)
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            limited,
            [
                "updateDecision",
                "recordOutcome",
                "withdraw",
                "replace",
                "markNotADecision",
                "fileExpectation"
            ]
        );
    }

    #[test]
    fn should_hold_agents_to_so_many_expectations_a_person_a_day() {
        use chrono::TimeZone;

        use crate::expectation::SetByAgent;
        use crate::expectation::testing::{day, expectation};

        let now = Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap();
        let mark = || {
            Some(SetByAgent {
                computer: Some("decide on Sam's Mac".to_owned()),
                thread: None,
            })
        };
        // `hours` ago, by `by`, through an agent or not.
        let made = |number: u64, by: &str, hours: i64, agent: bool| {
            let mut one = expectation(number, by, "bruno", day(2027, 1, 15));
            one.created_at = now - TimeDelta::hours(hours);
            one.set_by_agent = if agent { mark() } else { None };
            one
        };
        let sam = login("sam");
        assert_eq!(check_expectation_budget(&[], &sam, now), Ok(()));

        // One short of the most, spread over the day: the oldest is 23
        // hours old, then one for each hour before that.
        let most = MAX_AGENT_EXPECTATIONS_PER_DAY as u64;
        let mut all: Vec<Expectation> = (1..most)
            .map(|n| made(n, "sam", 24 - n as i64, true))
            .collect();
        // What does not count: the person's own, another person's agents,
        // and one an agent set more than a day ago.
        all.push(made(100, "sam", 1, false));
        all.push(made(101, "ana", 1, true));
        all.push(made(102, "sam", 24, true));
        all.push(made(103, "sam", 400, true));
        assert_eq!(check_expectation_budget(&all, &sam, now), Ok(()));

        // The last one fills it. A withdrawn one counts: it reached someone.
        let mut last = made(104, "SAM", 0, true);
        last.state = crate::expectation::State::Withdrawn;
        all.push(last);
        let error = check_expectation_budget(&all, &sam, now).unwrap_err();
        assert_eq!(error.code, ErrorCode::RateLimited);
        assert_eq!(
            error.message,
            format!(
                "Agents have already set {most} expectations for sam in the last 24 hours, \
                 which is the most they may. sam can set more in PR Status."
            )
        );
        // Room opens when the oldest in the window, 23 hours old, is a day
        // old.
        assert_eq!(error.retry_after_seconds, Some(3600));
        assert_eq!(
            check_expectation_budget(&all, &sam, now + TimeDelta::hours(1)),
            Ok(())
        );
        // Another person's agents have a day of their own.
        assert_eq!(check_expectation_budget(&all, &login("ana"), now), Ok(()));
    }

    #[test]
    fn should_deny_an_agent_asking_answering_and_telling_and_let_it_read() {
        for call in [
            "fileQuestion",
            "moveQuestion",
            "claimQuestionNotice",
            "releaseQuestionNotice",
        ] {
            let error = check_call(DeviceKind::Agent, call).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotAllowed, "{call}");
            assert!(error.message.contains(call), "{}", error.message);
            assert_eq!(check_call(DeviceKind::Person, call), Ok(()));
        }
        for call in ["listQuestions", "readQuestion"] {
            assert_eq!(check_call(DeviceKind::Agent, call), Ok(()), "{call}");
        }
    }

    #[test]
    fn should_deny_an_agent_every_change_to_the_roadmap_and_let_it_read() {
        for call in [
            "createEpic",
            "updateEpic",
            "joinEpic",
            "leaveEpic",
            "putCategory",
            "removeCategory",
            "reportEpicIssues",
            "reportEpicItems",
            "claimGrouping",
            "completeGrouping",
            "failGrouping",
        ] {
            let error = check_call(DeviceKind::Agent, call).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotAllowed, "{call}");
            assert!(error.message.contains(call), "{}", error.message);
            assert_eq!(check_call(DeviceKind::Person, call), Ok(()));
        }
        for call in ["readRoadmap", "readEpic"] {
            assert_eq!(check_call(DeviceKind::Agent, call), Ok(()), "{call}");
        }
    }

    #[test]
    fn should_deny_an_agent_a_persons_own_nudge_settings() {
        for call in ["readNudgeSettings", "putNudgeSettings"] {
            let error = check_call(DeviceKind::Agent, call).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotAllowed, "{call}");
            assert_eq!(check_call(DeviceKind::Person, call), Ok(()));
        }
    }

    #[test]
    fn should_refuse_an_agent_a_call_the_table_does_not_know() {
        assert_eq!(agent_access("somethingNew"), None);
        assert_eq!(
            check_call(DeviceKind::Agent, "somethingNew")
                .unwrap_err()
                .code,
            ErrorCode::NotAllowed
        );
        assert_eq!(check_call(DeviceKind::Person, "somethingNew"), Ok(()));
    }

    #[test]
    fn should_let_a_feed_token_read_the_feed_and_nothing_else() {
        assert_eq!(check_call(DeviceKind::Feed, "readFeed"), Ok(()));
        for endpoint in ENDPOINTS {
            if endpoint.name == "readFeed" {
                continue;
            }
            let error = check_call(DeviceKind::Feed, endpoint.name).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotAllowed, "{}", endpoint.name);
            assert!(error.message.contains("feed"), "{}", error.message);
        }
        // Not even who it is, the stream or a call nobody knows yet.
        for call in ["whoAmI", "changeStream", "health", "somethingNew"] {
            assert!(check_call(DeviceKind::Feed, call).is_err(), "{call}");
        }
        assert_eq!(FEED_TOKEN_CALLS, &["readFeed"]);
        assert!(
            check_changes(
                DeviceKind::Feed,
                &[FieldChange::Question("Which host?".to_owned())]
            )
            .is_err()
        );
        // People and agents may read it too.
        assert_eq!(check_call(DeviceKind::Person, "readFeed"), Ok(()));
        assert_eq!(check_call(DeviceKind::Agent, "readFeed"), Ok(()));
    }

    #[test]
    fn should_let_an_agent_file_and_describe() {
        for call in [
            "fileDecision",
            "findDecisions",
            "readDecision",
            "updateDecision",
            "addOption",
            "addLink",
            "addComment",
            "requestRegrade",
            "fileDraft",
            "claimJob",
            "completeAction",
            "whoAmI",
        ] {
            assert_eq!(check_call(DeviceKind::Agent, call), Ok(()), "{call}");
        }
    }

    #[test]
    fn should_keep_the_decider_and_the_importance_a_persons_to_change() {
        let decider = FieldChange::Decider(login("ana"));
        let level = FieldChange::Level(Some(Level::Critical));
        let back = FieldChange::Level(None);
        let question = FieldChange::Question("Which host?".to_owned());
        assert!(!agent_may_set(&decider));
        assert!(!agent_may_set(&level));
        assert!(!agent_may_set(&back));
        assert!(agent_may_set(&question));
        assert!(agent_may_set(&FieldChange::DueAt(None)));
        // How much thought grading needs is a plain field, as the mark is.
        assert!(agent_may_set(&FieldChange::CannotBeUndone(true)));
        assert!(agent_may_set(&FieldChange::GradingDepth(
            crate::grading::GradingDepth::Simple
        )));

        assert_eq!(
            check_changes(DeviceKind::Agent, std::slice::from_ref(&question)),
            Ok(())
        );
        let error =
            check_changes(DeviceKind::Agent, &[question.clone(), decider.clone()]).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotAllowed);
        assert_eq!(
            error.message,
            "An agent's token cannot change the decider of a decision. Only a person can."
        );
        let error = check_changes(DeviceKind::Agent, std::slice::from_ref(&level)).unwrap_err();
        assert!(
            error.message.contains("the importance"),
            "{}",
            error.message
        );
        assert_eq!(
            check_changes(DeviceKind::Person, &[question, decider, level, back]),
            Ok(())
        );
    }

    #[test]
    fn should_never_tell_an_agents_device_of_a_meeting() {
        use chrono::{TimeZone, Utc};

        use crate::ids::{DecisionId, MeetingId};
        let at = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let meeting = ChangeEvent::Meeting {
            seq: 1,
            at,
            meeting: MeetingId::numbered(4),
        };
        let decision = ChangeEvent::Decision {
            seq: 2,
            at,
            decision: DecisionId::service(12),
            version: 1,
            change: crate::api::ChangeKind::Filed,
        };
        assert!(sees_change(DeviceKind::Person, &meeting));
        assert!(!sees_change(DeviceKind::Agent, &meeting));
        assert!(!sees_change(DeviceKind::Feed, &meeting));
        assert!(sees_change(DeviceKind::Agent, &decision));
    }
}
