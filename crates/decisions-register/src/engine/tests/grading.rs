//! Grading: asking for one, jobs, what the grader sees, reports that are
//! refused, and the events that put a grading out of date without ever
//! queueing another.

use decisions_core::Level;
use decisions_core::api::{
    CancelGradingRequest, ClaimRequest, CompleteJobRequest, ErrorCode, FailRequest,
    FileDecisionRequest, ListJobsQuery, PullRequestReport, RegradeRequest,
    ReportPullRequestsRequest, SubmitGradingRequest, UpdateDecisionRequest,
};
use decisions_core::decision::{OptionEffort, OptionSource, ReadAt};
use decisions_core::edit::FieldChange;
use decisions_core::event::EventKind;
use decisions_core::grading::{
    GraderTier, GradingDepth, GradingEffort, OptionGrade, ProposedOption, StaleReason,
};
use decisions_core::ids::DecisionId;
use decisions_core::job::{GradingJob, JobState};
use decisions_core::link::{LinkTarget, NewLink, PullRequestState};
use decisions_core::status::Status;
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Register, rows};

/// A filing that blocks pull request 5 and read it at head `a`.
fn reading_filing() -> decisions_core::NewDecision {
    let mut filing = filing();
    filing.links = vec![NewLink::blocks(LinkTarget::pull_request(
        repo("dashpay/platform"),
        5,
    ))];
    filing.read_at = vec![ReadAt::PullRequest {
        repo: repo("dashpay/platform"),
        number: 5,
        head: sha('a'),
    }];
    filing
}

fn report(
    register: &Register,
    state: PullRequestState,
    head: char,
    seen_at: i64,
    now: i64,
) -> Vec<DecisionId> {
    register
        .report_pull_requests(
            &mac("bob"),
            ReportPullRequestsRequest {
                pull_requests: vec![PullRequestReport {
                    repo: repo("dashpay/platform"),
                    number: 5,
                    state,
                    head: Some(sha(head)),
                    observed_at: at(seen_at),
                }],
            },
            at(now),
        )
        .unwrap()
        .changed
}

fn jobs(register: &Register) -> Vec<GradingJob> {
    jobs_of(register, "ana")
}

/// Every grading job that is for the computers of `name`, in any state.
fn jobs_of(register: &Register, name: &str) -> Vec<GradingJob> {
    register
        .list_jobs(
            &mac(name),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(0),
        )
        .unwrap()
        .jobs
}

fn unfinished(register: &Register) -> usize {
    jobs(register)
        .iter()
        .filter(|job| !job.is_finished())
        .count()
}

/// Asks for a grading of `decision` as `ana`, whose computer then runs it,
/// and returns the job.
fn ask(register: &Register, decision: &DecisionId, minute: i64) -> GradingJob {
    register
        .request_regrade(
            &person("ana"),
            decision,
            RegradeRequest::default(),
            at(minute),
        )
        .unwrap()
        .job
}

/// The summaries of the decision's "grading asked for" lines, newest first.
fn requests(register: &Register, decision: &DecisionId) -> Vec<String> {
    register
        .list_events(
            &person("sam"),
            decisions_core::api::ListEventsQuery {
                decision: Some(decision.clone()),
                kind: Some(EventKind::GradingRequested),
                ..Default::default()
            },
        )
        .unwrap()
        .items
        .into_iter()
        .map(|item| item.event.summary)
        .collect()
}

#[test]
fn should_hand_a_filed_decision_to_its_decider_without_grading_it() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    assert_eq!(filed.decision.status, Status::NeedsYou);
    assert!(filed.decision.grading.is_none());
    assert!(filed.stale.is_empty());
    assert!(jobs(&register).is_empty());
    assert!(requests(&register, &id).is_empty());
    // Its decider can answer it as it was filed.
    let actions = decide(&register, &filed, "A", 1);
    assert!(actions.iter().all(|action| action.decision == id));
    assert!(jobs(&register).is_empty());
}

#[test]
fn should_queue_a_grading_only_when_asked_and_leave_the_decision_with_its_decider() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let asked = register
        .request_regrade(
            &person("bob"),
            &id,
            RegradeRequest {
                reason: Some("The costs look off.".to_owned()),
            },
            at(1),
        )
        .unwrap();
    assert_eq!(asked.job.id.as_str(), "j_1");
    assert_eq!(asked.job.state, JobState::Queued);
    assert_eq!(asked.decision.decision.status, Status::NeedsYou);
    assert_eq!(
        requests(&register, &id),
        vec!["Asked for a grading. The costs look off.".to_owned()]
    );
    // Its decider can still answer while it is graded, and the answer
    // cancels the job.
    decide(&register, &asked.decision, "A", 2);
    let job = jobs_of(&register, "bob").remove(0);
    assert!(matches!(job.state, JobState::Cancelled { .. }));
    assert_eq!(unfinished(&register), 0);
}

