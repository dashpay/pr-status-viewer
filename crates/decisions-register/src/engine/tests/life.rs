//! The life of a decision: filed, graded, answered, confirmed, carried
//! out, done; and the ways it is edited, put aside and closed.

use decisions_core::action::{ActionKind, ActionResult, ActionState};
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddOptionRequest, ClaimRequest, CompleteActionRequest,
    ConfirmPlanRequest, DeferRequest, Empty, ErrorCode, FileDecisionRequest, ListActionsQuery,
    ListEventsQuery, ListJobsQuery, NotADecisionRequest, PreviewPlanRequest, PullRequestReport,
    RecordOutcomeRequest, RegradeRequest, ReplaceRequest, ReportPullRequestsRequest, ResumeRequest,
    UpdateDecisionRequest, VersionQuery, WithdrawRequest,
};
use decisions_core::decision::{ReadAt, Visibility};
use decisions_core::edit::FieldChange;
use decisions_core::event::{CommentKind, EventKind};
use decisions_core::grading::{GraderTier, GradingEffort, PickAgreement, StaleReason};
use decisions_core::ids::{DecisionId, LinkId};
use decisions_core::job::JobState;
use decisions_core::link::{
    Effect, LinkTarget, NewLink, OnChoice, PullRequestState, ThreadEffort, WorkBrief,
};
use decisions_core::outcome::Answer;
use decisions_core::status::{DeferUntil, ResumeStatus, Status, StatusKind};
use decisions_core::{Level, StoreKind};
use pretty_assertions::assert_eq;

use super::refused;
use crate::Register;
use crate::testing::*;

fn brief() -> WorkBrief {
    WorkBrief {
        title: "Move the service".to_owned(),
        t3_project: "/Users/sam/src/platform".to_owned(),
        base_branch: "v5.2-dev".to_owned(),
        provider: "claudeAgent_cliproxy".to_owned(),
        model: "claude-fable-5-2".to_owned(),
        effort: ThreadEffort::High,
        prompt: "Move the service, then open a pull request.".to_owned(),
    }
}

/// A filing that blocks a waiting thread, a piece of work to start for
/// option B, and pull request 5, which it also read.
fn busy_filing() -> decisions_core::NewDecision {
    let mut filing = filing();
    filing.links = vec![
        NewLink::blocks(LinkTarget::Thread {
            thread: thread("t-waiting"),
        }),
        NewLink {
            on_choice: vec![OnChoice {
                option: option_id("B"),
                effect: Effect::Run { text: None },
            }],
            ..NewLink::blocks(LinkTarget::Work {
                brief: brief(),
                started: None,
            })
        },
        NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
    ];
    filing.read_at = vec![ReadAt::PullRequest {
        repo: repo("dashpay/platform"),
        number: 5,
        head: sha('a'),
    }];
    filing
}

fn kinds(register: &Register, decision: &DecisionId) -> Vec<EventKind> {
    let mut events = register
        .list_events(
            &person("bob"),
            ListEventsQuery {
                decision: Some(decision.clone()),
                limit: Some(200),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items;
    events.reverse();
    events.into_iter().map(|entry| entry.event.kind).collect()
}

/// Every grading job of ana's that is not finished.
fn unfinished_jobs(register: &Register) -> Vec<decisions_core::job::GradingJob> {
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
        .into_iter()
        .filter(|job| !job.is_finished())
        .collect()
}

fn report(
    register: &Register,
    state: PullRequestState,
    head: char,
    minute: i64,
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
                    observed_at: at(minute),
                }],
            },
            at(minute),
        )
        .unwrap()
        .changed
}

