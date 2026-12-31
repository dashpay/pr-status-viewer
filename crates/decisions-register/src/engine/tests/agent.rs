//! A token that a tool for agents keeps in a file: it files decisions and
//! describes them, and can never answer one.

use decisions_core::agent::{AgentAccess, agent_access};
use decisions_core::api::ChangeTypeRequest;
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddOptionRequest, AddPersonRequest, ApiError,
    CancelGradingRequest, ClaimRequest, CompleteActionRequest, CompleteJobRequest,
    ConfirmDraftRequest, ConfirmPlanRequest, CreateDeviceRequest, DecisionView, DeferRequest,
    DeviceKind, DismissDraftRequest, EditOptionRequest, Empty, ErrorCode, FailRequest,
    FileDecisionRequest, FileDraftRequest, FindDecisionsQuery, ListActionsQuery,
    ListDecisionsQuery, ListDevicesQuery, ListDraftsQuery, ListEventsQuery, ListJobsQuery,
    NotADecisionRequest, PreviewPlanRequest, RecordOutcomeRequest, RegradeRequest, ReplaceRequest,
    ReportPullRequestsRequest, ResumeRequest, SubmitGradingRequest, UpdateDecisionRequest,
    VersionQuery, WithdrawRequest,
};
use decisions_core::edit::FieldChange;
use decisions_core::event::CommentKind;
use decisions_core::grading::GradingEffort;
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::outcome::Answer;
use decisions_core::port::ENDPOINTS;
use decisions_core::status::{DeferUntil, Status};
use decisions_core::{ActionResult, Level, Visibility};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

/// `name` on the tool an agent uses, with a token of the agent kind.
fn tool(name: &str) -> Caller {
    on(name, &format!("tool-{name}")).with_kind(DeviceKind::Agent)
}

/// True for the refusal an agent's device gets because of what it is.
fn refused_as_an_agent(error: &ApiError) -> bool {
    error.code == ErrorCode::NotAllowed && error.message.starts_with("An agent's token cannot")
}

