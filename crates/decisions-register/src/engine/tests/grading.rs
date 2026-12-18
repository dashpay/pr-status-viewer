//! Grading: jobs, what the grader sees, reports that are refused, and the
//! events that send a decision to be graded again.

use decisions_core::Level;
use decisions_core::api::{
    ClaimRequest, CompleteJobRequest, ErrorCode, FailRequest, FileDecisionRequest, ListJobsQuery,
    PullRequestReport, RegradeRequest, ReportPullRequestsRequest, SubmitGradingRequest,
    UpdateDecisionRequest,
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
    register
        .list_jobs(
            &mac("ana"),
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

#[test]
fn should_grade_again_when_a_pull_request_the_grading_read_moves() {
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

    // The head moves: the grading is out of date, so it is graded again,
    // at the new head.
    assert_eq!(
        report(&register, PullRequestState::Open, 'b', 30, 30),
        vec![id.clone()]
    );
    let moved = register.read_decision(&person("sam"), &id, at(31)).unwrap();
    assert_eq!(moved.decision.decision.status, Status::Grading);
    assert_eq!(
        moved.decision.decision.read_at,
        vec![ReadAt::PullRequest {
            repo: repo("dashpay/platform"),
            number: 5,
            head: sha('b'),
        }]
    );
    assert!(
        moved
            .decision
            .stale
            .contains(&StaleReason::PullRequestMoved {
                repo: repo("dashpay/platform"),
                number: 5,
                head: sha('b'),
            })
    );
    assert_eq!(unfinished(&register), 1);

    // A report from an app that is behind does not turn the clock back,
    // and a repeat of the new head queues nothing more.
    assert!(report(&register, PullRequestState::Open, 'c', 25, 32).is_empty());
    assert!(report(&register, PullRequestState::Open, 'b', 33, 33).is_empty());
    assert_eq!(unfinished(&register), 1);
    assert_eq!(jobs(&register).len(), 2);

    // The new grading read the new head: back with the decider.
    let regraded = grade(&register, &mac("ana"), &id, 40);
    assert_eq!(regraded.decision.status, Status::NeedsYou);
    assert!(regraded.stale.is_empty());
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
fn should_grade_again_when_a_pull_request_the_grading_read_merges() {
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
    assert_eq!(reading.decision.decision.status, Status::Grading);
    let blocking = register
        .read_decision(&person("sam"), &blocking.decision.id, at(21))
        .unwrap();
    assert_eq!(blocking.decision.decision.status, Status::NeedsYou);
    // The merged pull request no longer waits on anything.
    assert_eq!(blocking.decision.frees.pull_requests, 0);
}

#[test]
fn should_stay_in_grading_and_say_why_when_the_grading_read_something_else() {
    let register = team();
    let mut filing = filing();
    filing.read_at = vec![ReadAt::Commit {
        repo: repo("dashpay/platform"),
        commit: sha('a'),
    }];
    let filed = file(&register, &mac("ana"), "host", filing, 0);
    let id = filed.decision.id.clone();
    let job = jobs(&register).remove(0);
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
    // The grading is kept, but the decision is not ready for its decider.
    assert!(done.decision.decision.grading.is_some());
    assert_eq!(done.decision.decision.status, Status::Grading);
    assert_eq!(done.decision.stale, vec![StaleReason::ReadAtChanged]);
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
    let graded = &history.items[0].event;
    assert!(
        graded
            .summary
            .contains("It is not ready for its decider: The decision now names other commits"),
        "{}",
        graded.summary
    );
    assert!(graded.detail.as_ref().unwrap()["stillNeeded"].is_array());
    // Another grading is queued, and only one.
    assert_eq!(unfinished(&register), 1);
    assert_eq!(jobs(&register).len(), 2);
    let regraded = grade(&register, &mac("ana"), &id, 10);
    assert_eq!(regraded.decision.status, Status::NeedsYou);
}

#[test]
fn should_refuse_a_report_that_does_not_cover_the_decision_and_keep_the_job_held() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let job = jobs(&register).remove(0);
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
    let job = jobs(&register).remove(0);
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
    // Only the decider and whoever filed it may.
    refused(
        register.submit_grading(&person("bob"), &id, hand_in(), at(1)),
        ErrorCode::NotAllowed,
    );
    let mut nameless = hand_in();
    nameless.model = " ".to_owned();
    refused(
        register.submit_grading(&person("ana"), &id, nameless, at(1)),
        ErrorCode::InvalidInput,
    );
    let graded = register
        .submit_grading(&person("ana"), &id, hand_in(), at(2))
        .unwrap();
    assert_eq!(graded.decision.decision.status, Status::NeedsYou);
    // The job that was waiting is no longer wanted.
    let job = jobs(&register).remove(0);
    assert!(matches!(job.state, JobState::Cancelled { .. }));
    assert_eq!(unfinished(&register), 0);
}

#[test]
fn should_keep_one_unfinished_job_however_often_a_regrade_is_asked_for() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    // Already in grading: the job that waits is the answer.
    let first = register
        .request_regrade(&person("bob"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    assert_eq!(first.job.id.as_str(), "j_1");
    assert_eq!(unfinished(&register), 1);

    let graded = grade(&register, &mac("ana"), &id, 5);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    let again = register
        .request_regrade(
            &person("bob"),
            &id,
            RegradeRequest {
                reason: Some("The benchmark was rerun.".to_owned()),
            },
            at(6),
        )
        .unwrap();
    assert_eq!(again.decision.decision.status, Status::Grading);
    assert_eq!(again.job.id.as_str(), "j_2");
    assert_eq!(again.job.state, JobState::Queued);
    let once_more = register
        .request_regrade(&person("sam"), &id, RegradeRequest::default(), at(7))
        .unwrap();
    assert_eq!(once_more.job.id, again.job.id);
    assert_eq!(unfinished(&register), 1);
    let history = register
        .list_events(
            &person("sam"),
            decisions_core::api::ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::GradingRequested),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        history.items[0].event.summary,
        "Sent to be graded again. The benchmark was rerun."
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

/// The grader and the effort of the decision's one unfinished job.
fn planned(register: &Register, decision: &DecisionId) -> (GraderTier, GradingEffort) {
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
    let job = jobs(&register)
        .into_iter()
        .find(|job| job.decision == id && !job.is_finished())
        .unwrap();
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
fn should_grade_a_decision_again_when_one_it_must_agree_with_is_answered() {
    let register = team();
    let first = filed_and_graded(&register, "one", filing());
    let mut second = filing();
    second.linked_decisions = vec![first.decision.id.clone()];
    let second = filed_and_graded(&register, "two", second);
    assert_eq!(second.decision.status, Status::NeedsYou);

    decide(&register, &first, "A", 20);
    let second = register
        .read_decision(&person("sam"), &second.decision.id, at(21))
        .unwrap();
    assert_eq!(second.decision.decision.status, Status::Grading);
    assert_eq!(unfinished(&register), 1);
}

#[test]
fn should_never_show_the_grader_the_authors_pick() {
    let register = team();
    file(&register, &mac("ana"), "host", filing(), 0);
    let job = jobs(&register).remove(0);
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
        register
            .file_decision(
                &mac("ana"),
                FileDecisionRequest {
                    key: key(&format!("key-{name}-0000")),
                    filing: filing(),
                    thread: None,
                },
                at(0),
            )
            .unwrap();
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