#[test]
fn should_carry_a_decision_from_filing_to_done() {
    let register = team();
    let (ana, sam) = (mac("ana"), mac("sam"));

    // Filed by a thread for ana: it goes straight to sam, as filed, and
    // nothing is queued to grade it.
    let filed = file(&register, &ana, "host", busy_filing(), 0);
    let id = filed.decision.id.clone();
    assert_eq!(id.as_str(), "D-1");
    assert_eq!(filed.decision.status, Status::NeedsYou);
    assert_eq!(filed.decision.version, 1);
    assert_eq!(filed.picks, PickAgreement::NotGraded);
    assert_eq!(filed.decision.filed_by.thread, Some(thread("t-filer")));
    assert_eq!(filed.level, Level::High);
    assert_eq!(
        filed.frees_text,
        "Frees: 1 pull request, 1 thread, 1 new thread"
    );
    assert!(
        register
            .list_jobs(&ana, ListJobsQuery::default(), at(1))
            .unwrap()
            .jobs
            .is_empty()
    );

    // ana asks for a grading: a job for her own computers, as for whoever
    // asks.
    let asked = register
        .request_regrade(&person("ana"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    assert_eq!(asked.decision.decision.status, Status::NeedsYou);
    let jobs = register
        .list_jobs(&ana, ListJobsQuery::default(), at(1))
        .unwrap()
        .jobs;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id.as_str(), "j_1");
    assert_eq!(jobs[0].run_by, login("ana"));
    // High, and it can be undone: the top model, at high.
    assert_eq!(jobs[0].grader, GraderTier::Top);
    assert_eq!(jobs[0].effort, GradingEffort::High);
    assert_eq!(jobs[0].state, JobState::Queued);
    // Nobody else's computer is offered it.
    assert!(
        register
            .list_jobs(&sam, ListJobsQuery::default(), at(1))
            .unwrap()
            .jobs
            .is_empty()
    );

    // Graded on ana's computer: it still waits for sam, now graded.
    let graded = grade(&register, &ana, &id, 10);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    assert_eq!(graded.picks, PickAgreement::Disagree);
    assert_eq!(graded.letters.len(), 2);
    assert!(graded.stale.is_empty());

    // The preview says what answering B would run, and changes nothing.
    let preview = register
        .preview_plan(
            &person("bob"),
            &id,
            PreviewPlanRequest {
                answer: Answer::option(option_id("B")),
                note: None,
            },
            at(11),
        )
        .unwrap();
    assert_eq!(
        preview.summary,
        "Choosing B messages 1 thread, starts 1 new thread and posts 1 comment."
    );
    let unchanged = register.read_decision(&sam, &id, at(11)).unwrap().decision;
    assert_eq!(unchanged.decision, graded.decision);
    assert!(
        register
            .list_decision_actions(&sam, &id, Empty {}, at(11))
            .unwrap()
            .actions
            .is_empty()
    );

    // Only the decider answers.
    let answer = RecordOutcomeRequest {
        expected_version: graded.decision.version,
        answer: Answer::option(option_id("B")),
        note: Some("Go ahead.".to_owned()),
        person_said: None,
        thread: None,
        trusted_grading: false,
    };
    refused(
        register.record_outcome(&ana, &id, answer.clone(), at(12)),
        ErrorCode::NotTheDecider,
    );
    let outcome = register.record_outcome(&sam, &id, answer, at(12)).unwrap();
    assert_eq!(outcome.decision.decision.status, Status::Decided);
    assert_eq!(outcome.summary, preview.summary);
    assert_eq!(outcome.actions.len(), 3);
    assert!(
        outcome
            .actions
            .iter()
            .all(|action| action.state == ActionState::AwaitingConfirmation)
    );
    let [message, start, comment] = &outcome.actions[..] else {
        panic!("three actions");
    };
    assert!(matches!(message.kind, ActionKind::MessageThread { .. }));
    assert_eq!(message.run_by, login("ana"));
    assert!(matches!(start.kind, ActionKind::StartThread { .. }));
    assert_eq!(start.run_by, login("ana"));
    assert!(matches!(comment.kind, ActionKind::Comment { .. }));
    assert_eq!(comment.run_by, login("sam"));

    // Nothing runs before the decider confirms.
    assert!(
        register
            .list_actions(&ana, ListActionsQuery::default(), at(13))
            .unwrap()
            .actions
            .is_empty()
    );
    refused(
        register.claim_action(&ana, &message.id, ClaimRequest::default(), at(13)),
        ErrorCode::InvalidTransition,
    );
    let confirm = ConfirmPlanRequest {
        expected_version: outcome.decision.decision.version,
    };
    refused(
        register.confirm_plan(&ana, &id, confirm, at(14)),
        ErrorCode::NotTheDecider,
    );
    let confirmed = register.confirm_plan(&sam, &id, confirm, at(14)).unwrap();
    assert!(
        confirmed
            .actions
            .iter()
            .all(|action| action.state == ActionState::Planned)
    );
    refused(
        register.confirm_plan(&sam, &id, confirm, at(14)),
        ErrorCode::InvalidTransition,
    );

    // Each computer is offered its own actions, takes them and reports.
    let mine: Vec<_> = register
        .list_actions(&ana, ListActionsQuery::default(), at(15))
        .unwrap()
        .actions
        .into_iter()
        .map(|action| action.id)
        .collect();
    assert_eq!(mine, vec![message.id.clone(), start.id.clone()]);
    register
        .claim_action(&ana, &message.id, ClaimRequest::default(), at(15))
        .unwrap();
    register
        .complete_action(
            &ana,
            &message.id,
            CompleteActionRequest {
                result: ActionResult::Sent,
            },
            at(16),
        )
        .unwrap();
    register
        .claim_action(&ana, &start.id, ClaimRequest::default(), at(16))
        .unwrap();
    // A result of the wrong kind is refused.
    refused(
        register.complete_action(
            &ana,
            &start.id,
            CompleteActionRequest {
                result: ActionResult::Sent,
            },
            at(17),
        ),
        ErrorCode::InvalidInput,
    );
    register
        .complete_action(
            &ana,
            &start.id,
            CompleteActionRequest {
                result: ActionResult::ThreadStarted {
                    thread: thread("t-started"),
                },
            },
            at(17),
        )
        .unwrap();
    let still = register.read_decision(&sam, &id, at(17)).unwrap().decision;
    assert_eq!(still.decision.status, Status::Decided);
    // The started thread is noted on the link that held its brief.
    assert!(still.decision.links.iter().any(|link| matches!(
        &link.target,
        LinkTarget::Work { started: Some(started), .. } if started == &thread("t-started")
    )));

    register
        .claim_action(&sam, &comment.id, ClaimRequest::default(), at(18))
        .unwrap();
    register
        .complete_action(
            &sam,
            &comment.id,
            CompleteActionRequest {
                result: ActionResult::Commented { url: None },
            },
            at(19),
        )
        .unwrap();
    // Every action ran: carried out. Pull request 5 is still open.
    let carried = register.read_decision(&sam, &id, at(19)).unwrap().decision;
    assert_eq!(carried.decision.status, Status::CarriedOut);

    // An app sees the pull request merged: done.
    assert_eq!(
        report(&register, PullRequestState::Merged, 'a', 30),
        vec![id.clone()]
    );
    let done = register.read_decision(&sam, &id, at(30)).unwrap().decision;
    assert_eq!(done.decision.status, Status::Done);
    assert!(done.next_statuses.contains(&StatusKind::Replaced));

    assert_eq!(
        kinds(&register, &id),
        vec![
            EventKind::Filed,
            EventKind::GradingRequested,
            EventKind::Graded,
            EventKind::Decided,
            EventKind::PlanConfirmed,
            EventKind::ActionDone,
            EventKind::ActionDone,
            EventKind::ActionDone,
            EventKind::StatusChanged,
            EventKind::PullRequestObserved,
            EventKind::StatusChanged,
        ]
    );
}

#[test]
fn should_return_the_first_decision_when_a_filing_is_sent_again() {
    let register = team();
    let request = FileDecisionRequest {
        key: key("outbox-0001"),
        filing: filing(),
        thread: None,
        moved: None,
    };
    let first = register
        .file_decision(&mac("ana"), request.clone(), at(0))
        .unwrap();
    assert!(!first.already_existed);
    let again = register
        .file_decision(&mac("ana"), request.clone(), at(5))
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.decision.decision.id, first.decision.decision.id);
    // The same key from another person is another filing.
    let other = register.file_decision(&mac("bob"), request, at(6)).unwrap();
    assert!(!other.already_existed);
    assert_eq!(other.decision.decision.id.as_str(), "D-2");
    let all = register
        .list_decisions(&person("sam"), Default::default(), at(7))
        .unwrap();
    assert_eq!(all.items.len(), 2);
    // Sending it again queues nothing: a filing is never graded by itself.
    let jobs = register
        .list_jobs(
            &mac("ana"),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(7),
        )
        .unwrap()
        .jobs;
    assert!(jobs.is_empty());
}