/// Makes the call named `call` as `caller`, with arguments that are well
/// formed and about `decision`. What comes back does not matter here, only
/// whether the caller was let through to the call at all.
///
/// Every call of the contract has an arm. A new call fails this test until
/// it has one, and so until someone has decided what an agent may do with
/// it.
fn attempt(
    register: &Register,
    caller: &Caller,
    call: &str,
    decision: &DecisionView,
) -> Result<(), ApiError> {
    let id = &decision.decision.id;
    let version = decision.decision.version;
    let now = at(30);
    let action = "a_1".parse().unwrap();
    let job = "j_1".parse().unwrap();
    let draft = "i_1".parse().unwrap();
    let fail = || FailRequest {
        error: "It did not work.".to_owned(),
    };
    match call {
        "fileDecision" => register
            .file_decision(
                caller,
                FileDecisionRequest {
                    key: key("key-walk-0000"),
                    filing: filing(),
                    thread: Some(thread("t-agent")),
                    moved: None,
                },
                now,
            )
            .map(drop),
        "findDecisions" => register
            .find_decisions(
                caller,
                FindDecisionsQuery {
                    text: "host".to_owned(),
                    ..FindDecisionsQuery::default()
                },
                now,
            )
            .map(drop),
        "listDecisions" => register
            .list_decisions(caller, ListDecisionsQuery::default(), now)
            .map(drop),
        "readDecision" => register.read_decision(caller, id, now).map(drop),
        "updateDecision" => register
            .update_decision(
                caller,
                id,
                UpdateDecisionRequest {
                    expected_version: version,
                    changes: vec![FieldChange::Area(Some("deploy".to_owned()))],
                },
                now,
            )
            .map(drop),
        "addOption" => register
            .add_option(
                caller,
                id,
                AddOptionRequest {
                    expected_version: version,
                    option: option("C"),
                },
                now,
            )
            .map(drop),
        "editOption" => register
            .edit_option(
                caller,
                id,
                &option_id("A"),
                EditOptionRequest {
                    expected_version: version,
                    option: option("A"),
                },
                now,
            )
            .map(drop),
        "removeOption" => register
            .remove_option(
                caller,
                id,
                &option_id("Z"),
                VersionQuery {
                    expected_version: version,
                },
                now,
            )
            .map(drop),
        "addLink" => register
            .add_link(
                caller,
                id,
                AddLinkRequest {
                    expected_version: version,
                    link: NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7)),
                },
                now,
            )
            .map(drop),
        "removeLink" => register
            .remove_link(
                caller,
                id,
                &"99".parse().unwrap(),
                VersionQuery {
                    expected_version: version,
                },
                now,
            )
            .map(drop),
        "submitGrading" => register
            .submit_grading(
                caller,
                id,
                SubmitGradingRequest {
                    report: report_for(&decision.decision),
                    model: "claude-fable-5-2".to_owned(),
                    effort: GradingEffort::High,
                    read_at: Vec::new(),
                    thread: thread("t-grader"),
                },
                now,
            )
            .map(drop),
        "requestRegrade" => register
            .request_regrade(caller, id, RegradeRequest::default(), now)
            .map(drop),
        "changeDecisionType" => register
            .change_decision_type(
                caller,
                id,
                ChangeTypeRequest {
                    expected_version: 1,
                    visibility: Visibility::Restricted,
                },
                now,
            )
            .map(drop),
        "cancelGrading" => register
            .cancel_grading(caller, id, CancelGradingRequest::default(), now)
            .map(drop),
        "previewPlan" => register
            .preview_plan(
                caller,
                id,
                PreviewPlanRequest {
                    answer: Answer::option(option_id("A")),
                    note: None,
                },
                now,
            )
            .map(drop),
        "recordOutcome" => register
            .record_outcome(
                caller,
                id,
                RecordOutcomeRequest {
                    expected_version: version,
                    answer: Answer::option(option_id("A")),
                    note: None,
                    person_said: None,
                    thread: None,
                    trusted_grading: false,
                },
                now,
            )
            .map(drop),
        "decideTogether" => register
            .decide_together(
                caller,
                id,
                decisions_core::api::DecideTogetherRequest {
                    expected_version: version,
                    step: decisions_core::together::TogetherStep::Involve {
                        login: login("bob"),
                    },
                },
                now,
            )
            .map(drop),
        "listDecisionActions" => register
            .list_decision_actions(caller, id, Empty {}, now)
            .map(drop),
        "confirmPlan" => register
            .confirm_plan(
                caller,
                id,
                ConfirmPlanRequest {
                    expected_version: version,
                },
                now,
            )
            .map(drop),
        "defer" => register
            .defer(
                caller,
                id,
                DeferRequest {
                    expected_version: version,
                    until: DeferUntil::Event {
                        name: "the release".to_owned(),
                    },
                },
                now,
            )
            .map(drop),
        "resume" => register
            .resume(
                caller,
                id,
                ResumeRequest {
                    expected_version: version,
                },
                now,
            )
            .map(drop),
        "withdraw" => register
            .withdraw(
                caller,
                id,
                WithdrawRequest {
                    expected_version: version,
                    reason: None,
                    thread: None,
                },
                now,
            )
            .map(drop),
        "replace" => register
            .replace(
                caller,
                id,
                ReplaceRequest {
                    expected_version: version,
                    by: did("D-99"),
                    reason: None,
                    thread: None,
                },
                now,
            )
            .map(drop),
        "markNotADecision" => register
            .mark_not_a_decision(
                caller,
                id,
                NotADecisionRequest {
                    expected_version: version,
                    reason: None,
                    thread: None,
                },
                now,
            )
            .map(drop),
        "addComment" => register
            .add_comment(
                caller,
                id,
                AddCommentRequest {
                    kind: Default::default(),
                    text: "Measured: 40 ms.".to_owned(),
                },
                now,
            )
            .map(drop),
        "listActions" => register
            .list_actions(caller, ListActionsQuery::default(), now)
            .map(drop),
        "claimAction" => register
            .claim_action(caller, &action, ClaimRequest::default(), now)
            .map(drop),
        "completeAction" => register
            .complete_action(
                caller,
                &action,
                CompleteActionRequest {
                    result: ActionResult::Released,
                },
                now,
            )
            .map(drop),
        "failAction" => register.fail_action(caller, &action, fail(), now).map(drop),
        "listJobs" => register
            .list_jobs(caller, ListJobsQuery::default(), now)
            .map(drop),
        "claimJob" => register
            .claim_job(caller, &job, ClaimRequest::default(), now)
            .map(drop),
        "completeJob" => register
            .complete_job(
                caller,
                &job,
                CompleteJobRequest {
                    report: report_for(&decision.decision),
                    model: "claude-fable-5-2".to_owned(),
                    read_at: Vec::new(),
                    thread: thread("t-grader"),
                },
                now,
            )
            .map(drop),
        "failJob" => register.fail_job(caller, &job, fail(), now).map(drop),
        "fileDraft" => register
            .file_draft(
                caller,
                FileDraftRequest {
                    key: key("key-walk-draft-0000"),
                    filing: filing(),
                    source_thread: thread("t-swept"),
                    quote: "Should this run on a plain server?".to_owned(),
                },
                now,
            )
            .map(drop),
        "listDrafts" => register
            .list_drafts(caller, ListDraftsQuery::default())
            .map(drop),
        "confirmDraft" => register
            .confirm_draft(caller, &draft, ConfirmDraftRequest { filing: None }, now)
            .map(drop),
        "dismissDraft" => register
            .dismiss_draft(
                caller,
                &draft,
                DismissDraftRequest {
                    reason: "Not a decision.".to_owned(),
                },
                now,
            )
            .map(drop),
        "reportPullRequests" => register
            .report_pull_requests(
                caller,
                ReportPullRequestsRequest {
                    pull_requests: Vec::new(),
                },
                now,
            )
            .map(drop),
        "listEvents" => register
            .list_events(caller, ListEventsQuery::default())
            .map(drop),
        "whoAmI" => register.who_am_i(caller).map(drop),
        "listPeople" => register.list_people(caller).map(drop),
        "addPerson" => register
            .add_person(
                caller,
                AddPersonRequest {
                    login: login("eve"),
                    dcg: None,
                    overrides: None,
                    cto: None,
                },
                now,
            )
            .map(drop),
        "removePerson" => register.remove_person(caller, &login("bob"), now).map(drop),
        "listDevices" => register
            .list_devices(caller, ListDevicesQuery::default())
            .map(drop),
        "createDevice" => register
            .create_device(
                caller,
                CreateDeviceRequest {
                    name: "Another".to_owned(),
                    kind: DeviceKind::Person,
                },
                now,
            )
            .map(drop),
        "revokeDevice" => register
            .revoke_device(caller, &"dev_1".parse().unwrap(), now)
            .map(drop),
        "export" => register.export(caller, now).map(drop),
        "fileExpectation" => register
            .file_expectation(
                caller,
                decisions_core::api::FileExpectationRequest {
                    key: key("expect-agent-0000"),
                    expectation: crate::engine::tests::expectations::new_expectation(
                        "ana",
                        chrono::NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
                    ),
                    thread: None,
                },
                now,
            )
            .map(drop),
        "listExpectations" => register
            .list_expectations(caller, Default::default(), now)
            .map(drop),
        "readExpectation" => register
            .read_expectation(caller, &"E-1".parse().unwrap(), now)
            .map(drop),
        "moveExpectation" => register
            .move_expectation(
                caller,
                &"E-1".parse().unwrap(),
                decisions_core::api::MoveExpectationRequest {
                    thread: None,
                    version: 1,
                    movement: decisions_core::expectation::Move::Agree,
                },
                now,
            )
            .map(drop),
        "traceExpectation" => register
            .trace_expectation(caller, &"E-1".parse().unwrap(), now)
            .map(drop),
        "listTeams" => register.list_teams(caller).map(drop),
        "putTeam" => register
            .put_team(
                caller,
                &"mobile".parse().unwrap(),
                decisions_core::api::PutTeamRequest {
                    title: "Mobile".to_owned(),
                    lead: login("ana"),
                    members: Vec::new(),
                },
            )
            .map(drop),
        "removeTeam" => register
            .remove_team(caller, &"mobile".parse().unwrap())
            .map(drop),
        "fileQuestion" => register
            .file_question(
                caller,
                decisions_core::api::FileQuestionRequest {
                    key: key("ask-agent-0000"),
                    question: crate::engine::tests::questions::new_question("ana"),
                },
                now,
            )
            .map(drop),
        "listQuestions" => register
            .list_questions(caller, Default::default(), now)
            .map(drop),
        "readQuestion" => register
            .read_question(caller, &"Q-1".parse().unwrap(), now)
            .map(drop),
        "moveQuestion" => register
            .move_question(
                caller,
                &"Q-1".parse().unwrap(),
                decisions_core::api::MoveQuestionRequest {
                    version: 1,
                    movement: decisions_core::question::Move::Withdraw { reason: None },
                },
                now,
            )
            .map(drop),
        "claimQuestionNotice" => register
            .claim_question_notice(caller, &"Q-1".parse().unwrap(), now)
            .map(drop),
        "releaseQuestionNotice" => register
            .release_question_notice(caller, &"Q-1".parse().unwrap(), now)
            .map(drop),
        "readRoadmap" => register
            .read_roadmap(caller, Default::default(), now)
            .map(drop),
        "readEpic" => register
            .read_epic(caller, &"R-1".parse().unwrap(), now)
            .map(drop),
        "createEpic" => register
            .create_epic(
                caller,
                decisions_core::api::CreateEpicRequest {
                    key: key("epic-agent-0000"),
                    epic: crate::engine::tests::roadmap::new_epic("Segwit"),
                },
                now,
            )
            .map(drop),
        "updateEpic" => register
            .update_epic(
                caller,
                &"R-1".parse().unwrap(),
                decisions_core::api::UpdateEpicRequest {
                    version: 1,
                    changes: vec![decisions_core::roadmap::EpicChange::Title(
                        "Segwit".to_owned(),
                    )],
                },
                now,
            )
            .map(drop),
        "joinEpic" => register
            .join_epic(
                caller,
                &"R-1".parse().unwrap(),
                decisions_core::api::JoinEpicRequest {
                    version: 1,
                    item: decisions_core::roadmap::Item::Decision {
                        decision: id.clone(),
                    },
                    move_here: false,
                },
                now,
            )
            .map(drop),
        "leaveEpic" => register
            .leave_epic(
                caller,
                &"R-1".parse().unwrap(),
                decisions_core::api::LeaveEpicRequest {
                    version: 1,
                    item: decisions_core::roadmap::Item::Decision {
                        decision: id.clone(),
                    },
                },
                now,
            )
            .map(drop),
        "putCategory" => register
            .put_category(
                caller,
                &"pqai".parse().unwrap(),
                decisions_core::api::PutCategoryRequest {
                    title: "PQAI".to_owned(),
                    summary: None,
                },
                now,
            )
            .map(drop),
        "removeCategory" => register
            .remove_category(caller, &"pqai".parse().unwrap(), now)
            .map(drop),
        "reportEpicIssues" => register
            .report_epic_issues(
                caller,
                decisions_core::api::ReportEpicIssuesRequest { issues: Vec::new() },
                now,
            )
            .map(drop),
        "reportEpicItems" => register
            .report_epic_items(
                caller,
                decisions_core::api::ReportEpicItemsRequest { items: Vec::new() },
                now,
            )
            .map(drop),
        "claimGrouping" => register
            .claim_grouping(
                caller,
                decisions_core::api::ClaimGroupingRequest {
                    key: key("grouping-claim"),
                    candidates: Vec::new(),
                    untrusted_count: 0,
                    left_out_count: 0,
                    requested_by_person: false,
                },
                now,
            )
            .map(drop),
        "completeGrouping" => register
            .complete_grouping(
                caller,
                &"g_1".parse().unwrap(),
                decisions_core::api::CompleteGroupingRequest {
                    report: crate::engine::tests::grouping::empty_report(),
                    thread: thread("t-grouping"),
                    model: "claude-fable-5-2".to_owned(),
                },
                now,
            )
            .map(drop),
        "failGrouping" => register
            .fail_grouping(
                caller,
                &"g_1".parse().unwrap(),
                decisions_core::api::FailGroupingRequest {
                    error: "The thread failed.".to_owned(),
                    thread: None,
                    no_thread: false,
                },
                now,
            )
            .map(drop),
        "askRoadmapRun" => register
            .ask_roadmap_run(
                caller,
                decisions_core::api::AskRoadmapRunRequest {
                    kind: decisions_core::roadmap::runs::RunKind::WhatsLeft,
                    scope: decisions_core::roadmap::runs::RunScope::Epic {
                        epic: decisions_core::ids::EpicId::numbered(1),
                    },
                    qa: None,
                },
                now,
            )
            .map(drop),
        "listRoadmapRuns" => register
            .list_roadmap_runs(
                caller,
                decisions_core::api::ListRoadmapRunsQuery::default(),
                now,
            )
            .map(drop),
        "readRoadmapRun" => register
            .read_roadmap_run(caller, &"run_1".parse().unwrap(), now)
            .map(drop),
        "claimRoadmapRun" => register
            .claim_roadmap_run(
                caller,
                &"run_1".parse().unwrap(),
                decisions_core::api::ClaimRoadmapRunRequest {
                    key: key("whats-left-claim"),
                },
                now,
            )
            .map(drop),
        "completeRoadmapRun" => register
            .complete_roadmap_run(
                caller,
                &"run_1".parse().unwrap(),
                decisions_core::api::CompleteRoadmapRunRequest {
                    report: decisions_core::roadmap::runs::RunReport::WhatsLeft(
                        decisions_core::roadmap::runs::WhatsLeftReport {
                            summary: "Nothing.".to_owned(),
                            done: Vec::new(),
                            left: Vec::new(),
                            not_listed: Vec::new(),
                            commits: Vec::new(),
                        },
                    ),
                    thread: thread("t-left"),
                    model: "claude-opus-5-5".to_owned(),
                },
                now,
            )
            .map(drop),
        "failRoadmapRun" => register
            .fail_roadmap_run(
                caller,
                &"run_1".parse().unwrap(),
                decisions_core::api::FailRoadmapRunRequest {
                    error: "The thread failed.".to_owned(),
                    thread: None,
                },
                now,
            )
            .map(drop),
        "stopRoadmapRun" => register
            .stop_roadmap_run(caller, &"run_1".parse().unwrap(), now)
            .map(drop),
        "readQaCoverage" => register
            .read_qa_coverage(caller, decisions_core::api::QaCoverageQuery::default(), now)
            .map(drop),
        "readFeed" => register
            .read_feed(caller, decisions_core::api::ReadFeedQuery::default(), now)
            .map(drop),
        "readNudgeSettings" => register.read_nudge_settings(caller).map(drop),
        "readGoogleClient" => register.read_google_client(caller).map(drop),
        "putNudgeSettings" => register
            .put_nudge_settings(
                caller,
                decisions_core::api::PutNudgeSettingsRequest {
                    expected_version: 0,
                    change: decisions_core::nudge::NudgeChange {
                        slack_user: Some("U0SAM".parse().unwrap()),
                        on: true,
                        time_zone: "UTC".to_owned(),
                        quiet: Default::default(),
                    },
                },
                now,
            )
            .map(drop),
        "fileMeeting" => register
            .file_meeting(
                caller,
                decisions_core::api::FileMeetingRequest {
                    key: key("meeting-agent-00"),
                    meeting: decisions_core::meeting::NewMeeting {
                        title: "Standup".to_owned(),
                        held_at: now,
                        source: decisions_core::meeting::MeetingSource::Pasted,
                        notes: String::new(),
                        skipped: 0,
                        drafts: Vec::new(),
                    },
                },
                now,
            )
            .map(drop),
        "listMeetings" => register
            .list_meetings(caller, Default::default(), now)
            .map(drop),
        "readMeeting" => register
            .read_meeting(caller, &"M-1".parse().unwrap(), now)
            .map(drop),
        "editMeetingDraft" => register
            .edit_meeting_draft(
                caller,
                &"M-1".parse().unwrap(),
                &"d1".parse().unwrap(),
                decisions_core::api::EditMeetingDraftRequest {
                    expected_version: 1,
                    proposal: decisions_core::meeting::DraftProposal {
                        kind: decisions_core::meeting::DraftKind::Question,
                        text: "Do we ship it?".to_owned(),
                        detail: String::new(),
                        who: None,
                        who_named: String::new(),
                        due: None,
                        options: Vec::new(),
                        project: None,
                    },
                },
                now,
            )
            .map(drop),
        "confirmMeetingDraft" => register
            .confirm_meeting_draft(
                caller,
                &"M-1".parse().unwrap(),
                &"d1".parse().unwrap(),
                decisions_core::api::ConfirmMeetingDraftRequest {
                    expected_version: 1,
                    filing: None,
                },
                now,
            )
            .map(drop),
        "discardMeetingDraft" => register
            .discard_meeting_draft(
                caller,
                &"M-1".parse().unwrap(),
                &"d1".parse().unwrap(),
                decisions_core::api::DiscardMeetingDraftRequest {
                    expected_version: 1,
                },
                now,
            )
            .map(drop),
        // The two calls a transport answers without an engine call of
        // their own: neither takes a caller's request to the register.
        "health" | "changeStream" => Ok(()),
        other => panic!("{other} is not tried here: add it, as an agent's device would call it"),
    }
}

