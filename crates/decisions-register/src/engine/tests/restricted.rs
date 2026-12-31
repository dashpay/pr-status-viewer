//! Restricted decisions in the team's register: kept with the others,
//! numbered with them, and there only for DCG team members, the decider and
//! whoever filed it.
//!
//! `sam` decides and `ana` files, neither marked as a DCG team member;
//! `max` is one; `bob` is on the list and nothing more.

use decisions_core::action::ActionKind;
use decisions_core::api::*;
use decisions_core::decision::{Level, Visibility};
use decisions_core::edit::FieldChange;
use decisions_core::grading::GradingEffort;
use decisions_core::ids::DecisionId;
use decisions_core::link::{LinkTarget, NewLink, PullRequestState};
use decisions_core::outcome::Answer;
use decisions_core::roadmap::{IssueRef, Item};
use decisions_core::status::DeferUntil;
use pretty_assertions::assert_eq;
use serde::Serialize;

use super::refused;
use super::roadmap::{create, new_epic};
use crate::testing::{
    at, decide, did, file, filing, grade, key, login, mac, option, option_id, person, repo,
    report_for, sha, team, thread,
};
use crate::{Caller, Register};

/// A word that is in every text of the restricted decision, and nowhere
/// else.
const SECRET: &str = "Quagmire";

fn max() -> Caller {
    mac("max").with_dcg()
}

/// `D-1`, a team decision of sam's that blocks a pull request and an epic
/// issue, and `S-2`, a restricted one that ana filed for sam. `S-2` blocks
/// the same two and `D-1`, waits on `D-1`, and must agree with it.
fn register() -> Register {
    let register = team();
    for name in ["max", "eve"] {
        register
            .operator_add_person(
                &login(name),
                false,
                crate::Marks {
                    dcg: Some(name == "max"),
                    ..Default::default()
                },
                at(-50),
            )
            .unwrap();
    }
    let blocks = || {
        vec![
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 9)),
            NewLink::blocks(LinkTarget::Epic {
                repo: repo("dashpay/platform"),
                number: 7020,
                release: false,
                next_step: false,
            }),
        ]
    };
    let mut open = filing();
    open.links = blocks();
    file(&register, &mac("ana"), "team", open, 0);

    let mut secret = filing();
    secret.visibility = Visibility::Restricted;
    secret.question = format!("Is the {SECRET} finding fixed before the release?");
    secret.why_it_matters = format!("{SECRET} is not public.");
    for option in &mut secret.options {
        option.title = format!("{SECRET} {}", option.id);
    }
    secret.links = blocks();
    secret.links.extend([
        NewLink::blocks(LinkTarget::Thread {
            thread: thread("t-waiting"),
        }),
        NewLink::blocks(LinkTarget::Decision {
            decision: did("D-1"),
        }),
        NewLink::blocked_by(LinkTarget::Decision {
            decision: did("D-1"),
        }),
    ]);
    secret.linked_decisions = vec![did("D-1")];
    let filed = file(&register, &mac("ana"), "secret", secret, 1);
    assert_eq!(filed.decision.id.as_str(), "S-2");
    register
}

fn read(register: &Register, who: &Caller, id: &str) -> Result<DecisionView, ApiError> {
    register
        .read_decision(who, &did(id), at(20))
        .map(|answer| answer.decision)
}

/// Nothing of the restricted decision is in `answer`: not its text, and not
/// that there is one.
fn says_nothing<T: Serialize>(what: &str, answer: &T) {
    let text = serde_json::to_string(answer).unwrap();
    assert!(!text.contains(SECRET), "{what} shows its text: {text}");
    assert!(!text.contains("S-2"), "{what} shows its id: {text}");
    assert!(!text.contains("D-2"), "{what} shows its number: {text}");
}

#[test]
fn should_number_restricted_and_team_decisions_in_one_row() {
    let register = register();
    let next = file(&register, &mac("ana"), "next", filing(), 2);
    assert_eq!(next.decision.id.as_str(), "D-3");
    // One decision, whichever letter it is asked for with.
    for id in ["S-2", "D-2"] {
        let found = read(&register, &max(), id).unwrap();
        assert_eq!(found.decision.id.as_str(), "S-2");
        assert_eq!(found.decision.visibility, Visibility::Restricted);
    }
}