#[test]
fn should_give_the_job_to_the_computers_of_whoever_asks() {
    let register = team();
    // ana filed it and sam decides it; bob is neither, and asks.
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let asked = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    assert_eq!(asked.job.run_by, login("bob"));
    // Nobody else's computer is offered it, or may take it.
    assert!(jobs(&register).is_empty());
    assert!(jobs_of(&register, "sam").is_empty());
    refused(
        register.claim_job(&mac("ana"), &asked.job.id, ClaimRequest::default(), at(2)),
        ErrorCode::NotAllowed,
    );
    // bob's computer grades it, and the grading says so.
    let graded = grade(&register, &mac("bob"), &id, 3);
    let by = graded
        .decision
        .grading
        .as_ref()
        .and_then(|grading| grading.graded_by.clone())
        .expect("the grading says who handed it in");
    assert_eq!(by.login, login("bob"));
    assert_eq!(by.computer.as_deref(), Some("bob's mac-bob"));
    let history = register
        .list_events(
            &person("sam"),
            decisions_core::api::ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::Graded),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        history.items[0]
            .event
            .summary
            .contains("effort, on bob's mac-bob."),
        "{}",
        history.items[0].event.summary
    );
}

#[test]
fn should_move_a_waiting_job_to_the_next_asker_and_leave_a_grading_in_progress_alone() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    // ana asks, and her computer never takes the job.
    let first = ask(&register, &id, 1);
    assert_eq!(first.run_by, login("ana"));
    // sam asks: the job that waited for ana's computer is replaced by one
    // for his, and the history says he asked.
    let second = register
        .request_regrade(&person("sam"), &id, RegradeRequest::default(), at(2))
        .unwrap()
        .job;
    assert_ne!(second.id, first.id);
    assert_eq!(second.run_by, login("sam"));
    assert_eq!(second.state, JobState::Queued);
    let old = jobs(&register).remove(0);
    assert_eq!(old.id, first.id);
    assert!(matches!(old.state, JobState::Cancelled { .. }));
    assert_eq!(requests(&register, &id).len(), 2);
    // His computer takes it. While it grades, another ask gets that job
    // back, whoever asks: a grading being made is never thrown away.
    register
        .claim_job(
            &mac("sam"),
            &second.id,
            ClaimRequest {
                lease_seconds: Some(600),
            },
            at(3),
        )
        .unwrap();
    let meanwhile = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(4))
        .unwrap()
        .job;
    assert_eq!(meanwhile.id, second.id);
    assert_eq!(meanwhile.run_by, login("sam"));
    assert_eq!(requests(&register, &id).len(), 2);
    // Its hold ran out with nothing handed in: the next asker gets a job
    // of their own.
    let third = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(20))
        .unwrap()
        .job;
    assert_ne!(third.id, second.id);
    assert_eq!(third.run_by, login("bob"));
    assert_eq!(requests(&register, &id).len(), 3);
    // Never more than one unfinished job, whoever it is for.
    let unfinished_of = |name: &str| {
        jobs_of(&register, name)
            .iter()
            .filter(|job| !job.is_finished())
            .count()
    };
    assert_eq!(unfinished_of("ana"), 0);
    assert_eq!(unfinished_of("sam"), 0);
    assert_eq!(unfinished_of("bob"), 1);
}

/// Cancels the grading of `decision` that waits, as `caller`.
fn cancel(
    register: &Register,
    caller: &crate::Caller,
    decision: &DecisionId,
    minute: i64,
) -> Result<decisions_core::api::DecisionResponse, decisions_core::api::ApiError> {
    register.cancel_grading(
        caller,
        decision,
        CancelGradingRequest::default(),
        at(minute),
    )
}

/// The decision's history lines that say a grading was cancelled.
fn cancellations(register: &Register, decision: &DecisionId) -> Vec<decisions_core::event::Event> {
    register
        .list_events(
            &person("sam"),
            decisions_core::api::ListEventsQuery {
                decision: Some(decision.clone()),
                ..Default::default()
            },
        )
        .unwrap()
        .items
        .into_iter()
        .map(|entry| entry.event)
        .filter(decisions_core::event::Event::is_grading_cancelled)
        .collect()
}