#[test]
fn should_refuse_an_agents_device_exactly_the_calls_the_table_denies() {
    for endpoint in ENDPOINTS {
        // A fresh register each time, with a decision that waits for sam.
        // The agent's token is sam's own, and sam is an admin: nothing but
        // the kind of the device stands in its way.
        let register = team();
        let waiting = filed_and_graded(&register, "host", filing());
        assert_eq!(waiting.decision.status, Status::NeedsYou);
        let agent = tool("sam").with_admin();
        let result = attempt(&register, &agent, endpoint.name, &waiting);
        let access = agent_access(endpoint.name)
            .unwrap_or_else(|| panic!("{} has no class in core's table", endpoint.name));
        match access {
            AgentAccess::Denied => {
                let error = result.expect_err(endpoint.name);
                assert!(refused_as_an_agent(&error), "{}: {error:?}", endpoint.name);
                assert!(error.message.contains(endpoint.name), "{}", error.message);
            }
            AgentAccess::Allowed | AgentAccess::Limited => {
                if let Err(error) = result {
                    assert!(
                        !refused_as_an_agent(&error),
                        "{} is open to an agent but was refused: {error:?}",
                        endpoint.name
                    );
                }
            }
        }
        // The same person on a device of their own is never refused for
        // what the device is.
        let register = team();
        let waiting = filed_and_graded(&register, "host", filing());
        let own = mac("sam").with_admin();
        if let Err(error) = attempt(&register, &own, endpoint.name, &waiting) {
            assert!(!refused_as_an_agent(&error), "{}: {error:?}", endpoint.name);
        }
    }
}

