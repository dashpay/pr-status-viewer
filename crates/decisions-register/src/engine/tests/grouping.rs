//! The automatic grouping of the roadmap: a computer takes a run, hands in
//! what its thread returned, or says that the run failed.

use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::api::{
    ChangeEvent, ClaimGroupingRequest, ClaimGroupingResponse, CompleteGroupingRequest, EpicFilter,
    ErrorCode, FailGroupingRequest, FileExpectationRequest, FileQuestionRequest, GroupingResponse,
    LeaveEpicRequest, UpdateEpicRequest,
};
use decisions_core::ids::GroupingRunId;
use decisions_core::roadmap::grouping::{
    CategorySetting, GithubCandidate, GithubKind, GroupingOutcome, HOLD_RAN_OUT, JoinEntry,
    NewCategoryEntry, NewEpicEntry, SkipCounts,
};
use decisions_core::roadmap::{
    EpicChange, GroupingReport, GroupingState, Held, Item, NewEpic, Source,
};
use pretty_assertions::assert_eq;

use super::expectations::new_expectation;
use super::questions::new_question;
use super::refused;
use super::roadmap::{
    category, create, issue, join, new_epic, noon, put_category, read, rid, roadmap,
};
use crate::testing::*;
use crate::{Caller, Register};

/// An open issue or pull request of dashpay/platform a trusted author
/// wrote, last changed on that day of December 2026.
fn sent(kind: GithubKind, number: u64, title: &str, december: u32) -> GithubCandidate {
    GithubCandidate {
        repo: repo("dashpay/platform"),
        number,
        kind,
        title: title.to_owned(),
        labels: vec!["wallet".to_owned()],
        milestone: None,
        updated_at: noon(2026, 12, december),
    }
}

fn issues(numbers: std::ops::RangeInclusive<u64>) -> Vec<GithubCandidate> {
    numbers
        .map(|number| sent(GithubKind::Issue, number, &format!("Issue {number}"), 16))
        .collect()
}

/// A claim with a key of its own: no two of these are the same claim.
fn claiming(candidates: Vec<GithubCandidate>, by_person: bool) -> ClaimGroupingRequest {
    static CLAIMS: AtomicU64 = AtomicU64::new(1);
    ClaimGroupingRequest {
        key: key(&format!(
            "grouping-claim-{}",
            CLAIMS.fetch_add(1, Ordering::Relaxed)
        )),
        candidates,
        untrusted_count: 2,
        left_out_count: 0,
        requested_by_person: by_person,
    }
}

fn claim(
    register: &Register,
    who: &Caller,
    candidates: Vec<GithubCandidate>,
    now: DateTime<Utc>,
) -> ClaimGroupingResponse {
    register
        .claim_grouping(who, claiming(candidates, false), now)
        .unwrap()
}

pub(crate) fn empty_report() -> GroupingReport {
    GroupingReport {
        new_categories: Vec::new(),
        new_epics: Vec::new(),
        joins: Vec::new(),
        categories_set: Vec::new(),
        left_alone: 0,
        notes: String::new(),
        areas_set: Vec::new(),
    }
}

fn joining(epic: &str, item: &str) -> JoinEntry {
    JoinEntry {
        epic: epic.to_owned(),
        item: item.to_owned(),
    }
}

fn handing_in(report: GroupingReport) -> CompleteGroupingRequest {
    CompleteGroupingRequest {
        report,
        thread: thread("thr_grouping"),
        model: "claude-fable-5-2".to_owned(),
    }
}

fn complete(
    register: &Register,
    who: &Caller,
    run: &GroupingRunId,
    report: GroupingReport,
    now: DateTime<Utc>,
) -> GroupingResponse {
    register
        .complete_grouping(who, run, handing_in(report), now)
        .unwrap()
}

fn failing(error: &str) -> FailGroupingRequest {
    FailGroupingRequest {
        error: error.to_owned(),
        thread: Some(thread("thr_grouping")),
        no_thread: false,
    }
}

/// The team's register with the category `pqai` and two epics of Sam's:
/// R-1 "Segwit" and R-2 "Voting keys".
fn planned() -> Register {
    let register = team();
    put_category(&register, "pqai", "PQAI");
    create(&register, &person("sam"), "segwit", new_epic("Segwit"));
    create(&register, &person("sam"), "voting", new_epic("Voting keys"));
    register
}