#[test]
fn should_cancel_a_grading_that_waits_so_no_computer_takes_it() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let job = ask(&register, &id, 1);
    // ana asked, and changes her mind before her computer took it.
    let cancelled = register
        .cancel_grading(
            &person("ana"),
            &id,
            CancelGradingRequest {
                reason: Some("  Not worth a grading.  ".to_owned()),
            },
            at(2),
        )
        .unwrap();
    // The decision is as it was: still with its decider, still ungraded.
    assert_eq!(cancelled.decision.decision.status, Status::NeedsYou);
    assert!(cancelled.decision.decision.grading.is_none());
    assert_eq!(cancelled.decision.decision.version, filed.decision.version);
    let held = jobs(&register).remove(0);
    assert_eq!(held.id, job.id);
    assert_eq!(
        held.state,
        JobState::Cancelled {
            reason: "ana cancelled the grading.".to_owned()
        }
    );
    // Her computer is offered nothing, and cannot take it.
    assert!(
        register
            .list_jobs(&mac("ana"), ListJobsQuery::default(), at(3))
            .unwrap()
            .jobs
            .is_empty()
    );
    assert!(
        register
            .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(3))
            .is_err()
    );
    // The history says who cancelled it and why, in a kind every client
    // can read.
    let lines = cancellations(&register, &id);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, EventKind::StatusChanged);
    assert_eq!(lines[0].who.login, login("ana"));
    assert_eq!(
        lines[0].summary,
        "Cancelled the grading that was asked for. Not worth a grading."
    );
    assert_eq!(
        lines[0].detail,
        Some(serde_json::json!({ "gradingCancelled": true, "reason": "Not worth a grading." }))
    );
    // Nothing is left to cancel.
    let again = refused(
        cancel(&register, &person("ana"), &id, 4),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        again.message,
        format!("No grading of {id} is waiting, so there is none to cancel.")
    );
    // Asking again queues a new job.
    let second = ask(&register, &id, 5);
    assert_ne!(second.id, job.id);
    assert_eq!(second.state, JobState::Queued);
}

#[test]
fn should_let_only_the_asker_and_the_decider_cancel_a_waiting_grading() {
    let register = team();
    // ana filed it, sam decides it, and bob asked for the grading.
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let asked = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(1))
        .unwrap()
        .job;
    // ana is neither the asker nor the decider.
    let error = refused(
        cancel(&register, &person("ana"), &id, 2),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        format!(
            "The grading of {id} waits for a computer of bob. Only bob or the decider, sam, can cancel it."
        )
    );
    assert_eq!(unfinished_for(&register, "bob"), 1);
    // The decider can, though the job is for bob's computers.
    cancel(&register, &person("sam"), &id, 3).unwrap();
    assert_eq!(unfinished_for(&register, "bob"), 0);
    assert_eq!(cancellations(&register, &id)[0].who.login, login("sam"));
    // And so can the asker, from an agent's tool as well as in person.
    let again = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(4))
        .unwrap()
        .job;
    assert_ne!(again.id, asked.id);
    let tool = on("bob", "tool-bob").with_kind(decisions_core::api::DeviceKind::Agent);
    cancel(&register, &tool, &id, 5).unwrap();
    assert_eq!(unfinished_for(&register, "bob"), 0);
    assert_eq!(cancellations(&register, &id).len(), 2);
}

#[test]
fn should_leave_a_grading_in_progress_alone_and_cancel_one_that_failed_or_ran_out() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let job = ask(&register, &id, 1);
    register
        .claim_job(
            &mac("ana"),
            &job.id,
            ClaimRequest {
                lease_seconds: Some(600),
            },
            at(2),
        )
        .unwrap();
    // Her computer is grading it: a grading being made is never thrown
    // away, by her or by the decider.
    for who in ["ana", "sam"] {
        let error = refused(
            cancel(&register, &person(who), &id, 3),
            ErrorCode::InvalidTransition,
        );
        assert_eq!(
            error.message,
            format!(
                "A computer of ana is grading {id} now, so it is not cancelled. Its grading arrives when it is done."
            )
        );
    }
    assert!(cancellations(&register, &id).is_empty());
    // Its hold ran out with nothing handed in: it waits again, and can be
    // cancelled.
    cancel(&register, &person("ana"), &id, 20).unwrap();
    assert_eq!(unfinished(&register), 0);
    // A job that failed waits too.
    let second = ask(&register, &id, 21);
    register
        .claim_job(&mac("ana"), &second.id, ClaimRequest::default(), at(22))
        .unwrap();
    register
        .fail_job(
            &mac("ana"),
            &second.id,
            FailRequest {
                error: "The grading thread stopped.".to_owned(),
            },
            at(23),
        )
        .unwrap();
    cancel(&register, &person("ana"), &id, 24).unwrap();
    assert_eq!(unfinished(&register), 0);
    assert_eq!(cancellations(&register, &id).len(), 2);
}