#[test]
fn should_refuse_a_feed_token_every_call_but_the_feed() {
    for endpoint in ENDPOINTS {
        // The transport's own two are checked where they are answered.
        if matches!(endpoint.name, "health" | "changeStream") {
            continue;
        }
        let register = team();
        let waiting = filed_and_graded(&register, "host", filing());
        // sam's own token, and sam is an admin: only the kind is in the
        // way.
        let feed = on("sam", "feed-sam")
            .with_kind(DeviceKind::Feed)
            .with_admin();
        let result = attempt(&register, &feed, endpoint.name, &waiting);
        if endpoint.name == "readFeed" {
            result.unwrap();
        } else {
            let error = result.expect_err(endpoint.name);
            assert_eq!(error.code, ErrorCode::NotAllowed, "{}", endpoint.name);
            assert!(
                error
                    .message
                    .starts_with("A feed token can only read the feed"),
                "{}: {}",
                endpoint.name,
                error.message
            );
        }
    }
}

#[test]
fn should_never_let_an_agents_token_answer_a_decision_other_people_read() {
    let register = team();
    // A team decision and a restricted one: sam decides both, and this is
    // sam's token, with sam's words. Still refused.
    let mut secret = filing();
    secret.visibility = Visibility::Restricted;
    for (name, filing, kind) in [
        ("host", filing(), "a team decision"),
        ("secret", secret, "a restricted decision"),
    ] {
        let waiting = filed_and_graded(&register, name, filing);
        let id = waiting.decision.id.clone();
        let outcome = |said: Option<&str>| RecordOutcomeRequest {
            expected_version: waiting.decision.version,
            answer: Answer::option(option_id("A")),
            note: Some("Go ahead.".to_owned()),
            person_said: said.map(str::to_owned),
            thread: Some(thread("t-agent")),
            trusted_grading: false,
        };
        for said in [None, Some("Go with A.")] {
            let error = refused(
                register.record_outcome(&tool("sam"), &id, outcome(said), at(20)),
                ErrorCode::NotAllowed,
            );
            assert_eq!(
                error.message,
                format!(
                    "An agent can record an answer only on a local decision (L), which only its decider reads. {id} is {kind}: only sam can answer it, in PR Status."
                )
            );
        }
        let held = register
            .read_decision(&mac("sam"), &id, at(20))
            .unwrap()
            .decision
            .decision;
        assert_eq!(held.status, Status::NeedsYou);
        assert_eq!(held.outcome, None);
        assert_eq!(held.version, waiting.decision.version);

        // The same answer from sam's own computer is recorded, and carries
        // no mark whatever the request named.
        let recorded = register
            .record_outcome(&mac("sam"), &id, outcome(Some("Go with A.")), at(21))
            .unwrap();
        assert_eq!(recorded.decision.decision.status, Status::Decided);
        assert_eq!(
            recorded
                .decision
                .decision
                .outcome
                .unwrap()
                .recorded_by_agent,
            None
        );
        // And confirming what it runs is a person's too.
        let error = refused(
            register.confirm_plan(
                &tool("sam"),
                &id,
                ConfirmPlanRequest {
                    expected_version: recorded.decision.decision.version,
                },
                at(22),
            ),
            ErrorCode::NotAllowed,
        );
        assert!(refused_as_an_agent(&error));
    }
}