#[test]
fn should_hand_a_run_to_a_computer_with_what_its_thread_is_given() {
    let register = planned();
    let sam = mac("sam");
    // The register's own: a decision that waits, a question and an
    // expectation. Issue 7100 is in R-1 already.
    filed_and_graded(&register, "host", filing());
    register
        .file_question(
            &sam,
            FileQuestionRequest {
                key: key("question-0000"),
                question: new_question("ana"),
            },
            noon(2026, 12, 16),
        )
        .unwrap();
    register
        .file_expectation(
            &sam,
            FileExpectationRequest {
                key: key("expectation-0000"),
                expectation: new_expectation(
                    "ana",
                    chrono::NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
                ),
                thread: None,
            },
            noon(2026, 12, 16),
        )
        .unwrap();
    join(&register, &person("sam"), &rid(1), issue(7100));
    let changes = register.subscribe();

    let now = noon(2026, 12, 20);
    let claimed = claim(
        &register,
        &sam,
        vec![
            sent(GithubKind::Issue, 7100, "In Segwit already", 19),
            sent(GithubKind::Issue, 7101, "Wallet `backups`\n", 19),
            sent(GithubKind::PullRequest, 6101, "feat(wallet): restore", 18),
        ],
        now,
    );
    assert_eq!(claimed.run.as_str(), "g_1");
    assert_eq!(claimed.lease_until, now + TimeDelta::hours(3));
    let input = &claimed.input;
    assert_eq!(input.untrusted_count, 2);
    assert_eq!(input.left_out_count, 0);
    assert_eq!(input.categories.len(), 1);
    assert_eq!(
        input
            .epics
            .iter()
            .map(|epic| epic.id.as_str())
            .collect::<Vec<_>>(),
        ["R-1", "R-2"]
    );
    assert_eq!(input.epics[0].items, 1);
    assert_eq!(input.epics[0].examples, vec!["In Segwit already"]);
    // What is in no epic: the two from GitHub, cleaned, and the three the
    // register holds itself.
    let mut refs: Vec<&str> = input
        .candidates
        .iter()
        .map(|candidate| candidate.reference.as_str())
        .collect();
    refs.sort_unstable();
    assert_eq!(
        refs,
        [
            "D-1",
            "E-1",
            "Q-1",
            "dashpay/platform#6101",
            "dashpay/platform#7101"
        ]
    );
    let backups = input
        .candidates
        .iter()
        .find(|candidate| candidate.reference == "dashpay/platform#7101")
        .unwrap();
    assert_eq!(backups.title, "Wallet backups");

    // Everyone is told that the roadmap changed, once, and of no one epic.
    let seen: Vec<_> = changes.try_iter().collect();
    assert_eq!(seen.len(), 1);
    assert!(matches!(
        seen[0].event,
        ChangeEvent::Roadmap { epic: None, .. }
    ));
    assert!(seen[0].visible_to(&login("bob")));

    // The roadmap says that a grouping runs, and who runs it.
    let view = roadmap(&register, EpicFilter::Open);
    let last = view.last_grouping.unwrap();
    assert_eq!(last.id, claimed.run);
    assert_eq!(last.state, GroupingState::Running);
    assert_eq!(last.started_by, login("sam"));
    assert_eq!(last.computer, "sam's mac-sam");
    assert_eq!(last.candidates, 5);
    assert_eq!(last.untrusted_count, 2);
    assert!(!last.requested_by_person);
}

#[test]
fn should_start_at_most_one_run_at_a_time_and_one_every_twenty_hours() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    assert_eq!(roadmap(&register, EpicFilter::Open).last_grouping, None);
    let first = claim(&register, &sam, issues(7100..=7102), start);

    // While it runs nobody starts another: not another computer, not
    // another person, and not by hand.
    for (who, by_person) in [
        (mac("sam"), false),
        (on("sam", "laptop"), false),
        (mac("ana"), true),
    ] {
        let error = refused(
            register.claim_grouping(
                &who,
                claiming(issues(7100..=7102), by_person),
                start + TimeDelta::minutes(30),
            ),
            ErrorCode::InvalidTransition,
        );
        assert_eq!(
            error.message,
            "Sam's mac-sam is grouping the roadmap now, and holds that until 2026-12-20 15:00:00 \
             UTC."
        );
    }

    // It fails. That was a start all the same: the next one by itself
    // waits twenty hours, whoever's computer asks.
    register
        .fail_grouping(
            &sam,
            &first.run,
            failing("The grouping thread failed."),
            start + TimeDelta::minutes(40),
        )
        .unwrap();
    let error = refused(
        register.claim_grouping(
            &mac("ana"),
            claiming(issues(7100..=7102), false),
            start + TimeDelta::hours(19),
        ),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        error.message,
        "The roadmap was last grouped at 2026-12-20 12:00:00 UTC. It is grouped by itself at \
         most once every 20 hours for the whole team. The next run may start at 2026-12-21 \
         08:00:00 UTC."
    );
    // A person may ask once the last run is an hour old, and no sooner.
    let error = refused(
        register.claim_grouping(
            &mac("ana"),
            claiming(issues(7100..=7102), true),
            start + TimeDelta::minutes(59),
        ),
        ErrorCode::InvalidTransition,
    );
    assert!(
        error
            .message
            .contains("The next run may start at 2026-12-20 13:00:00 UTC"),
        "{}",
        error.message
    );
    let by_hand = register
        .claim_grouping(
            &mac("ana"),
            claiming(issues(7100..=7102), true),
            start + TimeDelta::hours(1),
        )
        .unwrap();
    assert_eq!(by_hand.run.as_str(), "g_2");
    let last = roadmap(&register, EpicFilter::Open).last_grouping.unwrap();
    assert!(last.requested_by_person);
    assert_eq!(last.started_by, login("ana"));
    complete(
        &register,
        &mac("ana"),
        &by_hand.run,
        empty_report(),
        start + TimeDelta::hours(1) + TimeDelta::minutes(5),
    );
    // The run a person asked for counts too: twenty hours from it.
    refused(
        register.claim_grouping(
            &sam,
            claiming(issues(7100..=7102), false),
            start + TimeDelta::hours(20),
        ),
        ErrorCode::InvalidTransition,
    );
    let third = claim(
        &register,
        &sam,
        issues(7100..=7102),
        start + TimeDelta::hours(21),
    );
    assert_eq!(third.run.as_str(), "g_3");
}