#[test]
fn should_refuse_to_cancel_where_no_grading_waits_or_the_reason_is_too_long() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    // Nothing was asked for.
    refused(
        cancel(&register, &person("sam"), &id, 1),
        ErrorCode::InvalidTransition,
    );
    // A decision that does not exist.
    refused(
        cancel(&register, &person("sam"), &"D-99".parse().unwrap(), 1),
        ErrorCode::NotFound,
    );
    // A reason too long for a history line cancels nothing.
    ask(&register, &id, 2);
    refused(
        register.cancel_grading(
            &person("ana"),
            &id,
            CancelGradingRequest {
                reason: Some("x".repeat(decisions_core::limits::MAX_SHORT_REASON_CHARS + 1)),
            },
            at(3),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(unfinished(&register), 1);
    // A grading that arrived leaves nothing waiting either.
    grade(&register, &mac("ana"), &id, 4);
    refused(
        cancel(&register, &person("ana"), &id, 5),
        ErrorCode::InvalidTransition,
    );
}

/// How many unfinished grading jobs are for the computers of `name`.
fn unfinished_for(register: &Register, name: &str) -> usize {
    jobs_of(register, name)
        .iter()
        .filter(|job| !job.is_finished())
        .count()
}

#[test]
fn should_queue_a_new_job_when_a_grading_is_asked_for_after_one_failed() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let first = ask(&register, &id, 1);
    register
        .claim_job(&mac("ana"), &first.id, ClaimRequest::default(), at(2))
        .unwrap();
    register
        .fail_job(
            &mac("ana"),
            &first.id,
            FailRequest {
                error: "The grading thread stopped.".to_owned(),
            },
            at(3),
        )
        .unwrap();
    // Asked again: the failed job is cancelled and a fresh one queued, so a
    // computer that gave up on the old one takes the new one.
    let second = ask(&register, &id, 4);
    assert_ne!(second.id, first.id);
    assert_eq!(second.state, JobState::Queued);
    assert_eq!(second.attempts, 0);
    let all = jobs(&register);
    let old = all.iter().find(|job| job.id == first.id).unwrap();
    assert!(matches!(old.state, JobState::Cancelled { .. }));
    assert_eq!(unfinished(&register), 1);
    assert_eq!(
        requests(&register, &id),
        vec![
            "Asked for a grading.".to_owned(),
            "Asked for a grading.".to_owned()
        ]
    );
    // A job that is queued or held is still the answer, with no new line.
    assert_eq!(ask(&register, &id, 5).id, second.id);
    register
        .claim_job(&mac("ana"), &second.id, ClaimRequest::default(), at(6))
        .unwrap();
    assert_eq!(ask(&register, &id, 7).id, second.id);
    assert_eq!(requests(&register, &id).len(), 2);
}

#[test]
fn should_refuse_a_grading_of_a_decision_put_aside() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    register
        .defer(
            &person("sam"),
            &id,
            decisions_core::api::DeferRequest {
                expected_version: filed.decision.version,
                until: decisions_core::status::DeferUntil::Event {
                    name: "the 5.2 release".to_owned(),
                },
            },
            at(1),
        )
        .unwrap();
    let error = refused(
        register.request_regrade(&person("sam"), &id, RegradeRequest::default(), at(2)),
        ErrorCode::InvalidTransition,
    );
    assert!(error.message.contains("put aside"), "{}", error.message);
    assert!(jobs(&register).is_empty());
    assert!(requests(&register, &id).is_empty());
}

#[test]
fn should_show_the_grading_out_of_date_when_a_pull_request_it_read_moves() {
    let register = team();
    let graded = filed_and_graded(&register, "host", reading_filing());
    let id = graded.decision.id.clone();

    // Seen at the head the grading read: noted, and nothing follows.
    assert_eq!(
        report(&register, PullRequestState::Open, 'a', 20, 20),
        vec![id.clone()]
    );
    let same = register.read_decision(&person("sam"), &id, at(21)).unwrap();
    assert_eq!(same.decision.decision.status, Status::NeedsYou);
    // Noting what an app saw is not an edit.
    assert_eq!(same.decision.decision.version, graded.decision.version);
    // The same report again is not news.
    assert!(report(&register, PullRequestState::Open, 'a', 22, 22).is_empty());

    // The head moves: the grading is out of date, and says so. The
    // decision stays with its decider and nothing is queued.
    assert_eq!(
        report(&register, PullRequestState::Open, 'b', 30, 30),
        vec![id.clone()]
    );
    let moved = register.read_decision(&person("sam"), &id, at(31)).unwrap();
    assert_eq!(moved.decision.decision.status, Status::NeedsYou);
    assert_eq!(
        moved.decision.stale,
        vec![StaleReason::PullRequestMoved {
            repo: repo("dashpay/platform"),
            number: 5,
            head: sha('b'),
        }]
    );
    assert_eq!(unfinished(&register), 0);

    // A report from an app that is behind does not turn the clock back.
    assert!(report(&register, PullRequestState::Open, 'c', 25, 32).is_empty());
    assert!(report(&register, PullRequestState::Open, 'b', 33, 33).is_empty());
    assert_eq!(unfinished(&register), 0);
    assert_eq!(jobs(&register).len(), 1);

    // Asked for, the new grading reads the new head.
    let regraded = grade(&register, &mac("ana"), &id, 40);
    assert_eq!(regraded.decision.status, Status::NeedsYou);
    assert_eq!(
        regraded.decision.read_at,
        vec![ReadAt::PullRequest {
            repo: repo("dashpay/platform"),
            number: 5,
            head: sha('b'),
        }]
    );
    assert!(regraded.stale.is_empty());
    assert_eq!(
        requests(&register, &id),
        vec![
            "Asked for it to be graded again.".to_owned(),
            "Asked for a grading.".to_owned()
        ]
    );
    // Both gradings are kept, and the decision points at the newer one.
    let store = register.lock();
    assert_eq!(
        rows::grading_numbers(&store.conn, &id).unwrap(),
        (2, Some(2))
    );
    drop(store);
    let export = register.operator_export(at(41)).unwrap();
    assert_eq!(export.gradings.len(), 2);
    assert_eq!(export.gradings[0].grading.graded_at, at(10));
    assert_eq!(export.gradings[1].grading.graded_at, at(40));
    assert_eq!(
        regraded
            .decision
            .grading
            .as_ref()
            .map(|grading| grading.graded_at),
        Some(at(40))
    );
}