#[test]
fn should_let_an_agents_token_file_and_describe_a_decision() {
    let register = team();
    let agent = tool("ana");
    let filed = register
        .file_decision(
            &agent,
            FileDecisionRequest {
                key: key("key-agent-0000"),
                filing: filing(),
                thread: Some(thread("t-agent")),
                moved: None,
            },
            at(0),
        )
        .unwrap()
        .decision;
    let id = filed.decision.id.clone();
    assert_eq!(filed.decision.filed_by.thread, Some(thread("t-agent")));

    let with_option = register
        .add_option(
            &agent,
            &id,
            AddOptionRequest {
                expected_version: filed.decision.version,
                option: option("C"),
            },
            at(1),
        )
        .unwrap()
        .decision;
    assert_eq!(with_option.decision.options.len(), 3);
    let linked = register
        .add_link(
            &agent,
            &id,
            AddLinkRequest {
                expected_version: with_option.decision.version,
                link: NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7)),
            },
            at(2),
        )
        .unwrap();
    register
        .add_comment(
            &agent,
            &id,
            AddCommentRequest {
                kind: Default::default(),
                text: "Measured: 40 ms.".to_owned(),
            },
            at(3),
        )
        .unwrap();
    // A reply to a question is the grader's to give; the question is not.
    let reply = register
        .add_comment(
            &agent,
            &id,
            AddCommentRequest {
                kind: CommentKind::Reply,
                text: "Two callers, both in the wallet.".to_owned(),
            },
            at(3),
        )
        .unwrap();
    assert_eq!(reply.event.detail.unwrap()["kind"], "reply");
    refused(
        register.add_comment(
            &agent,
            &id,
            AddCommentRequest {
                kind: CommentKind::Question,
                text: "How many callers are there?".to_owned(),
            },
            at(3),
        ),
        ErrorCode::NotAllowed,
    );
    register
        .request_regrade(&agent, &id, RegradeRequest::default(), at(4))
        .unwrap();
    let found = register
        .find_decisions(
            &agent,
            FindDecisionsQuery {
                text: "host".to_owned(),
                ..FindDecisionsQuery::default()
            },
            at(5),
        )
        .unwrap();
    assert_eq!(found.decisions.len(), 1);
    // It may take the grading job its filing queued, as a headless runner
    // would, and hand the grading in.
    let graded = grade(&register, &agent, &id, 6);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    assert!(graded.decision.version > linked.decision.decision.version);
}