#[test]
fn should_free_a_run_whose_computer_went_away_and_refuse_its_late_report() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let first = claim(&register, &sam, issues(7100..=7102), start);

    // Its hold is over and it never reported: the roadmap shows it as
    // failed, and says a person may ask now.
    let late = start + TimeDelta::hours(3);
    let view = register
        .read_roadmap(&person("bob"), Default::default(), late)
        .unwrap()
        .last_grouping
        .unwrap();
    assert_eq!(
        view.state,
        GroupingState::Failed {
            error: HOLD_RAN_OUT.to_owned(),
            at: late,
        }
    );
    assert_eq!(view.next_by_person_at, None);
    // By itself the next one still waits for the twenty hours.
    refused(
        register.claim_grouping(&mac("ana"), claiming(issues(7100..=7102), false), late),
        ErrorCode::InvalidTransition,
    );

    // Ana asks by hand. The run that went away is given up.
    let second = register
        .claim_grouping(&mac("ana"), claiming(issues(7100..=7102), true), late)
        .unwrap();
    assert_eq!(second.run.as_str(), "g_2");
    let export = register.operator_export(late).unwrap();
    assert_eq!(export.grouping_runs.len(), 2);
    assert_eq!(
        export.grouping_runs[0].state,
        GroupingState::Failed {
            error: HOLD_RAN_OUT.to_owned(),
            at: late,
        }
    );
    // Sam's computer comes back with its report: too late, and nothing of
    // it is applied.
    let report = GroupingReport {
        joins: vec![joining("R-1", "dashpay/platform#7100")],
        ..empty_report()
    };
    let error = refused(
        register.complete_grouping(
            &sam,
            &first.run,
            handing_in(report),
            late + TimeDelta::minutes(1),
        ),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(error.message, "This grouping run is already over.");
    refused(
        register.fail_grouping(
            &sam,
            &first.run,
            failing("Late."),
            late + TimeDelta::minutes(1),
        ),
        ErrorCode::InvalidTransition,
    );
    assert!(read(&register, &rid(1)).epic.items.is_empty());
}