#[test]
fn should_let_only_dcg_members_the_decider_and_the_filer_read_it() {
    let register = register();
    for reader in [
        max(),
        max().with_kind(DeviceKind::Agent),
        person("sam"),
        mac("ana"),
    ] {
        assert!(read(&register, &reader, "S-2").is_ok(), "{reader:?}");
    }
    for outsider in [person("bob"), mac("eve"), person("bob").with_admin()] {
        for id in ["S-2", "D-2"] {
            let hidden = refused(read(&register, &outsider, id), ErrorCode::NotFound);
            // In the very words of one that was never filed.
            let missing = refused(read(&register, &outsider, "D-99"), ErrorCode::NotFound);
            assert_eq!(hidden.message, missing.message.replace("D-99", id));
        }
    }
}

#[test]
fn should_answer_an_older_program_as_if_there_were_none() {
    let register = register();
    // Its own person's, and a DCG team member's: it could read neither.
    for old in [person("sam"), max()] {
        let old = old.knowing_restricted(false);
        refused(read(&register, &old, "S-2"), ErrorCode::NotFound);
        let list = register
            .list_decisions(&old, ListDecisionsQuery::default(), at(20))
            .unwrap();
        says_nothing("the list", &list);
        let log = register
            .list_events(&old, ListEventsQuery::default())
            .unwrap();
        says_nothing("the log", &log);
        for change in register.changes_after(0, 100).unwrap() {
            if change.visible_to_caller(&old) {
                says_nothing("a change", &change.event);
            }
        }
    }
    let mut filing = filing();
    filing.visibility = Visibility::Restricted;
    let error = refused(
        register.file_decision(
            &mac("ana").knowing_restricted(false),
            FileDecisionRequest {
                key: key("from-an-old-one"),
                filing,
                thread: None,
                moved: None,
            },
            at(3),
        ),
        ErrorCode::NotAllowed,
    );
    assert!(error.message.contains("Update it first"), "{error:?}");
}

#[test]
fn should_show_nothing_of_it_in_any_read_of_someone_else() {
    let register = register();
    let mut epic = new_epic("Limits");
    epic.anchor = Some(IssueRef {
        repo: repo("dashpay/platform"),
        number: 7020,
    });
    // In the answer to a change too, whoever makes it.
    let made = create(&register, &max(), "limits", epic);
    assert_eq!(made.in_the_way.decisions, vec![did("D-1")]);
    says_nothing("a new epic", &made);
    grade(&register, &max(), &did("S-2"), 5);
    register
        .add_comment(
            &max(),
            &did("S-2"),
            AddCommentRequest {
                text: format!("{SECRET} again."),
                kind: Default::default(),
            },
            at(6),
        )
        .unwrap();
    let bob = mac("bob");
    let now = at(20);

    for order in [ListOrder::Importance, ListOrder::Recent, ListOrder::Frees] {
        let query = ListDecisionsQuery {
            order: Some(order),
            ..Default::default()
        };
        let list = register.list_decisions(&bob, query, now).unwrap();
        assert_eq!(list.items.len(), 1);
        says_nothing("the list", &list);
    }
    let search = ListDecisionsQuery {
        text: Some(SECRET.to_owned()),
        ..Default::default()
    };
    let found = register.list_decisions(&bob, search, now).unwrap();
    assert!(found.items.is_empty());
    let query = |text: &str| FindDecisionsQuery {
        text: text.to_owned(),
        project: None,
        decider: None,
        include_closed: None,
        limit: None,
    };
    let found = register
        .find_decisions(&bob, query(&format!("{SECRET} service")), now)
        .unwrap();
    says_nothing("find", &found);
    says_nothing("D-1", &read(&register, &bob, "D-1").unwrap());

    let log = register
        .list_events(&bob, ListEventsQuery::default())
        .unwrap();
    assert!(!log.items.is_empty());
    says_nothing("the log", &log);
    for id in ["S-2", "D-2"] {
        let history = ListEventsQuery {
            decision: Some(did(id)),
            ..Default::default()
        };
        let history = register.list_events(&bob, history).unwrap();
        assert!(history.items.is_empty(), "{history:?}");
    }
    let one = ListEventsQuery {
        limit: Some(1),
        ..Default::default()
    };
    // A page is full although the newest lines are left out of it.
    assert_eq!(register.list_events(&bob, one).unwrap().items.len(), 1);

    let mut told = 0;
    for change in register.changes_after(0, 1_000).unwrap() {
        if change.visible_to_caller(&bob) {
            says_nothing("a change", &change.event);
            told += 1;
        }
    }
    assert!(told > 0);

    // What everybody looks at leaves it out for everybody.
    for reader in [&bob, &max()] {
        let roadmap = register
            .read_roadmap(reader, ReadRoadmapQuery::default(), now)
            .unwrap();
        says_nothing("the roadmap", &roadmap);
        let feed = register
            .read_feed(reader, ReadFeedQuery::default(), now)
            .unwrap();
        assert_eq!(feed.items.len(), 1);
        says_nothing("the feed", &feed);
    }

    let admin = person("bob").with_admin();
    says_nothing("the export", &register.export(&admin, now).unwrap());
    let whole = register.export(&max().with_admin(), now).unwrap();
    assert_eq!(whole.decisions.len(), 2);
    assert_eq!(whole.gradings.len(), 1);
    assert!(
        whole
            .events
            .iter()
            .any(|event| event.decision.as_str() == "S-2")
    );
}