#[test]
fn should_keep_the_decider_and_the_importance_from_an_agents_token() {
    let register = team();
    let waiting = filed_and_graded(&register, "host", filing());
    let id = waiting.decision.id.clone();
    let update = |changes: Vec<FieldChange>| UpdateDecisionRequest {
        expected_version: waiting.decision.version,
        changes,
    };
    // sam is the decider, who alone may hand a decision on or set its
    // level by hand. From sam's agent token both are refused, and nothing
    // else in the same request is applied.
    for change in [
        FieldChange::Decider(login("ana")),
        FieldChange::Level(Some(Level::Critical)),
        FieldChange::Level(None),
    ] {
        let error = refused(
            register.update_decision(
                &tool("sam"),
                &id,
                update(vec![FieldChange::Area(Some("deploy".to_owned())), change]),
                at(20),
            ),
            ErrorCode::NotAllowed,
        );
        assert!(refused_as_an_agent(&error), "{error:?}");
    }
    let held = register
        .read_decision(&tool("sam"), &id, at(20))
        .unwrap()
        .decision
        .decision;
    assert_eq!(held.area, None);
    assert_eq!(held.decider, login("sam"));
    assert_eq!(held.importance.overridden, None);

    // The other fields are open to it.
    let changed = register
        .update_decision(
            &tool("sam"),
            &id,
            update(vec![FieldChange::Area(Some("deploy".to_owned()))]),
            at(21),
        )
        .unwrap();
    assert_eq!(changed.decision.decision.area.as_deref(), Some("deploy"));
    // From sam's own computer the decider changes hands.
    let handed = register
        .update_decision(
            &mac("sam"),
            &id,
            UpdateDecisionRequest {
                expected_version: changed.decision.decision.version,
                changes: vec![FieldChange::Decider(login("ana"))],
            },
            at(22),
        )
        .unwrap();
    assert_eq!(handed.decision.decision.decider, login("ana"));
}