#[test]
fn should_take_a_report_only_from_the_computer_that_holds_the_run() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7102), start);
    let report = || GroupingReport {
        joins: vec![joining("R-1", "dashpay/platform#7100")],
        ..empty_report()
    };
    let soon = start + TimeDelta::minutes(10);
    // Another computer of the same person, and another person.
    for other in [on("sam", "laptop"), mac("ana")] {
        let error = refused(
            register.complete_grouping(&other, &claimed.run, handing_in(report()), soon),
            ErrorCode::NotAllowed,
        );
        assert_eq!(
            error.message,
            "Sam's mac-sam holds this grouping run, not the computer that is reporting."
        );
        refused(
            register.fail_grouping(&other, &claimed.run, failing("Not mine."), soon),
            ErrorCode::NotAllowed,
        );
    }
    // A person signed in through a browser has no computer to run it on.
    for call in [
        register
            .claim_grouping(&person("sam"), claiming(issues(1..=2), true), soon)
            .map(drop),
        register
            .complete_grouping(&person("sam"), &claimed.run, handing_in(report()), soon)
            .map(drop),
        register
            .fail_grouping(&person("sam"), &claimed.run, failing("No."), soon)
            .map(drop),
    ] {
        let error = refused(call, ErrorCode::NotAllowed);
        assert_eq!(
            error.message,
            "Only a computer with its own token can take work."
        );
    }
    // A run that does not exist.
    let error = refused(
        register.complete_grouping(&sam, &"g_9".parse().unwrap(), handing_in(report()), soon),
        ErrorCode::NotFound,
    );
    assert_eq!(error.message, "There is no grouping run g_9.");
    assert!(read(&register, &rid(1)).epic.items.is_empty());

    // The holder hands it in.
    let done = complete(&register, &sam, &claimed.run, report(), soon);
    assert!(matches!(done.grouping.state, GroupingState::Done { .. }));
    assert!(read(&register, &rid(1)).epic.has(&issue(7100)));
    // Once is once.
    refused(
        register.complete_grouping(&sam, &claimed.run, handing_in(report()), soon),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_apply_a_report_as_the_machine_and_only_add() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7106), start);
    let changes = register.subscribe();
    let report = GroupingReport {
        new_categories: vec![NewCategoryEntry {
            name: "wallet".to_owned(),
            title: "Wallet".to_owned(),
            summary: "What people do in the wallets.".to_owned(),
        }],
        new_epics: vec![NewEpicEntry {
            key: "backups".to_owned(),
            title: "Wallet backups".to_owned(),
            summary: String::new(),
            category: "wallet".to_owned(),
            project: "dashpay/platform".to_owned(),
        }],
        joins: vec![
            joining("backups", "dashpay/platform#7100"),
            joining("backups", "dashpay/platform#7101"),
            joining("backups", "dashpay/platform#7102"),
            joining("R-1", "dashpay/platform#7103"),
        ],
        categories_set: vec![CategorySetting {
            epic: "R-2".to_owned(),
            category: "pqai".to_owned(),
        }],
        left_alone: 3,
        notes: " Three backup issues made one epic. ".to_owned(),
        areas_set: Vec::new(),
    };
    let finished = start + TimeDelta::minutes(12);
    let done = complete(&register, &sam, &claimed.run, report, finished);
    let expected = GroupingOutcome {
        categories_made: vec![category("wallet")],
        epics_made: vec![rid(3)],
        joined: 4,
        categories_set: 1,
        left_alone: 3,
        skipped: SkipCounts::default(),
        areas_set: 0,
    };
    assert_eq!(
        done.grouping.state,
        GroupingState::Done {
            outcome: expected.clone(),
            notes: "Three backup issues made one epic.".to_owned(),
            finished_at: finished,
        }
    );
    // One change for the whole report, of no one epic.
    let seen: Vec<_> = changes.try_iter().collect();
    assert_eq!(seen.len(), 1);
    assert!(matches!(
        seen[0].event,
        ChangeEvent::Roadmap { epic: None, .. }
    ));

    // What it made says who made it, and holds nothing.
    let made = read(&register, &rid(3)).epic;
    assert_eq!(made.title, "Wallet backups");
    assert_eq!(made.made_by, Source::Machine);
    assert_eq!(made.held, Held::default());
    assert_eq!(made.category, Some(category("wallet")));
    assert_eq!(made.anchor, None);
    assert_eq!(made.items.len(), 3);
    assert!(made.items.iter().all(|join| join.by == Source::Machine));
    let view = roadmap(&register, EpicFilter::Open);
    let wallet = view
        .categories
        .iter()
        .find(|entry| entry.category.name == category("wallet"))
        .unwrap();
    assert_eq!(wallet.category.made_by, Source::Machine);
    assert!(!wallet.category.held.title);
    assert_eq!(wallet.epics.len(), 1);
    // What was there says what it said: Sam's epics keep their titles,
    // and each got what the report gave it.
    let first = read(&register, &rid(1)).epic;
    assert_eq!(first.title, "Segwit");
    assert_eq!(first.made_by, Source::person(login("sam")));
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].by, Source::Machine);
    let second = read(&register, &rid(2)).epic;
    assert_eq!(second.category, Some(category("pqai")));
    assert!(!second.held.category);

    // The roadmap shows the run, and when the next may start.
    let last = view.last_grouping.unwrap();
    assert_eq!(last.id, claimed.run);
    assert!(matches!(&last.state, GroupingState::Done { outcome, .. } if outcome == &expected));
    assert_eq!(last.candidates, 7);
    // Read at noon on the 20th by the helper: the run is not an hour old.
    assert_eq!(last.next_by_person_at, Some(start + TimeDelta::hours(1)));
    assert_eq!(last.next_allowed_at, Some(start + TimeDelta::hours(20)));
    // An epic made by hand after it gets the next number.
    let next = create(&register, &person("ana"), "next", new_epic("Next"));
    assert_eq!(next.epic.id, rid(4));

    // The run is in the export, with what its thread was given.
    let export = register
        .operator_export(start + TimeDelta::hours(1))
        .unwrap();
    assert_eq!(export.grouping_runs.len(), 1);
    let kept = &export.grouping_runs[0];
    assert_eq!(kept.id, claimed.run);
    assert_eq!(kept.input, claimed.input);
    assert_eq!(kept.thread, Some(thread("thr_grouping")));
    assert_eq!(kept.model.as_deref(), Some("claude-fable-5-2"));
    assert_eq!(kept.started_by, login("sam"));
    assert_eq!(kept.claim.device.as_str(), "mac-sam");
}