#[test]
fn should_queue_nothing_when_a_pull_request_merges() {
    let register = team();
    let reading = filed_and_graded(&register, "reads", reading_filing());
    // A second decision only blocks the pull request; its grading read
    // nothing of it.
    let mut blocking = filing();
    blocking.links = vec![NewLink::blocks(LinkTarget::pull_request(
        repo("dashpay/platform"),
        5,
    ))];
    let blocking = filed_and_graded(&register, "blocks", blocking);

    let changed = report(&register, PullRequestState::Merged, 'a', 20, 20);
    assert_eq!(
        changed,
        vec![reading.decision.id.clone(), blocking.decision.id.clone()]
    );
    let reading = register
        .read_decision(&person("sam"), &reading.decision.id, at(21))
        .unwrap();
    assert_eq!(reading.decision.decision.status, Status::NeedsYou);
    let blocking = register
        .read_decision(&person("sam"), &blocking.decision.id, at(21))
        .unwrap();
    assert_eq!(blocking.decision.decision.status, Status::NeedsYou);
    // The merged pull request no longer waits on anything.
    assert_eq!(blocking.decision.frees.pull_requests, 0);
    assert_eq!(unfinished(&register), 0);
}

#[test]
fn should_keep_a_grading_that_read_something_else_and_show_it_out_of_date() {
    let register = team();
    let mut filing = filing();
    filing.read_at = vec![ReadAt::Commit {
        repo: repo("dashpay/platform"),
        commit: sha('a'),
    }];
    let filed = file(&register, &mac("ana"), "host", filing, 0);
    let id = filed.decision.id.clone();
    let job = ask(&register, &id, 1);
    register
        .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(1))
        .unwrap();
    let done = register
        .complete_job(
            &mac("ana"),
            &job.id,
            CompleteJobRequest {
                report: report_for(&filed.decision),
                model: "claude-fable-5-2".to_owned(),
                // Not what the job said to read.
                read_at: Vec::new(),
                thread: thread("t-grader"),
            },
            at(5),
        )
        .unwrap();
    assert!(matches!(done.job.state, JobState::Done { .. }));
    // The grading is kept and shown as out of date; the decision stays
    // with its decider.
    assert!(done.decision.decision.grading.is_some());
    assert_eq!(done.decision.decision.status, Status::NeedsYou);
    assert_eq!(done.decision.stale, vec![StaleReason::ReadAtChanged]);
    // Nothing is queued again.
    assert_eq!(unfinished(&register), 0);
    assert_eq!(jobs(&register).len(), 1);
    let regraded = grade(&register, &mac("ana"), &id, 10);
    assert_eq!(regraded.decision.status, Status::NeedsYou);
    assert!(regraded.stale.is_empty());
}