#[test]
fn should_know_an_agents_device_by_its_token_and_show_its_kind() {
    let register = team();
    // An operator makes one, and so can a person signed in through a
    // browser, by asking for the kind.
    let made = register
        .operator_create_device(
            &login("ana"),
            "decide on Ana's Mac",
            DeviceKind::Agent,
            at(0),
        )
        .unwrap();
    assert_eq!(made.device.kind, DeviceKind::Agent);
    let asked = register
        .create_device(
            &person("ana"),
            CreateDeviceRequest {
                name: "decide on Ana's laptop".to_owned(),
                kind: DeviceKind::Agent,
            },
            at(0),
        )
        .unwrap();
    assert_eq!(asked.device.kind, DeviceKind::Agent);
    let own = register
        .operator_create_device(&login("ana"), "Ana's Mac", DeviceKind::Person, at(0))
        .unwrap();
    assert_eq!(own.device.kind, DeviceKind::Person);

    let agent = register
        .authenticate_token(made.token.expose(), at(1))
        .unwrap();
    assert!(agent.is_agent());
    assert_eq!(agent.kind, DeviceKind::Agent);
    let me = register.who_am_i(&agent).unwrap();
    assert_eq!(me.device.unwrap().kind, DeviceKind::Agent);
    let person_caller = register
        .authenticate_token(own.token.expose(), at(1))
        .unwrap();
    assert!(!person_caller.is_agent());
    assert_eq!(
        register
            .who_am_i(&person_caller)
            .unwrap()
            .device
            .unwrap()
            .kind,
        DeviceKind::Person
    );

    // The list a person reads says which is which. The agent's token
    // cannot read it, make a device, or revoke one.
    let kinds: Vec<DeviceKind> = register
        .list_devices(&person("ana"), ListDevicesQuery::default())
        .unwrap()
        .devices
        .iter()
        .map(|device| device.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![DeviceKind::Agent, DeviceKind::Agent, DeviceKind::Person]
    );
    refused(
        register.list_devices(&agent, ListDevicesQuery::default()),
        ErrorCode::NotAllowed,
    );
    refused(
        register.revoke_device(&agent, &own.device.id, at(2)),
        ErrorCode::NotAllowed,
    );
    assert!(
        register
            .authenticate_token(own.token.expose(), at(3))
            .is_some()
    );
}