#[test]
fn should_never_touch_what_a_person_holds_or_took_out_and_never_move_an_item() {
    let register = planned();
    let sam = mac("sam");
    let ana = person("ana");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7104), start);

    // While the thread works, people change the roadmap by hand. Ana puts
    // R-1 in no category on purpose, joins 7100 to R-2, and joins 7101 to
    // R-1 and takes it out again.
    register
        .update_epic(
            &ana,
            &rid(1),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Category(None)],
            },
            noon(2026, 12, 20),
        )
        .unwrap();
    join(&register, &ana, &rid(2), issue(7100));
    let joined = join(&register, &ana, &rid(1), issue(7101));
    register
        .leave_epic(
            &ana,
            &rid(1),
            LeaveEpicRequest {
                version: joined.epic.version,
                item: issue(7101),
            },
            noon(2026, 12, 20),
        )
        .unwrap();
    let before_first = read(&register, &rid(1)).epic;
    let before_second = read(&register, &rid(2)).epic;

    let report = GroupingReport {
        new_categories: vec![NewCategoryEntry {
            name: "pqai".to_owned(),
            title: "Something else".to_owned(),
            summary: "Renamed by the machine.".to_owned(),
        }],
        new_epics: vec![NewEpicEntry {
            key: "keys".to_owned(),
            title: "Key rotation".to_owned(),
            summary: String::new(),
            category: "gone".to_owned(),
            project: String::new(),
        }],
        joins: vec![
            // In R-2 by now: stays there.
            joining("R-1", "dashpay/platform#7100"),
            // Ana took it out of R-1: not joined to R-1 again.
            joining("R-1", "dashpay/platform#7101"),
            // Taken out of R-1 only: it may be in another epic.
            joining("keys", "dashpay/platform#7101"),
            joining("R-2", "dashpay/platform#7102"),
            // A second time in the same report: joined once.
            joining("R-2", "dashpay/platform#7102"),
        ],
        categories_set: vec![CategorySetting {
            epic: "R-1".to_owned(),
            category: "pqai".to_owned(),
        }],
        left_alone: 2,
        notes: String::new(),
        areas_set: Vec::new(),
    };
    let done = complete(
        &register,
        &sam,
        &claimed.run,
        report,
        start + TimeDelta::minutes(20),
    );
    let GroupingState::Done { outcome, .. } = done.grouping.state else {
        panic!("the run is not done");
    };
    assert_eq!(
        outcome.skipped,
        SkipCounts {
            held: 1,
            taken_out: 1,
            in_another_epic: 1,
            already_there: 1,
            closed_epic: 0,
            joined_twice: 1,
            unknown_category: 1,
            unknown_project: 0,
            refused: 0,
            areas_set: 0,
        }
    );
    assert_eq!(outcome.joined, 2);
    assert_eq!(outcome.categories_set, 0);
    assert_eq!(outcome.categories_made, Vec::new());
    assert_eq!(outcome.epics_made, vec![rid(3)]);

    // R-1 is exactly as Ana left it: not one field, not its version.
    assert_eq!(read(&register, &rid(1)).epic, before_first);
    // R-2 kept 7100, by Ana, and got 7102 from the machine.
    let second = read(&register, &rid(2)).epic;
    assert_eq!(second.items[0], before_second.items[0]);
    assert_eq!(second.items[0].by, Source::person(login("ana")));
    assert_eq!(second.items.len(), 2);
    assert_eq!(second.items[1].item, issue(7102));
    // The category that was there is as it was.
    let view = roadmap(&register, EpicFilter::Open);
    assert_eq!(view.categories.len(), 1);
    assert_eq!(view.categories[0].category.title, "PQAI");
    assert_eq!(
        view.categories[0].category.made_by,
        Source::person(login("sam"))
    );
    // The new epic was made in no category, with the item it could take.
    let keys = read(&register, &rid(3)).epic;
    assert_eq!(keys.category, None);
    assert_eq!(
        keys.items
            .iter()
            .map(|join| join.item.clone())
            .collect::<Vec<Item>>(),
        vec![issue(7101)]
    );
}