#[test]
fn should_report_every_problem_of_a_filing_and_file_nothing() {
    let register = team();
    let mut bad = filing();
    bad.question = "No question mark".to_owned();
    bad.decider = Some(login("stranger"));
    bad.options.truncate(1);
    let error = refused(
        register.file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("bad-filing-1"),
                filing: bad,
                thread: None,
                moved: None,
            },
            at(0),
        ),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<&str> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert!(fields.contains(&"question"), "{fields:?}");
    assert!(fields.contains(&"options"), "{fields:?}");
    assert!(fields.contains(&"decider"), "{fields:?}");
    assert!(
        register
            .list_decisions(&person("sam"), Default::default(), at(1))
            .unwrap()
            .items
            .is_empty()
    );
    // The key was not used up by the refusal.
    let filed = register
        .file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("bad-filing-1"),
                filing: filing(),
                thread: None,
                moved: None,
            },
            at(2),
        )
        .unwrap();
    assert!(!filed.already_existed);
}

#[test]
fn should_keep_each_kind_of_decision_in_its_own_store() {
    let service = team();
    let error = refused(
        service.file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("local-filing-1"),
                filing: local_filing(),
                thread: None,
                moved: None,
            },
            at(0),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "visibility");

    let on_the_mac = local();
    assert_eq!(on_the_mac.kind(), StoreKind::Local);
    let error = refused(
        on_the_mac.file_decision(
            &mac("sam"),
            FileDecisionRequest {
                key: key("team-filing-1"),
                filing: filing(),
                thread: None,
                moved: None,
            },
            at(0),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "visibility");

    // The same engine, with local ids. Nobody is on a list there.
    let mut kept_local = local_filing();
    kept_local.links = vec![NewLink::blocks(LinkTarget::pull_request(
        repo("dashpay/platform"),
        9,
    ))];
    let filed = file(&on_the_mac, &mac("sam"), "secret", kept_local, 0);
    assert_eq!(filed.decision.id.as_str(), "L-1");
    assert_eq!(filed.decision.visibility, Visibility::Local);
    let graded = grade(&on_the_mac, &mac("sam"), &filed.decision.id, 5);
    assert_eq!(graded.decision.status, Status::NeedsYou);
    // A local decision never plans a comment.
    let actions = decide(&on_the_mac, &graded, "A", 6);
    assert!(actions.is_empty());
    let jobs = on_the_mac
        .list_jobs(
            &mac("sam"),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(7),
        )
        .unwrap()
        .jobs;
    assert_eq!(jobs[0].id.as_str(), "lj_1");
    let history = on_the_mac
        .list_events(&mac("sam"), ListEventsQuery::default())
        .unwrap();
    assert!(
        history
            .items
            .iter()
            .all(|entry| entry.event.id.as_str().starts_with("le_"))
    );
    // A team decision cannot be read from the local store, nor the other
    // way round.
    refused(
        on_the_mac.read_decision(&mac("sam"), &did("D-1"), at(8)),
        ErrorCode::NotFound,
    );
    refused(
        service.read_decision(&mac("sam"), &did("L-1"), at(8)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_record_an_answer_that_trusted_the_grading_only_for_the_graders_pick() {
    let register = team();
    let graded = filed_and_graded(&register, "host", filing());
    let id = graded.decision.id.clone();
    let pick = graded
        .decision
        .grading
        .as_ref()
        .unwrap()
        .report
        .pick
        .option
        .clone();
    let another = graded
        .decision
        .options
        .iter()
        .map(|option| option.id.clone())
        .find(|option| option != &pick)
        .unwrap();
    let trusting = |option| RecordOutcomeRequest {
        expected_version: graded.decision.version,
        answer: Answer::option(option),
        note: None,
        person_said: None,
        thread: None,
        trusted_grading: true,
    };

    let error = refused(
        register.record_outcome(&person("sam"), &id, trusting(another), at(12)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems.len(), 1);
    assert_eq!(error.problems[0].field, "trustedGrading");

    let answered = register
        .record_outcome(&person("sam"), &id, trusting(pick.clone()), at(12))
        .unwrap()
        .decision
        .decision;
    assert_eq!(answered.status, Status::Decided);
    let outcome = answered.outcome.unwrap();
    assert_eq!(outcome.answer, Answer::option(pick));
    assert!(outcome.trusted_grading);
    let events = register
        .list_events(
            &person("bob"),
            ListEventsQuery {
                decision: Some(id.clone()),
                limit: Some(200),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items;
    let decided = events
        .iter()
        .find(|entry| entry.event.kind == EventKind::Decided)
        .unwrap();
    assert!(
        decided
            .event
            .summary
            .ends_with("(not sure, trusting AI grading).")
    );

    // A decision nobody graded has no grading to go with.
    let plain = file(&register, &mac("ana"), "plain", filing(), 20);
    let error = refused(
        register.record_outcome(
            &person("sam"),
            &plain.decision.id,
            RecordOutcomeRequest {
                expected_version: plain.decision.version,
                answer: Answer::option(option_id("A")),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: true,
            },
            at(21),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "trustedGrading");
}

#[test]
fn should_refuse_an_edit_made_against_an_old_version() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    let change = |expected_version| UpdateDecisionRequest {
        expected_version,
        changes: vec![FieldChange::Area(Some("service".to_owned()))],
    };
    assert_eq!(filed.decision.version, 1);
    let updated = register
        .update_decision(&mac("ana"), &id, change(1), at(1))
        .unwrap();
    assert_eq!(updated.decision.decision.version, 2);
    assert_eq!(updated.decision.decision.area.as_deref(), Some("service"));
    // The same request again is now the stale one.
    let error = refused(
        register.update_decision(&mac("ana"), &id, change(1), at(2)),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(2));
    // Someone who is neither the decider nor the filer cannot edit.
    refused(
        register.update_decision(&mac("bob"), &id, change(2), at(2)),
        ErrorCode::NotAllowed,
    );
    // Handing it to a teammate is the decider's alone, and only to
    // someone who can sign in.
    let hand = |to: &str| UpdateDecisionRequest {
        expected_version: 2,
        changes: vec![FieldChange::Decider(login(to))],
    };
    refused(
        register.update_decision(&mac("ana"), &id, hand("bob"), at(3)),
        ErrorCode::NotTheDecider,
    );
    refused(
        register.update_decision(&mac("sam"), &id, hand("stranger"), at(3)),
        ErrorCode::InvalidInput,
    );
    let handed = register
        .update_decision(&mac("sam"), &id, hand("bob"), at(3))
        .unwrap();
    assert_eq!(handed.decision.decision.decider, login("bob"));
}

#[test]
fn should_show_the_grading_out_of_date_when_an_option_is_added_or_removed() {
    let register = team();
    let graded = filed_and_graded(&register, "host", filing());
    let id = graded.decision.id.clone();
    // Anyone signed in may propose an option. The grading no longer
    // covers every option, so it shows as out of date; the decision stays
    // with its decider and nothing is queued.
    let added = register
        .add_option(
            &person("bob"),
            &id,
            AddOptionRequest {
                expected_version: graded.decision.version,
                option: option("C"),
            },
            at(20),
        )
        .unwrap();
    assert_eq!(added.decision.decision.status, Status::NeedsYou);
    assert_eq!(added.decision.decision.options.len(), 3);
    assert_eq!(
        added.decision.stale,
        vec![StaleReason::OptionNotGraded {
            option: option_id("C")
        }]
    );
    assert!(unfinished_jobs(&register).is_empty());
    let regraded = grade(&register, &mac("ana"), &id, 25);
    assert!(regraded.stale.is_empty());
    assert_eq!(regraded.decision.status, Status::NeedsYou);
    assert_eq!(regraded.letters.len(), 3);

    // Only an owner removes one.
    let remove = VersionQuery {
        expected_version: regraded.decision.version,
    };
    refused(
        register.remove_option(&person("bob"), &id, &option_id("C"), remove, at(26)),
        ErrorCode::NotAllowed,
    );
    let removed = register
        .remove_option(&person("sam"), &id, &option_id("C"), remove, at(26))
        .unwrap();
    assert_eq!(removed.decision.decision.status, Status::NeedsYou);
    assert_eq!(
        removed.decision.stale,
        vec![StaleReason::OptionGone {
            option: option_id("C")
        }]
    );
    assert!(unfinished_jobs(&register).is_empty());
    refused(
        register.remove_option(
            &person("sam"),
            &id,
            &option_id("Z"),
            VersionQuery {
                expected_version: removed.decision.decision.version,
            },
            at(27),
        ),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_add_and_remove_links_and_recount_what_is_freed() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    assert_eq!(filed.level, Level::Low);
    let added = register
        .add_link(
            &mac("ana"),
            &id,
            AddLinkRequest {
                expected_version: filed.decision.version,
                link: NewLink::blocks(LinkTarget::Epic {
                    repo: repo("dashpay/platform"),
                    number: 7005,
                    release: true,
                    next_step: false,
                }),
            },
            at(1),
        )
        .unwrap();
    assert_eq!(added.link, LinkId::numbered(1));
    assert_eq!(added.decision.level, Level::Critical);
    assert_eq!(added.decision.decision.importance.level, Level::Critical);
    assert_eq!(added.decision.frees.release_epics, 1);
    let removed = register
        .remove_link(
            &mac("ana"),
            &id,
            &added.link,
            VersionQuery {
                expected_version: added.decision.decision.version,
            },
            at(2),
        )
        .unwrap();
    assert_eq!(removed.decision.level, Level::Low);
    assert_eq!(removed.decision.decision.importance.level, Level::Low);
    refused(
        register.remove_link(
            &mac("ana"),
            &id,
            &added.link,
            VersionQuery {
                expected_version: removed.decision.decision.version,
            },
            at(3),
        ),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_put_a_decision_aside_and_bring_it_back_when_its_date_comes() {
    let register = team();
    let graded = filed_and_graded(&register, "host", filing());
    let id = graded.decision.id.clone();
    let defer = DeferRequest {
        expected_version: graded.decision.version,
        until: DeferUntil::Date { at: at(120) },
    };
    refused(
        register.defer(&person("ana"), &id, defer.clone(), at(20)),
        ErrorCode::NotTheDecider,
    );
    refused(
        register.defer(
            &person("sam"),
            &id,
            DeferRequest {
                until: DeferUntil::Date { at: at(5) },
                ..defer.clone()
            },
            at(20),
        ),
        ErrorCode::InvalidInput,
    );
    let deferred = register.defer(&person("sam"), &id, defer, at(20)).unwrap();
    assert_eq!(
        deferred.decision.decision.status,
        Status::Deferred {
            until: DeferUntil::Date { at: at(120) },
            return_to: ResumeStatus::NeedsYou,
        }
    );

    // Too early: nothing happens.
    let early = register.tick(at(119)).unwrap();
    assert!(early.resumed.is_empty());
    let late = register.tick(at(120)).unwrap();
    assert_eq!(late.resumed, vec![id.clone()]);
    let back = register
        .read_decision(&person("sam"), &id, at(121))
        .unwrap();
    assert_eq!(back.decision.decision.status, Status::NeedsYou);
    assert_eq!(kinds(&register, &id).last(), Some(&EventKind::Resumed));
    // A second tick has nothing left to do.
    assert_eq!(register.tick(at(122)).unwrap(), Default::default());

    // Put aside again, until an event, and brought back by hand.
    let deferred = register
        .defer(
            &person("sam"),
            &id,
            DeferRequest {
                expected_version: back.decision.decision.version,
                until: DeferUntil::Event {
                    name: "the 5.2 release".to_owned(),
                },
            },
            at(130),
        )
        .unwrap();
    assert!(register.tick(at(100_000)).unwrap().resumed.is_empty());
    let resume = ResumeRequest {
        expected_version: deferred.decision.decision.version,
    };
    refused(
        register.resume(&person("ana"), &id, resume, at(131)),
        ErrorCode::NotTheDecider,
    );
    let resumed = register
        .resume(&person("sam"), &id, resume, at(131))
        .unwrap();
    assert_eq!(resumed.decision.decision.status, Status::NeedsYou);
    refused(
        register.resume(
            &person("sam"),
            &id,
            ResumeRequest {
                expected_version: resumed.decision.decision.version,
            },
            at(132),
        ),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_bring_a_decision_back_to_its_decider_when_its_grading_went_stale_while_aside() {
    let register = team();
    let graded = filed_and_graded(&register, "host", busy_filing());
    let id = graded.decision.id.clone();
    register
        .defer(
            &person("sam"),
            &id,
            DeferRequest {
                expected_version: graded.decision.version,
                until: DeferUntil::Date { at: at(60) },
            },
            at(20),
        )
        .unwrap();
    // The pull request the grading read moves while the decision is aside.
    assert_eq!(
        report(&register, PullRequestState::Open, 'b', 30),
        vec![id.clone()]
    );
    let aside = register.read_decision(&person("sam"), &id, at(31)).unwrap();
    assert_eq!(aside.decision.decision.status.kind(), StatusKind::Deferred);
    assert!(!aside.decision.stale.is_empty());

    assert_eq!(register.tick(at(60)).unwrap().resumed, vec![id.clone()]);
    // Back with its decider, the grading shown as out of date, and nothing
    // queued: a new grading waits until someone asks.
    let back = register.read_decision(&person("sam"), &id, at(61)).unwrap();
    assert_eq!(back.decision.decision.status, Status::NeedsYou);
    assert!(!back.decision.stale.is_empty());
    assert!(unfinished_jobs(&register).is_empty());
    let regraded = grade(&register, &mac("ana"), &id, 62);
    assert_eq!(regraded.decision.status, Status::NeedsYou);
    assert!(regraded.stale.is_empty());
}

#[test]
fn should_hand_a_decision_left_in_grading_to_its_decider_at_the_next_tick() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    // A decision sent for grading before every decision went straight to
    // its decider, with its job still waiting for its filer's computer.
    register
        .request_regrade(&person("ana"), &id, RegradeRequest::default(), at(1))
        .unwrap();
    let mut older = filed.decision.clone();
    older.status = Status::Grading;
    {
        let store = register.lock();
        crate::rows::save_decision(&store.conn, &older).unwrap();
    }
    let ticked = register.tick(at(2)).unwrap();
    assert_eq!(ticked.handed_over, vec![id.clone()]);
    let back = register.read_decision(&person("sam"), &id, at(3)).unwrap();
    assert_eq!(back.decision.decision.status, Status::NeedsYou);
    // Handed over by whoever filed it, and its job still runs.
    let history = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::StatusChanged),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(history.items[0].event.who, filed.decision.filed_by);
    assert_eq!(unfinished_jobs(&register).len(), 1);
    // A second tick has nothing left to hand over.
    assert!(register.tick(at(4)).unwrap().handed_over.is_empty());
}

#[test]
fn should_work_the_level_out_again_as_a_due_date_draws_near() {
    let register = team();
    let mut filing = filing();
    filing.due_at = Some(at(60 * 24 * 30));
    let filed = file(&register, &mac("ana"), "host", filing, 0);
    assert_eq!(filed.decision.importance.level, Level::Low);
    assert!(register.tick(at(60)).unwrap().levels_changed.is_empty());
    let near = at(60 * 24 * 25);
    assert_eq!(
        register.tick(near).unwrap().levels_changed,
        vec![filed.decision.id.clone()]
    );
    let now = register
        .read_decision(&person("sam"), &filed.decision.id, near)
        .unwrap();
    assert_eq!(now.decision.decision.importance.level, Level::Critical);
    // Working a level out is not an edit.
    assert_eq!(now.decision.decision.version, filed.decision.version);
}

#[test]
fn should_close_a_decision_and_cancel_its_grading() {
    let register = team();
    let first = file(&register, &mac("ana"), "one", filing(), 0);
    let second = file(&register, &mac("ana"), "two", filing(), 0);
    let third = file(&register, &mac("ana"), "three", filing(), 0);
    // Gradings were asked for all three.
    for filed in [&first, &second, &third] {
        register
            .request_regrade(
                &person("ana"),
                &filed.decision.id,
                RegradeRequest::default(),
                at(0),
            )
            .unwrap();
    }

    // Withdrawn by whoever filed it, with a reason; a stranger may not.
    let withdraw = WithdrawRequest {
        expected_version: first.decision.version,
        reason: Some("Answered in the pull request.".to_owned()),
        thread: None,
    };
    refused(
        register.withdraw(&person("bob"), &first.decision.id, withdraw.clone(), at(1)),
        ErrorCode::NotAllowed,
    );
    let withdrawn = register
        .withdraw(&person("ana"), &first.decision.id, withdraw, at(1))
        .unwrap();
    assert_eq!(withdrawn.decision.decision.status, Status::Withdrawn);
    let jobs = register
        .list_jobs(
            &mac("ana"),
            ListJobsQuery {
                claimable: Some(false),
            },
            at(2),
        )
        .unwrap()
        .jobs;
    assert!(matches!(jobs[0].state, JobState::Cancelled { .. }));
    assert_eq!(jobs[1].state, JobState::Queued);
    // The cancelled job cannot be taken.
    refused(
        register.claim_job(&mac("ana"), &jobs[0].id, ClaimRequest::default(), at(2)),
        ErrorCode::InvalidTransition,
    );
    // The reason is in the history.
    let history = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                decision: Some(first.decision.id.clone()),
                kind: Some(EventKind::Withdrawn),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(
        history.items[0].event.summary,
        "Withdrew the decision. Answered in the pull request."
    );
    // Closed is final.
    refused(
        register.withdraw(
            &person("ana"),
            &first.decision.id,
            WithdrawRequest {
                expected_version: withdrawn.decision.decision.version,
                reason: None,
                thread: None,
            },
            at(3),
        ),
        ErrorCode::InvalidTransition,
    );

    // Replaced, by a decision that exists, by the decider.
    let replace = |by: &str| ReplaceRequest {
        expected_version: second.decision.version,
        by: did(by),
        reason: None,
        thread: None,
    };
    refused(
        register.replace(&person("sam"), &second.decision.id, replace("D-99"), at(4)),
        ErrorCode::NotFound,
    );
    refused(
        register.replace(&person("sam"), &second.decision.id, replace("D-2"), at(4)),
        ErrorCode::InvalidTransition,
    );
    refused(
        register.replace(&person("ana"), &second.decision.id, replace("D-3"), at(4)),
        ErrorCode::NotTheDecider,
    );
    let replaced = register
        .replace(&person("sam"), &second.decision.id, replace("D-3"), at(4))
        .unwrap();
    assert_eq!(
        replaced.decision.decision.status,
        Status::Replaced { by: did("D-3") }
    );

    // "Not a decision", with the reason kept as guidance.
    let marked = register
        .mark_not_a_decision(
            &person("sam"),
            &third.decision.id,
            NotADecisionRequest {
                expected_version: third.decision.version,
                reason: Some("The thread could have chosen the name itself.".to_owned()),
                thread: None,
            },
            at(5),
        )
        .unwrap();
    assert_eq!(marked.decision.decision.status, Status::NotADecision);
    let guidance = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                kind: Some(EventKind::NotADecision),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(
        guidance.items[0].event.detail,
        Some(serde_json::json!({
            "reason": "The thread could have chosen the name itself."
        }))
    );
    // Nothing is left to grade.
    assert!(
        register
            .list_jobs(&mac("ana"), ListJobsQuery::default(), at(6))
            .unwrap()
            .jobs
            .is_empty()
    );
}

#[test]
fn should_let_anyone_signed_in_comment() {
    let register = team();
    let filed = file(&register, &mac("ana"), "host", filing(), 0);
    let id = filed.decision.id.clone();
    refused(
        register.add_comment(
            &person("bob"),
            &id,
            AddCommentRequest {
                kind: Default::default(),
                text: "   ".to_owned(),
            },
            at(1),
        ),
        ErrorCode::InvalidInput,
    );
    refused(
        register.add_comment(
            &person("bob"),
            &did("D-9"),
            AddCommentRequest {
                kind: Default::default(),
                text: "Hello".to_owned(),
            },
            at(1),
        ),
        ErrorCode::NotFound,
    );
    let comment = register
        .add_comment(
            &person("bob"),
            &id,
            AddCommentRequest {
                kind: Default::default(),
                text: " I would wait for the release. ".to_owned(),
            },
            at(2),
        )
        .unwrap();
    assert_eq!(comment.event.kind, EventKind::Commented);
    assert_eq!(comment.event.who.login, login("bob"));
    assert_eq!(comment.event.summary, "I would wait for the release.");
    assert!(comment.event.detail.as_ref().unwrap().get("kind").is_none());
    let question = register
        .add_comment(
            &person("bob"),
            &id,
            AddCommentRequest {
                kind: CommentKind::Question,
                text: "How many callers are there?".to_owned(),
            },
            at(3),
        )
        .unwrap();
    assert_eq!(question.event.detail.unwrap()["kind"], "question");
    // It is in the history, and the decision's version did not move.
    let history = register
        .list_events(
            &person("sam"),
            ListEventsQuery {
                decision: Some(id.clone()),
                kind: Some(EventKind::Commented),
                ..ListEventsQuery::default()
            },
        )
        .unwrap();
    // Newest first: the question, then the comment before it.
    assert_eq!(history.items.len(), 2);
    assert_eq!(history.items[1].event, comment.event);
    assert_eq!(history.items[1].question, filed.decision.question);
    let after = register.read_decision(&person("sam"), &id, at(3)).unwrap();
    assert_eq!(after.decision.decision.version, filed.decision.version);
}