#[test]
fn should_let_an_agent_record_its_persons_answer_on_a_local_decision_with_their_words() {
    // The tool calls the engine directly for local decisions, as an
    // agent's device: the same table holds there.
    let register = local();
    let agent = tool("sam");
    let filed = register
        .file_decision(
            &agent,
            FileDecisionRequest {
                key: key("key-local-0000"),
                filing: local_filing(),
                thread: Some(thread("t-agent")),
                moved: None,
            },
            at(0),
        )
        .unwrap()
        .decision;
    let id = filed.decision.id.clone();
    assert_eq!(id, did("L-1"));
    let graded = grade(&register, &agent, &id, 5);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    let outcome = |said: Option<&str>| RecordOutcomeRequest {
        expected_version: graded.decision.version,
        answer: Answer::option(option_id("A")),
        note: None,
        person_said: said.map(str::to_owned),
        thread: Some(thread("t-agent")),
        trusted_grading: false,
    };
    // Without the person's words, or with none in them, nothing is kept.
    for said in [None, Some("   ")] {
        let error = refused(
            register.record_outcome(&agent, &id, outcome(said), at(6)),
            ErrorCode::InvalidInput,
        );
        assert_eq!(error.problems[0].field, "personSaid");
    }
    // Putting it aside stays the person's.
    let error = refused(
        register.defer(
            &agent,
            &id,
            DeferRequest {
                expected_version: graded.decision.version,
                until: DeferUntil::Event {
                    name: "the release".to_owned(),
                },
            },
            at(6),
        ),
        ErrorCode::NotAllowed,
    );
    assert!(refused_as_an_agent(&error));
    // Another person's agent is not the decider's.
    refused(
        register.record_outcome(&tool("ana"), &id, outcome(Some("A")), at(6)),
        ErrorCode::NotTheDecider,
    );
    // An old version is a conflict, as for every edit.
    let stale = RecordOutcomeRequest {
        expected_version: graded.decision.version - 1,
        ..outcome(Some("A"))
    };
    refused(
        register.record_outcome(&agent, &id, stale, at(6)),
        ErrorCode::VersionConflict,
    );

    let recorded = register
        .record_outcome(&agent, &id, outcome(Some("  L-1 A, go ahead. ")), at(7))
        .unwrap();
    let held = recorded.decision.decision;
    assert_eq!(held.status, Status::Decided);
    assert_eq!(held.version, graded.decision.version + 1);
    let kept = held.outcome.clone().unwrap();
    assert_eq!(kept.answer, Answer::option(option_id("A")));
    assert_eq!(kept.decided_by, login("sam"));
    let mark = kept.recorded_by_agent.unwrap();
    assert_eq!(mark.person_said, "L-1 A, go ahead.");
    assert_eq!(mark.thread, Some(thread("t-agent")));
    assert_eq!(mark.computer.as_deref(), Some("sam's tool-sam"));
    // The history says an agent recorded it, and keeps the words.
    let events = register
        .list_events(
            &agent,
            ListEventsQuery {
                decision: Some(id.clone()),
                ..Default::default()
            },
        )
        .unwrap()
        .items;
    let answered = events
        .iter()
        .find(|entry| entry.event.summary.starts_with("Answered"))
        .unwrap();
    assert_eq!(
        answered.event.summary,
        "Answered: option A, \"Option A\", recorded by an agent on sam's tool-sam."
    );
    assert_eq!(
        answered.event.detail.as_ref().unwrap()["recordedByAgent"]["personSaid"],
        "L-1 A, go ahead."
    );
    // It is answered once: a second record is refused.
    let again = RecordOutcomeRequest {
        expected_version: held.version,
        ..outcome(Some("B then."))
    };
    refused(
        register.record_outcome(&agent, &id, again, at(8)),
        ErrorCode::InvalidTransition,
    );
    // What the answer planned is not the agent's to let run; the person,
    // in the app on the same computer, confirms it.
    let confirm = ConfirmPlanRequest {
        expected_version: held.version,
    };
    let error = refused(
        register.confirm_plan(&agent, &id, confirm, at(9)),
        ErrorCode::NotAllowed,
    );
    assert!(refused_as_an_agent(&error));
    register
        .confirm_plan(&mac("sam"), &id, confirm, at(10))
        .unwrap();
}