#[test]
fn should_refuse_a_report_that_does_not_fit_its_run_and_change_nothing() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7101), start);
    let changes = register.subscribe();
    let before = register.operator_export(start).unwrap();
    // One good join beside an item that was never offered, an epic that
    // is not there, and a model with no name.
    let report = GroupingReport {
        joins: vec![
            joining("R-1", "dashpay/platform#7100"),
            joining("R-1", "dashpay/platform#9999"),
            joining("R-7", "dashpay/platform#7101"),
        ],
        ..empty_report()
    };
    let error = refused(
        register.complete_grouping(
            &sam,
            &claimed.run,
            CompleteGroupingRequest {
                report,
                thread: thread("thr_grouping"),
                model: " ".to_owned(),
            },
            start + TimeDelta::minutes(5),
        ),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<&str> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["model", "joins[1].item", "joins[2].epic"]);
    // Nothing was applied, not even the join that was fine, and nobody
    // was told of a change.
    let after = register.operator_export(start).unwrap();
    assert_eq!(after.epics, before.epics);
    assert_eq!(after.categories, before.categories);
    assert_eq!(changes.try_iter().count(), 0);
    // The run is still its computer's, to fail.
    assert_eq!(after.grouping_runs[0].state, GroupingState::Running);
    let failed = register
        .fail_grouping(
            &sam,
            &claimed.run,
            failing(" The register did not accept the report. "),
            start + TimeDelta::minutes(6),
        )
        .unwrap();
    assert_eq!(
        failed.grouping.state,
        GroupingState::Failed {
            error: "The register did not accept the report.".to_owned(),
            at: start + TimeDelta::minutes(6),
        }
    );
    assert_eq!(changes.try_iter().count(), 1);
    let kept = register.operator_export(start).unwrap();
    assert_eq!(kept.grouping_runs[0].thread, Some(thread("thr_grouping")));
    assert_eq!(kept.epics, before.epics);
    let last = roadmap(&register, EpicFilter::Open).last_grouping.unwrap();
    assert!(matches!(last.state, GroupingState::Failed { .. }));
}

#[test]
fn should_not_start_a_run_with_nothing_to_group_or_with_too_much_sent() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    join(&register, &person("sam"), &rid(1), issue(7100));
    // The one issue sent is in an epic, and the register holds nothing
    // open of its own.
    let error = refused(
        register.claim_grouping(&sam, claiming(issues(7100..=7100), false), start),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        error.message,
        "There is nothing to group: everything is in an epic already."
    );
    // No run was recorded, so nothing waits twenty hours.
    assert_eq!(roadmap(&register, EpicFilter::Open).last_grouping, None);
    assert!(
        register
            .operator_export(start)
            .unwrap()
            .grouping_runs
            .is_empty()
    );

    let error = refused(
        register.claim_grouping(&sam, claiming(issues(1..=1001), false), start),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "candidates");

    // More than three hundred in no epic: the newest are kept, and the
    // rest are counted, with the ones the app said it could not send.
    let claimed = register
        .claim_grouping(
            &sam,
            ClaimGroupingRequest {
                left_out_count: 5,
                ..claiming(issues(1..=320), false)
            },
            start,
        )
        .unwrap();
    assert_eq!(claimed.input.candidates.len(), 300);
    assert_eq!(claimed.input.left_out_count, 25);
    assert_eq!(
        roadmap(&register, EpicFilter::Open)
            .last_grouping
            .unwrap()
            .left_out_count,
        25
    );
}

#[test]
fn should_refuse_an_agents_device_every_grouping_call() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7101), start);
    // The same person, the same device id even: only the kind differs.
    let agent = mac("sam").with_kind(decisions_core::api::DeviceKind::Agent);
    let report = GroupingReport {
        joins: vec![joining("R-1", "dashpay/platform#7100")],
        ..empty_report()
    };
    let calls = [
        (
            "claimGrouping",
            register
                .claim_grouping(&agent, claiming(issues(1..=2), true), start)
                .map(drop),
        ),
        (
            "completeGrouping",
            register
                .complete_grouping(&agent, &claimed.run, handing_in(report), start)
                .map(drop),
        ),
        (
            "failGrouping",
            register
                .fail_grouping(&agent, &claimed.run, failing("No."), start)
                .map(drop),
        ),
    ];
    for (call, result) in calls {
        let error = refused(result, ErrorCode::NotAllowed);
        assert_eq!(
            error.message,
            format!(
                "An agent's token cannot do this ({call}). Only a person can, signed in on a \
                 device of their own."
            )
        );
    }
    // Nothing was handed in, and the run is still running.
    assert!(read(&register, &rid(1)).epic.items.is_empty());
    assert_eq!(
        roadmap(&register, EpicFilter::Open)
            .last_grouping
            .unwrap()
            .state,
        GroupingState::Running
    );
    // An agent's device can still read the roadmap, with the run on it.
    let seen = register
        .read_roadmap(&agent, Default::default(), start)
        .unwrap();
    assert!(seen.last_grouping.is_some());
}