#[test]
fn should_refuse_a_report_that_does_not_cover_the_decision_and_keep_the_job_held() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let job = ask(&register, &filed.decision.id, 0);
    register
        .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(1))
        .unwrap();
    let mut report = report_for(&filed.decision);
    report.grades.pop();
    let complete = |report| CompleteJobRequest {
        report,
        model: "claude-fable-5-2".to_owned(),
        read_at: Vec::new(),
        thread: thread("t-grader"),
    };
    let error = refused(
        register.complete_job(&mac("ana"), &job.id, complete(report), at(2)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].message, "Option B has no grade.");
    // Nothing was kept, and the job is still the computer's.
    let held = jobs(&register).remove(0);
    assert!(matches!(held.state, JobState::Claimed { .. }));
    assert!(
        register
            .read_decision(&person("sam"), &filed.decision.id, at(3))
            .unwrap()
            .decision
            .decision
            .grading
            .is_none()
    );
    // The computer says it failed, and tries again.
    let failed = register
        .fail_job(
            &mac("ana"),
            &job.id,
            FailRequest {
                error: "The grader left an option out.".to_owned(),
            },
            at(4),
        )
        .unwrap();
    assert!(matches!(failed.job.state, JobState::Failed { .. }));
    let retried = register
        .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(5))
        .unwrap();
    assert_eq!(retried.job.attempts, 2);
    let done = register
        .complete_job(
            &mac("ana"),
            &job.id,
            complete(report_for(&filed.decision)),
            at(6),
        )
        .unwrap();
    assert_eq!(done.decision.decision.status, Status::NeedsYou);
    // A finished job takes nothing more.
    refused(
        register.complete_job(
            &mac("ana"),
            &job.id,
            complete(report_for(&filed.decision)),
            at(7),
        ),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_put_the_options_a_grader_added_onto_the_decision() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let job = ask(&register, &filed.decision.id, 0);
    register
        .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(1))
        .unwrap();
    let mut report = report_for(&filed.decision);
    report.added_options.push(ProposedOption {
        id: option_id("C"),
        title: "Decide later".to_owned(),
        what_it_means: "Leave it as it is for now.".to_owned(),
        what_happens_next: "The decision is put aside.".to_owned(),
        effort: OptionEffort::None,
        can_be_undone: true,
    });
    report.grades.push(OptionGrade {
        option: option_id("C"),
        ..report.grades[0].clone()
    });
    let done = register
        .complete_job(
            &mac("ana"),
            &job.id,
            CompleteJobRequest {
                report,
                model: "claude-fable-5-2".to_owned(),
                read_at: Vec::new(),
                thread: thread("t-grader"),
            },
            at(2),
        )
        .unwrap();
    let added = done.decision.decision.option(&option_id("C")).unwrap();
    assert_eq!(added.source, OptionSource::Grader);
    assert_eq!(done.decision.decision.status, Status::NeedsYou);
    assert_eq!(done.decision.letters.len(), 3);
}

#[test]
fn should_take_a_grading_handed_in_without_a_job() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let hand_in = || SubmitGradingRequest {
        report: report_for(&filed.decision),
        model: "claude-fable-5-2".to_owned(),
        effort: GradingEffort::High,
        read_at: Vec::new(),
        thread: thread("t-by-hand"),
    };
    let mut nameless = hand_in();
    nameless.model = " ".to_owned();
    refused(
        register.submit_grading(&person("ana"), &id, nameless, at(1)),
        ErrorCode::InvalidInput,
    );
    ask(&register, &id, 1);
    // Anyone signed in may hand one in, not only its decider and whoever
    // filed it, and the grading says who did and from which computer.
    let graded = register
        .submit_grading(&mac("bob"), &id, hand_in(), at(2))
        .unwrap();
    assert_eq!(graded.decision.decision.status, Status::NeedsYou);
    let by = graded
        .decision
        .decision
        .grading
        .and_then(|grading| grading.graded_by)
        .expect("the grading says who handed it in");
    assert_eq!(by.login, login("bob"));
    assert_eq!(by.computer.as_deref(), Some("bob's mac-bob"));
    // The job that was asked for is no longer wanted.
    let job = jobs(&register).remove(0);
    assert!(matches!(job.state, JobState::Cancelled { .. }));
    assert_eq!(unfinished(&register), 0);
    // Handed in from a browser: the person, and no computer.
    let graded = register
        .submit_grading(&person("ana"), &id, hand_in(), at(3))
        .unwrap();
    let by = graded
        .decision
        .decision
        .grading
        .and_then(|grading| grading.graded_by)
        .expect("the grading says who handed it in");
    assert_eq!(by.login, login("ana"));
    assert_eq!(by.computer, None);
}