#[test]
fn should_refuse_every_call_about_it_from_someone_else_as_not_found() {
    let register = register();
    let sam = read(&register, &person("sam"), "S-2").unwrap().decision;
    let bob = mac("bob");
    let now = at(20);
    let version = sam.version;
    let mut answers: Vec<(&str, Option<ApiError>)> = Vec::new();
    for id in [did("S-2"), did("D-2")] {
        let id = &id;
        answers.extend([
            (
                "update",
                register
                    .update_decision(
                        &bob,
                        id,
                        UpdateDecisionRequest {
                            expected_version: version,
                            changes: vec![FieldChange::CannotBeUndone(true)],
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "add an option",
                register
                    .add_option(
                        &bob,
                        id,
                        AddOptionRequest {
                            expected_version: version,
                            option: option("C"),
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "edit an option",
                register
                    .edit_option(
                        &bob,
                        id,
                        &option_id("A"),
                        EditOptionRequest {
                            expected_version: version,
                            option: option("A"),
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "remove an option",
                register
                    .remove_option(
                        &bob,
                        id,
                        &option_id("A"),
                        VersionQuery {
                            expected_version: version,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "add a link",
                register
                    .add_link(
                        &bob,
                        id,
                        AddLinkRequest {
                            expected_version: version,
                            link: NewLink::blocks(LinkTarget::Thread {
                                thread: thread("t-bob"),
                            }),
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "remove a link",
                register
                    .remove_link(
                        &bob,
                        id,
                        &sam.links[0].id,
                        VersionQuery {
                            expected_version: version,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "hand in a grading",
                register
                    .submit_grading(
                        &bob,
                        id,
                        SubmitGradingRequest {
                            report: report_for(&sam),
                            model: "claude-fable-5-2".to_owned(),
                            effort: GradingEffort::High,
                            read_at: Vec::new(),
                            thread: thread("t-bob"),
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "ask for a grading",
                register
                    .request_regrade(&bob, id, RegradeRequest::default(), now)
                    .err(),
            ),
            (
                "cancel a grading",
                register
                    .cancel_grading(&bob, id, CancelGradingRequest::default(), now)
                    .err(),
            ),
            (
                "preview an answer",
                register
                    .preview_plan(
                        &bob,
                        id,
                        PreviewPlanRequest {
                            answer: Answer::option(option_id("A")),
                            note: None,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "answer",
                register
                    .record_outcome(
                        &bob,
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
                    .err(),
            ),
            (
                "list its actions",
                register
                    .list_decision_actions(&bob, id, Empty {}, now)
                    .err(),
            ),
            (
                "decide it with others",
                register
                    .decide_together(
                        &bob,
                        id,
                        DecideTogetherRequest {
                            expected_version: version,
                            step: decisions_core::together::TogetherStep::Involve {
                                login: login("bob"),
                            },
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "confirm its plan",
                register
                    .confirm_plan(
                        &bob,
                        id,
                        ConfirmPlanRequest {
                            expected_version: version,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "put it aside",
                register
                    .defer(
                        &bob,
                        id,
                        DeferRequest {
                            expected_version: version,
                            until: DeferUntil::Date { at: at(99) },
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "bring it back",
                register
                    .resume(
                        &bob,
                        id,
                        ResumeRequest {
                            expected_version: version,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "withdraw it",
                register
                    .withdraw(
                        &bob,
                        id,
                        WithdrawRequest {
                            expected_version: version,
                            reason: None,
                            thread: None,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "replace it",
                register
                    .replace(
                        &bob,
                        id,
                        ReplaceRequest {
                            expected_version: version,
                            by: did("D-1"),
                            reason: None,
                            thread: None,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "change who can read it",
                register
                    .change_decision_type(
                        &bob,
                        id,
                        ChangeTypeRequest {
                            expected_version: version,
                            visibility: Visibility::Team,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "mark it not a decision",
                register
                    .mark_not_a_decision(
                        &bob,
                        id,
                        NotADecisionRequest {
                            expected_version: version,
                            reason: None,
                            thread: None,
                        },
                        now,
                    )
                    .err(),
            ),
            (
                "comment",
                register
                    .add_comment(
                        &bob,
                        id,
                        AddCommentRequest {
                            text: "Hello?".to_owned(),
                            kind: Default::default(),
                        },
                        now,
                    )
                    .err(),
            ),
        ]);
    }
    for (what, error) in answers {
        let error = error.unwrap_or_else(|| panic!("bob could {what}"));
        assert_eq!(error.code, ErrorCode::NotFound, "{what}: {error:?}");
        assert!(!error.message.contains(SECRET), "{what}: {error:?}");
        // What it knows of the version would say that there is one.
        assert!(error.problems.is_empty(), "{what}: {error:?}");
    }
    assert_eq!(
        read(&register, &person("sam"), "S-2").unwrap().decision,
        sam
    );
}

#[test]
fn should_note_a_pull_request_everywhere_and_name_only_what_the_reporter_may_read() {
    let register = register();
    let seen = register
        .report_pull_requests(
            &mac("bob"),
            ReportPullRequestsRequest {
                pull_requests: vec![PullRequestReport {
                    repo: repo("dashpay/platform"),
                    number: 9,
                    state: PullRequestState::Open,
                    head: Some(sha('a')),
                    observed_at: at(5),
                }],
            },
            at(5),
        )
        .unwrap();
    assert_eq!(seen.changed, vec![DecisionId::service(1)]);
    let held = read(&register, &max(), "S-2").unwrap().decision;
    assert!(held.links.iter().any(|link| matches!(
        &link.target,
        LinkTarget::PullRequest { observed: Some(observed), .. }
            if observed.head == Some(sha('a'))
    )));
}

#[test]
fn should_keep_a_team_decision_as_it_would_be_without_the_restricted_one() {
    let register = register();
    let alone = team();
    let mut open = filing();
    open.links = register
        .read_decision(&person("bob"), &did("D-1"), at(2))
        .unwrap()
        .decision
        .decision
        .links
        .iter()
        .map(|link| NewLink {
            target: link.target.clone(),
            direction: link.direction,
            on_choice: Vec::new(),
        })
        .collect();
    let expected = file(&alone, &mac("ana"), "team", open, 0);

    // What it frees counts the restricted one that waits on it only for
    // someone who may read that.
    let seen = read(&register, &person("bob"), "D-1").unwrap();
    assert_eq!(seen.frees, expected.frees);
    assert_eq!(seen.level, expected.level);
    assert_eq!(seen.decision.importance.level, Level::Medium);
    // Neither the plan of its answer nor what its grader is given names it.
    register
        .request_regrade(&max(), &did("D-1"), RegradeRequest::default(), at(3))
        .unwrap();
    let jobs = register
        .list_jobs(&max(), ListJobsQuery::default(), at(3))
        .unwrap()
        .jobs;
    let claimed = register
        .claim_job(&max(), &jobs[0].id, ClaimRequest::default(), at(3))
        .unwrap();
    says_nothing("the grader's input", &claimed.input);
    let now = read(&register, &max(), "D-1").unwrap();
    says_nothing("the plan", &decide(&register, &now, "A", 4));
}

#[test]
fn should_answer_it_without_a_word_in_public() {
    let register = register();
    let view = read(&register, &person("sam"), "S-2").unwrap();
    let actions = decide(&register, &view, "A", 5);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action.kind, ActionKind::Comment { .. }))
    );
    let message = actions
        .iter()
        .find_map(|action| match &action.kind {
            ActionKind::MessageThread { text, .. } => Some(text),
            _ => None,
        })
        .expect("the waiting thread is told");
    assert!(message.contains("Decision S-2 has been answered"));
    assert!(message.contains("Do not name or quote it in a pull request"));

    let decided = read(&register, &person("sam"), "S-2").unwrap().decision;
    register
        .confirm_plan(
            &person("sam"),
            &did("S-2"),
            ConfirmPlanRequest {
                expected_version: decided.version,
            },
            at(6),
        )
        .unwrap();
    // `D-1` waited on it, and its history does not say what on.
    let history = register
        .list_events(
            &person("bob"),
            ListEventsQuery {
                decision: Some(did("D-1")),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(history.items.len(), 1, "{history:?}");

    // Another one that waits on it, which sam may not read, is not named
    // to them either.
    let mut other = filing();
    other.visibility = Visibility::Restricted;
    other.decider = Some(login("eve"));
    other.links = vec![NewLink::blocked_by(LinkTarget::Decision {
        decision: did("S-3"),
    })];
    let mut asked = filing();
    asked.visibility = Visibility::Restricted;
    let asked = file(&register, &mac("ana"), "asked", asked, 6);
    assert_eq!(asked.decision.id.as_str(), "S-3");
    file(&register, &max(), "other", other, 6);
    let view = read(&register, &person("sam"), "S-3").unwrap();
    assert_eq!(decide(&register, &view, "A", 6), Vec::new());

    // The message is for ana's computers, who added the link; nobody
    // else's are offered it.
    let mine = register
        .list_actions(&mac("ana"), ListActionsQuery::default(), at(7))
        .unwrap()
        .actions;
    assert_eq!(mine.len(), 1);
    let old = mac("ana").knowing_restricted(false);
    let hers = register
        .list_actions(&old, ListActionsQuery::default(), at(7))
        .unwrap();
    assert!(hers.actions.is_empty());
    refused(
        register.claim_action(&old, &mine[0].id, ClaimRequest::default(), at(7)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_keep_the_names_of_restricted_decisions_out_of_team_records() {
    let register = register();
    let naming = |id: &str| {
        let mut naming = filing();
        naming.linked_decisions = vec![did(id)];
        naming
    };
    let try_filing = |who: &Caller, name: &str, id: &str| {
        register.file_decision(
            who,
            FileDecisionRequest {
                key: key(&format!("naming-{name}")),
                filing: naming(id),
                thread: None,
                moved: None,
            },
            at(3),
        )
    };
    // By its letter, and by its number for someone who can see what it is.
    refused(
        try_filing(&mac("bob"), "one", "S-2"),
        ErrorCode::InvalidInput,
    );
    let error = refused(try_filing(&max(), "two", "D-2"), ErrorCode::InvalidInput);
    assert_eq!(error.problems[0].field, "linkedDecisions");
    // Bob learns nothing by trying numbers: D-2 is as good as D-99 to him.
    assert!(try_filing(&mac("bob"), "three", "D-2").is_ok());
    assert!(try_filing(&mac("bob"), "four", "D-99").is_ok());

    let link = |id: &str| AddLinkRequest {
        expected_version: 1,
        link: NewLink::blocks(LinkTarget::Decision { decision: did(id) }),
    };
    refused(
        register.add_link(&mac("ana"), &did("D-1"), link("D-2"), at(4)),
        ErrorCode::InvalidInput,
    );
    for by in ["S-2", "D-2"] {
        refused(
            register.replace(
                &person("sam"),
                &did("D-1"),
                ReplaceRequest {
                    expected_version: 1,
                    by: did(by),
                    reason: None,
                    thread: None,
                },
                at(4),
            ),
            ErrorCode::InvalidTransition,
        );
    }
    let epic = create(&register, &person("sam"), "limits", new_epic("Limits"));
    for (who, id) in [(max(), "S-2"), (person("bob"), "D-2")] {
        let join = JoinEpicRequest {
            version: epic.epic.version,
            item: Item::Decision { decision: did(id) },
            move_here: false,
        };
        let error = refused(
            register.join_epic(&who, &epic.epic.id, join, at(5)),
            ErrorCode::InvalidInput,
        );
        assert!(!format!("{error:?}").contains(SECRET));
    }
}

fn change(
    register: &Register,
    who: &Caller,
    id: &str,
    visibility: Visibility,
    minute: i64,
) -> Result<DecisionView, ApiError> {
    let expected_version = read(register, who, id)?.decision.version;
    register
        .change_decision_type(
            who,
            &did(id),
            ChangeTypeRequest {
                expected_version,
                visibility,
            },
            at(minute),
        )
        .map(|answer| answer.decision)
}

fn history(register: &Register, who: &Caller, id: &str) -> Vec<String> {
    let query = ListEventsQuery {
        decision: Some(did(id)),
        ..Default::default()
    };
    let page = register.list_events(who, query).unwrap();
    page.items
        .into_iter()
        .map(|entry| entry.event.summary)
        .collect()
}

#[test]
fn should_take_a_team_decision_away_from_everyone_else_and_keep_its_number() {
    let register = register();
    let bob = person("bob");
    let last = register.latest_seq().unwrap();
    let made = change(&register, &person("sam"), "D-1", Visibility::Restricted, 5).unwrap();
    assert_eq!(made.decision.id.as_str(), "S-1");
    assert_eq!(made.decision.version, 2);
    // The old id still opens it, for those who may read it.
    let found = read(&register, &max(), "D-1").unwrap();
    assert_eq!(found.decision.id.as_str(), "S-1");
    for id in ["D-1", "S-1"] {
        refused(read(&register, &bob, id), ErrorCode::NotFound);
        assert!(history(&register, &bob, id).is_empty());
    }
    let list = register
        .list_decisions(&bob, ListDecisionsQuery::default(), at(6))
        .unwrap();
    assert!(list.items.is_empty());

    // Bob is told that the one he knew changed, and nothing about what it
    // is now, so that his screens let it go.
    let told: Vec<ChangeEvent> = register
        .changes_after(last, 100)
        .unwrap()
        .into_iter()
        .filter(|change| change.visible_to_caller(&bob))
        .map(|change| change.event)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(matches!(
        &told[0],
        ChangeEvent::Decision { decision, .. } if decision.as_str() == "D-1"
    ));
    assert_eq!(
        history(&register, &max(), "S-1")[0],
        "Made restricted. Only DCG team members, its decider, whoever filed it and any colleague involved can read it now."
    );
}

#[test]
fn should_keep_what_was_said_while_it_was_restricted_with_its_readers() {
    let register = register();
    let comment = |text: String, minute: i64| {
        register
            .add_comment(
                &max(),
                &did("S-2"),
                AddCommentRequest {
                    text,
                    kind: Default::default(),
                },
                at(minute),
            )
            .unwrap()
    };
    comment(format!("{SECRET} is fixed in the fork."), 4);
    let shown = change(&register, &person("sam"), "S-2", Visibility::Team, 5).unwrap();
    assert_eq!(shown.decision.id.as_str(), "D-2");
    comment("It is public now.".to_owned(), 6);

    let bob = person("bob");
    assert!(read(&register, &bob, "D-2").is_ok());
    let seen = history(&register, &bob, "D-2");
    assert_eq!(
        seen,
        vec![
            "It is public now.".to_owned(),
            "Shown to the whole team. Before, it was restricted.".to_owned(),
        ]
    );
    assert_eq!(history(&register, &max(), "D-2").len(), 4);
    assert_eq!(history(&register, &person("sam"), "D-2").len(), 4);
    // The export of an admin who could not read it then leaves it out too.
    let export = register.export(&bob.with_admin(), at(7)).unwrap();
    assert!(
        !export
            .events
            .iter()
            .any(|event| event.summary.contains("fixed in the fork"))
    );
}

#[test]
fn should_let_only_the_decider_on_their_own_device_change_the_type() {
    let register = register();
    for (who, code) in [
        // Who filed it is not enough, and nor is being a DCG team member.
        (mac("ana"), ErrorCode::NotTheDecider),
        (max(), ErrorCode::NotTheDecider),
        (
            mac("sam").with_kind(DeviceKind::Agent),
            ErrorCode::NotAllowed,
        ),
        (mac("sam").knowing_restricted(false), ErrorCode::NotAllowed),
    ] {
        refused(
            change(&register, &who, "D-1", Visibility::Restricted, 5),
            code,
        );
    }
    let sam = person("sam");
    for to in [Visibility::Team, Visibility::Local] {
        refused(
            change(&register, &sam, "D-1", to, 5),
            ErrorCode::InvalidInput,
        );
    }
    // Shown to everyone it may not name a restricted one.
    let mut other = filing();
    other.visibility = Visibility::Restricted;
    other.linked_decisions = vec![did("S-2")];
    file(&register, &mac("ana"), "names-one", other, 5);
    let error = refused(
        change(&register, &sam, "S-3", Visibility::Team, 6),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "A team decision cannot name the restricted decision S-2."
    );
    // One that was closed long ago can still be made restricted.
    let held = read(&register, &sam, "D-1").unwrap().decision;
    register
        .withdraw(
            &sam,
            &held.id,
            WithdrawRequest {
                expected_version: held.version,
                reason: None,
                thread: None,
            },
            at(7),
        )
        .unwrap();
    assert!(change(&register, &sam, "D-1", Visibility::Restricted, 8).is_ok());
}

#[test]
fn should_not_post_an_answer_on_github_once_it_is_restricted() {
    let register = register();
    let sam = person("sam");
    let actions = |minute: i64| {
        register
            .list_decision_actions(&person("sam"), &did("D-1"), Empty {}, at(minute))
            .unwrap()
            .actions
    };
    let view = read(&register, &sam, "D-1").unwrap();
    let planned = decide(&register, &view, "A", 3);
    // One on the pull request, one on the epic's issue.
    assert_eq!(planned.len(), 2);
    let decided = read(&register, &sam, "D-1").unwrap().decision;
    register
        .confirm_plan(
            &sam,
            &did("D-1"),
            ConfirmPlanRequest {
                expected_version: decided.version,
            },
            at(4),
        )
        .unwrap();
    // One is being posted: too late to stop it, so the change waits.
    let mine = mac("sam");
    register
        .claim_action(&mine, &planned[0].id, ClaimRequest::default(), at(5))
        .unwrap();
    refused(
        change(&register, &sam, "D-1", Visibility::Restricted, 5),
        ErrorCode::InvalidTransition,
    );
    register
        .complete_action(
            &mine,
            &planned[0].id,
            CompleteActionRequest {
                result: decisions_core::action::ActionResult::Commented { url: None },
            },
            at(6),
        )
        .unwrap();
    // The other is dropped. That was all that was left to do.
    let now = change(&register, &sam, "D-1", Visibility::Restricted, 7).unwrap();
    let left = actions(8);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, planned[0].id);
    assert_eq!(left[0].decision.as_str(), "S-1");
    assert_eq!(
        now.decision.status,
        decisions_core::status::Status::CarriedOut
    );
}

#[test]
fn should_let_an_admin_say_who_is_a_dcg_member() {
    let register = team();
    let sam = person("sam").with_admin();
    let set = |who: &Caller, dcg: Option<bool>| {
        register.add_person(
            who,
            AddPersonRequest {
                login: login("bob"),
                dcg,
                overrides: None,
                cto: None,
            },
            at(1),
        )
    };
    let device = register
        .operator_create_device(&login("bob"), "Bob's Mac", DeviceKind::Agent, at(0))
        .unwrap();
    let bob = || {
        register
            .authenticate_token(device.token.expose(), at(2))
            .unwrap()
    };
    // Nobody is one until an admin says so, the admin included.
    let people = register.list_people(&sam).unwrap().people;
    assert!(people.iter().all(|person| !person.dcg));
    assert!(!bob().dcg);
    refused(set(&person("bob"), Some(true)), ErrorCode::NotAllowed);

    assert!(set(&sam, Some(true)).unwrap().person.dcg);
    assert!(bob().dcg);
    assert!(register.who_am_i(&bob()).unwrap().dcg);
    // Adding again says nothing about it, and so changes nothing.
    assert!(set(&sam, None).unwrap().person.dcg);
    assert!(!set(&sam, Some(false)).unwrap().person.dcg);
    assert!(!bob().dcg);
}