#[test]
fn should_keep_the_grouping_out_of_a_restricted_local_register() {
    let register = local();
    let sam = mac("sam");
    let now = noon(2026, 12, 20);
    let run: GroupingRunId = "g_1".parse().unwrap();
    for result in [
        register
            .claim_grouping(&sam, claiming(issues(1..=2), true), now)
            .map(drop),
        register
            .complete_grouping(&sam, &run, handing_in(empty_report()), now)
            .map(drop),
        register
            .fail_grouping(&sam, &run, failing("No."), now)
            .map(drop),
    ] {
        let error = refused(result, ErrorCode::NotAllowed);
        assert_eq!(
            error.message,
            "The roadmap lives in the team's register, not on one computer."
        );
    }
}

#[test]
fn should_make_an_epic_with_the_project_a_report_names_and_no_issue() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let claimed = claim(&register, &sam, issues(7100..=7102), start);
    // The run was given issues of dashpay/platform, and no epic names a
    // repository: that is the one repository a new epic can be about.
    let about = |key: &str, project: &str| NewEpicEntry {
        key: key.to_owned(),
        title: "Proofs".to_owned(),
        summary: "Smaller proofs.".to_owned(),
        category: String::new(),
        project: project.to_owned(),
    };
    let report = GroupingReport {
        new_epics: vec![
            about("a", "dashpay/platform"),
            about("b", "dashpay/grovedb"),
        ],
        ..empty_report()
    };
    let done = complete(&register, &sam, &claimed.run, report, start);
    let proofs = |project: Option<&str>, number: u64| {
        decisions_core::Epic::from_new(
            NewEpic {
                title: "Proofs".to_owned(),
                summary: Some("Smaller proofs.".to_owned()),
                category: None,
                project: project.map(repo),
                anchor: None,
                areas: Vec::new(),
                release: None,
            },
            rid(number),
            Source::Machine,
            start,
        )
        .unwrap()
    };
    assert_eq!(
        read(&register, &rid(3)).epic,
        proofs(Some("dashpay/platform"), 3)
    );
    // A repository the thread was never given is not kept: the epic is
    // made with no project, and that is counted.
    assert_eq!(read(&register, &rid(4)).epic, proofs(None, 4));
    let GroupingState::Done { outcome, .. } = done.grouping.state else {
        panic!("the run is not done");
    };
    assert_eq!(outcome.epics_made, vec![rid(3), rid(4)]);
    assert_eq!(
        outcome.skipped,
        SkipCounts {
            unknown_project: 1,
            ..SkipCounts::default()
        }
    );
}

#[test]
fn should_join_nothing_to_a_closed_epic_and_a_candidate_to_one_epic_only() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    // R-2 is done by the time the report comes back. A decision waits.
    filed_and_graded(&register, "host", filing());
    let claimed = claim(&register, &sam, issues(7100..=7101), start);
    assert!(
        claimed
            .input
            .candidates
            .iter()
            .any(|candidate| candidate.reference == "D-1")
    );
    register
        .update_epic(
            &person("ana"),
            &rid(2),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::State(decisions_core::roadmap::StateKind::Done)],
            },
            start,
        )
        .unwrap();
    create(&register, &person("sam"), "wallet", new_epic("Wallet"));
    let before = read(&register, &rid(2)).epic;

    let report = GroupingReport {
        joins: vec![
            // To a closed epic: not made.
            joining("R-2", "dashpay/platform#7100"),
            // A decision could be in many epics. One report puts it in
            // one: the second join is not made.
            joining("R-1", "D-1"),
            joining("R-2", "D-1"),
            joining("R-1", "dashpay/platform#7101"),
        ],
        ..empty_report()
    };
    let done = complete(&register, &sam, &claimed.run, report, start);
    let GroupingState::Done { outcome, .. } = done.grouping.state else {
        panic!("the run is not done");
    };
    assert_eq!(outcome.joined, 2);
    assert_eq!(
        outcome.skipped,
        SkipCounts {
            closed_epic: 1,
            joined_twice: 1,
            ..SkipCounts::default()
        }
    );
    assert_eq!(read(&register, &rid(2)).epic, before);
    let first = read(&register, &rid(1)).epic;
    assert_eq!(first.items.len(), 2);
    assert!(first.has(&issue(7101)));
}