#[test]
fn should_keep_one_unfinished_job_however_often_a_regrade_is_asked_for() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let first = register
        .request_regrade(&person("ana"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    assert_eq!(first.job.id.as_str(), "j_1");
    // Asked again by the same person while it waits: the job that waits
    // is the answer, and the history does not say it twice.
    let waiting = register
        .request_regrade(&person("ana"), &id, RegradeRequest::default(), at(2))
        .unwrap();
    assert_eq!(waiting.job.id, first.job.id);
    assert_eq!(unfinished(&register), 1);
    assert_eq!(requests(&register, &id).len(), 1);

    let graded = grade(&register, &mac("ana"), &id, 5);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    let again = register
        .request_regrade(
            &person("ana"),
            &id,
            RegradeRequest {
                reason: Some("The benchmark was rerun.".to_owned()),
            },
            at(6),
        )
        .unwrap();
    assert_eq!(again.decision.decision.status, Status::NeedsYou);
    assert_eq!(again.job.id.as_str(), "j_2");
    assert_eq!(again.job.state, JobState::Queued);
    let once_more = register
        .request_regrade(&person("ana"), &id, RegradeRequest::default(), at(7))
        .unwrap();
    assert_eq!(once_more.job.id, again.job.id);
    assert_eq!(unfinished(&register), 1);
    assert_eq!(
        requests(&register, &id),
        vec![
            "Asked for it to be graded again. The benchmark was rerun.".to_owned(),
            "Asked for a grading.".to_owned()
        ]
    );

    // An answered decision is not graded again.
    let regraded = grade(&register, &mac("ana"), &id, 8);
    decide(&register, &regraded, "A", 9);
    refused(
        register.request_regrade(&person("sam"), &id, RegradeRequest::default(), at(10)),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(unfinished(&register), 0);
}

/// A filing that holds up two pull requests, so its level is High.
fn high_filing() -> decisions_core::NewDecision {
    let mut filing = filing();
    filing.links = [5, 6]
        .map(|number| NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), number)))
        .to_vec();
    filing
}

/// The grader and the effort of the decision's one unfinished job, asked
/// for now when it has none.
fn planned(register: &Register, decision: &DecisionId) -> (GraderTier, GradingEffort) {
    ask(register, decision, 0);
    let all = jobs(register);
    let job = all
        .iter()
        .find(|job| &job.decision == decision && !job.is_finished())
        .expect("the decision has a grading job waiting");
    (job.grader, job.effort)
}

#[test]
fn should_queue_each_job_with_the_grader_and_effort_its_decision_calls_for() {
    let register = team();
    let ana = mac("ana");
    // It holds up nothing, so it is Low: the standard model, at xhigh.
    let low = file(&register, &ana, "low", filing(), 0);
    assert_eq!(low.level, Level::Low);
    assert_eq!(
        planned(&register, &low.decision.id),
        (GraderTier::Standard, GradingEffort::Xhigh)
    );
    // The mark changes nothing below High.
    let mut marked = filing();
    marked.cannot_be_undone = true;
    let marked = file(&register, &ana, "marked", marked, 0);
    assert_eq!(
        planned(&register, &marked.decision.id),
        (GraderTier::Standard, GradingEffort::Xhigh)
    );
    // High: the top model, at high.
    let high = file(&register, &ana, "high", high_filing(), 0);
    assert_eq!(high.level, Level::High);
    assert_eq!(
        planned(&register, &high.decision.id),
        (GraderTier::Top, GradingEffort::High)
    );
    // High and it cannot be undone: the top model, at xhigh.
    let mut fees = high_filing();
    fees.cannot_be_undone = true;
    let fees = file(&register, &ana, "fees", fees, 0);
    assert_eq!(
        planned(&register, &fees.decision.id),
        (GraderTier::Top, GradingEffort::Xhigh)
    );
    // What the filer said about the grading wins over the level.
    let mut simple = high_filing();
    simple.cannot_be_undone = true;
    simple.grading_depth = GradingDepth::Simple;
    let simple = file(&register, &ana, "simple", simple, 0);
    assert_eq!(simple.level, Level::High);
    assert_eq!(simple.decision.grading_depth, GradingDepth::Simple);
    assert_eq!(
        planned(&register, &simple.decision.id),
        (GraderTier::Standard, GradingEffort::High)
    );
    let mut trivial = high_filing();
    trivial.grading_depth = GradingDepth::Trivial;
    let trivial = file(&register, &ana, "trivial", trivial, 0);
    assert_eq!(
        planned(&register, &trivial.decision.id),
        (GraderTier::Standard, GradingEffort::Medium)
    );
}