#[test]
fn should_answer_a_claim_asked_again_with_the_same_run_and_record_nothing_new() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let asked = ClaimGroupingRequest {
        key: key("grouping-lost-answer"),
        ..claiming(issues(7100..=7102), false)
    };
    let first = register.claim_grouping(&sam, asked.clone(), start).unwrap();
    let changes = register.subscribe();

    // The answer was lost, so Sam's computer asks again with the key. It
    // gets the same run, the same input and the same hold, although a run
    // is in flight and whatever it sends as candidates this time.
    let later = start + TimeDelta::minutes(7);
    let again = register
        .claim_grouping(
            &sam,
            ClaimGroupingRequest {
                candidates: Vec::new(),
                requested_by_person: true,
                ..asked.clone()
            },
            later,
        )
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(again.lease_until, start + TimeDelta::hours(3));
    // Nothing new is recorded: one run, started when it started, and not
    // one more change.
    let export = register.operator_export(later).unwrap();
    assert_eq!(export.grouping_runs.len(), 1);
    assert_eq!(export.grouping_runs[0].started_at, start);
    assert!(!export.grouping_runs[0].requested_by_person);
    assert_eq!(changes.try_iter().count(), 0);

    // Only the computer that holds the run gets it again: not another
    // computer of Sam's, and the key is Sam's alone.
    let error = refused(
        register.claim_grouping(&on("sam", "laptop"), asked.clone(), later),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Sam's mac-sam holds this grouping run, not the computer that is reporting."
    );
    refused(
        register.claim_grouping(&mac("ana"), asked.clone(), later),
        ErrorCode::InvalidTransition,
    );
    // Another key is another claim, refused while the run is in flight.
    refused(
        register.claim_grouping(&sam, claiming(issues(7100..=7102), false), later),
        ErrorCode::InvalidTransition,
    );
    // The key of something else is no key for a grouping run.
    create(&register, &person("sam"), "wallet", new_epic("Wallet"));
    let error = refused(
        register.claim_grouping(
            &sam,
            ClaimGroupingRequest {
                key: key("epic-wallet-0000"),
                ..asked.clone()
            },
            later,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "key");

    // Once the hold has run out the key hands the run out no more:
    // another run may start then, and no thread is to start for this one.
    let error = refused(
        register.claim_grouping(&sam, asked.clone(), start + TimeDelta::hours(3)),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(error.message, "This grouping run is already over.");
    // Nor once the run is over, and it starts nothing.
    register
        .fail_grouping(&sam, &first.run, failing("The thread failed."), later)
        .unwrap();
    let error = refused(
        register.claim_grouping(&sam, asked, start + TimeDelta::hours(30)),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(error.message, "This grouping run is already over.");
    assert_eq!(
        register.operator_export(later).unwrap().grouping_runs.len(),
        1
    );
}

#[test]
fn should_not_make_the_team_wait_twenty_hours_after_a_run_that_never_had_a_thread() {
    let register = planned();
    let sam = mac("sam");
    let start = noon(2026, 12, 20);
    let first = claim(&register, &sam, issues(7100..=7102), start);
    // Sam's computer could not start the thread, and is sure of it.
    let failed = register
        .fail_grouping(
            &sam,
            &first.run,
            FailGroupingRequest {
                error: "T3 Code could not start the thread: it is not running.".to_owned(),
                thread: None,
                no_thread: true,
            },
            start + TimeDelta::minutes(1),
        )
        .unwrap();
    assert_eq!(
        failed.grouping.next_allowed_at,
        Some(start + TimeDelta::hours(1))
    );
    assert!(register.operator_export(start).unwrap().grouping_runs[0].no_thread);
    // The next run may start by itself once the hour a person waits has
    // passed, on anyone's computer. Not sooner.
    let error = refused(
        register.claim_grouping(
            &mac("ana"),
            claiming(issues(7100..=7102), false),
            start + TimeDelta::minutes(59),
        ),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        error.message,
        "The roadmap was last grouped at 2026-12-20 12:00:00 UTC. That run failed before a \
         thread was started for it, so the next one may start once it is an hour old. The next \
         run may start at 2026-12-20 13:00:00 UTC."
    );
    let second = claim(
        &register,
        &mac("ana"),
        issues(7100..=7102),
        start + TimeDelta::hours(1),
    );
    assert_eq!(second.run.as_str(), "g_2");

    // A run that fails with nothing said about its thread keeps the twenty
    // hours: a thread may have run.
    let failed = register
        .fail_grouping(
            &mac("ana"),
            &second.run,
            FailGroupingRequest {
                error: "T3 Code gave no answer within 180 seconds.".to_owned(),
                thread: None,
                no_thread: false,
            },
            start + TimeDelta::hours(1) + TimeDelta::minutes(1),
        )
        .unwrap();
    assert_eq!(
        failed.grouping.next_allowed_at,
        Some(start + TimeDelta::hours(21))
    );
    refused(
        register.claim_grouping(
            &sam,
            claiming(issues(7100..=7102), false),
            start + TimeDelta::hours(20),
        ),
        ErrorCode::InvalidTransition,
    );
}