#[test]
fn should_plan_the_grading_again_when_a_computer_takes_the_job() {
    let register = team();
    let ana = mac("ana");
    let filed = file(&register, &ana, "host", high_filing(), 0);
    let id = filed.decision.id.clone();
    assert_eq!(
        planned(&register, &id),
        (GraderTier::Top, GradingEffort::High)
    );
    // A person says afterwards that it is simple to grade.
    let changed = register
        .update_decision(
            &ana,
            &id,
            UpdateDecisionRequest {
                expected_version: filed.decision.version,
                changes: vec![FieldChange::GradingDepth(GradingDepth::Simple)],
            },
            at(1),
        )
        .unwrap()
        .decision;
    assert_eq!(changed.decision.grading_depth, GradingDepth::Simple);
    let job = ask(&register, &id, 1);
    let claimed = register
        .claim_job(&ana, &job.id, ClaimRequest::default(), at(2))
        .unwrap();
    assert_eq!(claimed.job.grader, GraderTier::Standard);
    assert_eq!(claimed.job.effort, GradingEffort::High);
    assert_eq!(
        planned(&register, &id),
        (GraderTier::Standard, GradingEffort::High)
    );
    // The thread is running by now: renewing the lease keeps what it was
    // started with, whatever the decision says since.
    register
        .update_decision(
            &ana,
            &id,
            UpdateDecisionRequest {
                expected_version: changed.decision.version,
                changes: vec![FieldChange::GradingDepth(GradingDepth::Trivial)],
            },
            at(3),
        )
        .unwrap();
    let renewed = register
        .claim_job(&ana, &job.id, ClaimRequest::default(), at(4))
        .unwrap();
    assert_eq!(renewed.job.attempts, 1);
    assert_eq!(renewed.job.grader, GraderTier::Standard);
    assert_eq!(renewed.job.effort, GradingEffort::High);
    // The grading is kept at the effort it ran at.
    let held = register
        .read_decision(&ana, &id, at(5))
        .unwrap()
        .decision
        .decision;
    let done = register
        .complete_job(
            &ana,
            &job.id,
            CompleteJobRequest {
                report: report_for(&held),
                model: "claude-opus-5-5".to_owned(),
                read_at: claimed.input.read_at,
                thread: thread("t-grader"),
            },
            at(5),
        )
        .unwrap();
    let grading = done.decision.decision.grading.unwrap();
    assert_eq!(grading.model, "claude-opus-5-5");
    assert_eq!(grading.effort, GradingEffort::High);
}

#[test]
fn should_queue_nothing_when_a_decision_it_must_agree_with_is_answered() {
    let register = team();
    let first = filed_and_graded(&register, "one", filing());
    let mut second = filing();
    second.linked_decisions = vec![first.decision.id.clone()];
    let second = filed_and_graded(&register, "two", second);
    assert_eq!(second.decision.status, Status::NeedsYou);
    assert!(second.stale.is_empty());

    decide(&register, &first, "A", 20);
    let read = register
        .read_decision(&person("sam"), &second.decision.id, at(21))
        .unwrap()
        .decision;
    assert_eq!(read.decision.status, Status::NeedsYou);
    assert_eq!(unfinished(&register), 0);
    // Its grading stays, shown out of date until someone asks again.
    assert_eq!(
        read.stale,
        vec![StaleReason::LinkedDecisionAnswered {
            decision: first.decision.id.clone()
        }]
    );
}

#[test]
fn should_never_show_the_grader_the_authors_pick() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let job = ask(&register, &filed.decision.id, 0);
    let claimed = register
        .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(1))
        .unwrap();
    let json = serde_json::to_string(&claimed).unwrap();
    assert!(!json.contains("authorPick"), "{json}");
    assert!(!json.contains("A is the least to operate."), "{json}");
    assert_eq!(claimed.input.options.len(), 2);
    assert_eq!(claimed.job.attempts, 1);
}

#[test]
fn should_hold_at_most_two_gradings_on_one_computer() {
    let register = team();
    for name in ["one", "two", "three"] {
        let filed = register
            .file_decision(
                &mac("ana"),
                FileDecisionRequest {
                    key: key(&format!("key-{name}-0000")),
                    filing: filing(),
                    thread: None,
                    moved: None,
                },
                at(0),
            )
            .unwrap();
        ask(&register, &filed.decision.decision.id, 0);
    }
    let offered = register
        .list_jobs(&mac("ana"), ListJobsQuery::default(), at(1))
        .unwrap()
        .jobs;
    assert_eq!(offered.len(), 2);
    let all = jobs(&register);
    for job in &all[..2] {
        register
            .claim_job(&mac("ana"), &job.id, ClaimRequest::default(), at(1))
            .unwrap();
    }
    refused(
        register.claim_job(&mac("ana"), &all[2].id, ClaimRequest::default(), at(2)),
        ErrorCode::InvalidTransition,
    );
    assert!(
        register
            .list_jobs(&mac("ana"), ListJobsQuery::default(), at(2))
            .unwrap()
            .jobs
            .is_empty()
    );
    // Renewing one it holds is not a third, and another of her computers
    // has room.
    let renewed = register
        .claim_job(&mac("ana"), &all[0].id, ClaimRequest::default(), at(3))
        .unwrap();
    assert_eq!(renewed.job.attempts, 1);
    register
        .claim_job(
            &on("ana", "laptop"),
            &all[2].id,
            ClaimRequest::default(),
            at(3),
        )
        .unwrap();
    // Another person's computer may not take her jobs at all.
    refused(
        register.claim_job(&mac("bob"), &all[1].id, ClaimRequest::default(), at(4)),
        ErrorCode::NotAllowed,
    );
    // And a browser takes no work.
    refused(
        register.claim_job(&person("ana"), &all[1].id, ClaimRequest::default(), at(4)),
        ErrorCode::NotAllowed,
    );
}
