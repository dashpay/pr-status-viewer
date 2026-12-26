//! The roadmap: epics and the categories they are in, what belongs to an
//! epic, what is in its way, and the import of the epic issues an app saw
//! on GitHub.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use decisions_core::api::{
    ChangeEvent, CreateEpicRequest, EpicFilter, EpicImport, EpicIssueReport, EpicItemReport,
    EpicView, ErrorCode, FileExpectationRequest, FileQuestionRequest, JoinEpicRequest,
    LeaveEpicRequest, MoveExpectationRequest, PutCategoryRequest, ReadRoadmapQuery,
    ReportEpicIssuesRequest, ReportEpicIssuesResponse, ReportEpicItemsRequest, RoadmapView,
    UpdateEpicRequest,
};
use decisions_core::expectation::{About, Move as ExpectationMove};
use decisions_core::ids::{CategoryName, EpicId, ExpectationId, QuestionId};
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::roadmap::{
    Area, EpicChange, EpicState, GithubState, Held, IssueRef, Item, ItemState, NewEpic, SlipCause,
    SlipLevel, Source, StateKind, SubIssues,
};
use pretty_assertions::assert_eq;

use super::expectations::new_expectation;
use super::questions::new_question;
use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

/// Noon UTC on that day.
pub(crate) fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
}

pub(crate) fn rid(number: u64) -> EpicId {
    EpicId::numbered(number)
}

pub(crate) fn category(name: &str) -> CategoryName {
    CategoryName::parse(name).unwrap()
}

fn issue_ref(number: u64) -> IssueRef {
    IssueRef {
        repo: repo("dashpay/platform"),
        number,
    }
}

pub(crate) fn issue(number: u64) -> Item {
    Item::Issue {
        repo: repo("dashpay/platform"),
        number,
    }
}

fn pull_request(number: u64) -> Item {
    Item::PullRequest {
        repo: repo("dashpay/platform"),
        number,
    }
}

/// A new epic with a title and nothing else.
pub(crate) fn new_epic(title: &str) -> NewEpic {
    NewEpic {
        title: title.to_owned(),
        summary: None,
        category: None,
        project: None,
        anchor: None,
        areas: Vec::new(),
        release: None,
    }
}

pub(crate) fn create(register: &Register, by: &Caller, name: &str, new: NewEpic) -> EpicView {
    register
        .create_epic(
            by,
            CreateEpicRequest {
                key: key(&format!("epic-{name}-0000")),
                epic: new,
            },
            noon(2026, 12, 17),
        )
        .unwrap()
        .epic
}

pub(crate) fn read(register: &Register, id: &EpicId) -> EpicView {
    register
        .read_epic(&person("bob"), id, noon(2026, 12, 20))
        .unwrap()
        .epic
}

/// Makes the changes at the epic's current version.
fn change(register: &Register, who: &Caller, id: &EpicId, changes: Vec<EpicChange>) -> EpicView {
    let version = read(register, id).epic.version;
    register
        .update_epic(
            who,
            id,
            UpdateEpicRequest { version, changes },
            noon(2026, 12, 18),
        )
        .unwrap()
        .epic
}

/// A join at the epic's current version.
fn joining(register: &Register, id: &EpicId, item: Item, move_here: bool) -> JoinEpicRequest {
    JoinEpicRequest {
        version: read(register, id).epic.version,
        item,
        move_here,
    }
}

pub(crate) fn join(register: &Register, who: &Caller, id: &EpicId, item: Item) -> EpicView {
    register
        .join_epic(
            who,
            id,
            joining(register, id, item, false),
            noon(2026, 12, 18),
        )
        .unwrap()
        .epic
}

pub(crate) fn put_category(register: &Register, name: &str, title: &str) {
    register
        .put_category(
            &person("sam"),
            &category(name),
            PutCategoryRequest {
                title: title.to_owned(),
                summary: None,
            },
            noon(2026, 12, 17),
        )
        .unwrap();
}

pub(crate) fn roadmap(register: &Register, show: EpicFilter) -> RoadmapView {
    register
        .read_roadmap(
            &person("bob"),
            ReadRoadmapQuery {
                show: Some(show),
                ..ReadRoadmapQuery::default()
            },
            noon(2026, 12, 20),
        )
        .unwrap()
}

/// What an app saw of the epic issue `number`.
fn seen(number: u64, title: &str, open: bool, done: u32, at: DateTime<Utc>) -> EpicIssueReport {
    EpicIssueReport {
        repo: repo("dashpay/platform"),
        number,
        title: title.to_owned(),
        open,
        milestone: Some("v5.2".to_owned()),
        sub_issues: Some(SubIssues { total: 8, done }),
        url: format!("https://github.com/dashpay/platform/issues/{number}"),
        observed_at: at,
    }
}

fn report(
    register: &Register,
    issues: Vec<EpicIssueReport>,
    now: DateTime<Utc>,
) -> ReportEpicIssuesResponse {
    register
        .report_epic_issues(&mac("sam"), ReportEpicIssuesRequest { issues }, now)
        .unwrap()
}

fn titles(views: &[EpicView]) -> Vec<&str> {
    views.iter().map(|view| view.epic.title.as_str()).collect()
}

#[test]
fn should_make_an_epic_once_per_key_and_show_it_to_everyone() {
    let register = team();
    let made = create(&register, &person("sam"), "segwit", new_epic("Segwit"));
    assert_eq!(made.epic.id, rid(1));
    assert_eq!(made.epic.title, "Segwit");
    assert_eq!(
        made.epic.made_by,
        Source::Person {
            login: login("sam")
        }
    );
    assert_eq!(made.epic.state, EpicState::Open);
    assert!(made.epic.held.title);
    assert!(made.in_the_way.is_empty());
    // Every answer about one epic says why it slipped: nothing with a date
    // is tied to a new one.
    assert_eq!(
        made.slip.as_ref().map(|slip| slip.level),
        Some(SlipLevel::NoDates)
    );

    // The same key again makes nothing new, whatever it now says.
    let again = register
        .create_epic(
            &person("sam"),
            CreateEpicRequest {
                key: key("epic-segwit-0000"),
                epic: new_epic("Something else"),
            },
            noon(2026, 12, 18),
        )
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.epic.epic, made.epic);
    assert_eq!(roadmap(&register, EpicFilter::All).uncategorized.len(), 1);

    // A key that filed something else is not an epic's key.
    file(&register, &mac("ana"), "host", filing(), 0);
    let error = refused(
        register.create_epic(
            &person("ana"),
            CreateEpicRequest {
                key: key("key-host-0000"),
                epic: new_epic("Segwit"),
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "key");

    // Anyone on the team reads it; an epic that does not exist is not found.
    assert_eq!(read(&register, &rid(1)).epic, made.epic);
    let error = refused(
        register.read_epic(&person("bob"), &rid(9), noon(2026, 12, 18)),
        ErrorCode::NotFound,
    );
    assert_eq!(error.message, "There is no epic R-9.");
}

#[test]
fn should_refuse_an_epic_core_refuses_and_name_every_problem() {
    let register = team();
    create(
        &register,
        &person("sam"),
        "first",
        NewEpic {
            anchor: Some(issue_ref(7005)),
            ..new_epic("Segwit")
        },
    );
    let error = refused(
        register.create_epic(
            &person("ana"),
            CreateEpicRequest {
                key: key("epic-bad-0000"),
                epic: NewEpic {
                    title: " ".to_owned(),
                    summary: None,
                    category: Some(category("pqai")),
                    project: None,
                    anchor: Some(issue_ref(7005)),
                    areas: Vec::new(),
                    release: None,
                },
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<_> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["title", "category", "anchor"]);
    assert_eq!(
        error.problems[1].message,
        "There is no category named pqai."
    );
    assert_eq!(
        error.problems[2].message,
        "Epic R-1 is already the GitHub issue dashpay/platform#7005."
    );
    // Nothing was made, and the key is free.
    assert_eq!(roadmap(&register, EpicFilter::All).uncategorized.len(), 1);
}

#[test]
fn should_keep_one_epic_per_github_issue() {
    let register = team();
    let sam = person("sam");
    create(
        &register,
        &sam,
        "first",
        NewEpic {
            anchor: Some(issue_ref(7005)),
            ..new_epic("Segwit")
        },
    );
    create(&register, &sam, "second", new_epic("Voting keys"));

    // The second cannot take the first one's issue, in any spelling.
    let shouted = IssueRef {
        repo: repo("DashPay/Platform"),
        number: 7005,
    };
    let error = refused(
        register.update_epic(
            &sam,
            &rid(2),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Anchor(Some(shouted))],
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "anchor");
    assert_eq!(read(&register, &rid(2)).epic.anchor, None);

    // An epic keeps its own issue when it is set again, and another
    // issue is free.
    change(
        &register,
        &sam,
        &rid(1),
        vec![EpicChange::Anchor(Some(issue_ref(7005)))],
    );
    change(
        &register,
        &sam,
        &rid(2),
        vec![EpicChange::Anchor(Some(issue_ref(7006)))],
    );
    // Once the first lets go of it, the second may take it.
    change(&register, &sam, &rid(1), vec![EpicChange::Anchor(None)]);
    let moved = change(
        &register,
        &sam,
        &rid(2),
        vec![EpicChange::Anchor(Some(issue_ref(7005)))],
    );
    assert_eq!(moved.epic.anchor, Some(issue_ref(7005)));
}

#[test]
fn should_change_an_epic_for_any_person_and_hold_what_they_set() {
    let register = team();
    put_category(&register, "pqai", "PQAI");
    create(&register, &person("sam"), "segwit", new_epic("Segwit"));
    // Ana did not make it. The roadmap is the team's: she may change it.
    let changed = change(
        &register,
        &person("ana"),
        &rid(1),
        vec![
            EpicChange::Summary(Some("Smaller signatures on chain.".to_owned())),
            EpicChange::Category(Some(category("pqai"))),
            EpicChange::Project(Some(repo("dashpay/platform"))),
            EpicChange::State(StateKind::Done),
        ],
    );
    assert_eq!(changed.epic.version, 2);
    assert_eq!(changed.epic.category, Some(category("pqai")));
    assert_eq!(
        changed.epic.state,
        EpicState::Done {
            at: noon(2026, 12, 18)
        }
    );
    assert_eq!(
        changed.epic.held,
        Held {
            title: true,
            summary: true,
            category: true,
            state: true,
            project: true,
            anchor: false,
            areas: false,
            release: false,
        }
    );

    // Against the version before: refused, with the version it has now.
    let error = refused(
        register.update_epic(
            &person("bob"),
            &rid(1),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Title("Later".to_owned())],
            },
            noon(2026, 12, 19),
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(2));

    // Every problem at once: core's and the category the register lacks.
    let error = refused(
        register.update_epic(
            &person("bob"),
            &rid(1),
            UpdateEpicRequest {
                version: 2,
                changes: vec![
                    EpicChange::Title("x".repeat(121)),
                    EpicChange::Category(Some(category("core"))),
                ],
            },
            noon(2026, 12, 19),
        ),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<_> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["title", "category"]);
    assert_eq!(read(&register, &rid(1)).epic.version, 2);
    refused(
        register.update_epic(
            &person("bob"),
            &rid(9),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Title("Later".to_owned())],
            },
            noon(2026, 12, 19),
        ),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_keep_an_issue_in_one_epic_and_move_it_when_a_person_asks() {
    let register = team();
    let (sam, ana) = (person("sam"), person("ana"));
    create(&register, &sam, "first", new_epic("Segwit"));
    create(&register, &sam, "second", new_epic("Voting keys"));
    let joined = join(&register, &sam, &rid(1), issue(7100));
    assert_eq!(joined.counts.issues, 1);
    assert_eq!(
        joined.epic.items[0].by,
        Source::Person {
            login: login("sam")
        }
    );
    join(&register, &sam, &rid(1), pull_request(6101));

    // Twice in the same epic is refused.
    let error = refused(
        register.join_epic(
            &ana,
            &rid(1),
            joining(&register, &rid(1), issue(7100), false),
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "Issue dashpay/platform#7100 is already in this epic."
    );

    // In another epic: refused, and the refusal names the epic it is in.
    for item in [issue(7100), pull_request(6101)] {
        let error = refused(
            register.join_epic(
                &ana,
                &rid(2),
                joining(&register, &rid(2), item, false),
                noon(2026, 12, 18),
            ),
            ErrorCode::InvalidTransition,
        );
        assert!(
            error.message.contains("is already in epic R-1."),
            "{error:?}"
        );
        assert_eq!(error.problems[0].field, "move");
    }
    assert!(read(&register, &rid(2)).epic.items.is_empty());

    // With `move` it leaves the first in the same step, and the first
    // remembers that a person took it out.
    let moved = register
        .join_epic(
            &ana,
            &rid(2),
            joining(&register, &rid(2), issue(7100), true),
            noon(2026, 12, 19),
        )
        .unwrap();
    assert_eq!(moved.moved_from, Some(rid(1)));
    assert_eq!(moved.skipped, None);
    assert_eq!(moved.epic.epic.items.len(), 1);
    assert_eq!(moved.epic.epic.version, 2);
    let first = read(&register, &rid(1)).epic;
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].item, pull_request(6101));
    assert_eq!(first.left_out, vec![issue(7100)]);
    assert_eq!(first.version, 4);

    // The wrong version of the epic it is joined to is refused, and
    // nothing moves.
    let error = refused(
        register.join_epic(
            &ana,
            &rid(2),
            JoinEpicRequest {
                version: 1,
                item: pull_request(6101),
                move_here: true,
            },
            noon(2026, 12, 19),
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(2));
    assert_eq!(read(&register, &rid(1)).epic.items.len(), 1);
}

#[test]
fn should_take_an_item_out_and_remember_it() {
    let register = team();
    let sam = person("sam");
    create(&register, &sam, "first", new_epic("Segwit"));
    join(&register, &sam, &rid(1), issue(7100));
    let left = register
        .leave_epic(
            &person("ana"),
            &rid(1),
            LeaveEpicRequest {
                version: 2,
                item: issue(7100),
            },
            noon(2026, 12, 19),
        )
        .unwrap()
        .epic;
    assert!(left.epic.items.is_empty());
    assert_eq!(left.epic.left_out, vec![issue(7100)]);
    assert_eq!(left.counts.issues, 0);
    // It is not there any more.
    let error = refused(
        register.leave_epic(
            &sam,
            &rid(1),
            LeaveEpicRequest {
                version: 3,
                item: issue(7100),
            },
            noon(2026, 12, 19),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "Issue dashpay/platform#7100 is not in this epic."
    );
    // A person joins it again: it is no longer remembered as taken out.
    let back = join(&register, &sam, &rid(1), issue(7100));
    assert!(back.epic.left_out.is_empty());
}

#[test]
fn should_join_only_decisions_questions_and_expectations_the_register_holds() {
    let register = team();
    let sam = person("sam");
    create(&register, &sam, "first", new_epic("Segwit"));
    create(&register, &sam, "second", new_epic("Voting keys"));
    let now = noon(2026, 12, 18);
    let try_join = |item: Item| {
        register.join_epic(&sam, &rid(1), joining(&register, &rid(1), item, false), now)
    };

    for (item, message) in [
        (
            Item::Decision {
                decision: did("D-9"),
            },
            "There is no decision D-9.",
        ),
        (
            Item::Decision {
                decision: did("L-1"),
            },
            "L-1 is a restricted decision on one computer. Only a decision in the team's \
             register can be named here.",
        ),
        (
            Item::Question {
                question: QuestionId::numbered(9),
            },
            "There is no question Q-9.",
        ),
        (
            Item::Expectation {
                expectation: ExpectationId::numbered(9),
            },
            "There is no expectation E-9.",
        ),
    ] {
        let error = refused(try_join(item), ErrorCode::InvalidInput);
        assert_eq!(error.problems[0].field, "item");
        assert_eq!(error.problems[0].message, message);
    }

    // Once they exist they join, and a decision may be in two epics.
    let decision = file(&register, &mac("ana"), "host", filing(), 0);
    register
        .file_question(
            &sam,
            FileQuestionRequest {
                key: key("ask-keys-0000"),
                question: new_question("ana"),
            },
            now,
        )
        .unwrap();
    register
        .file_expectation(
            &sam,
            FileExpectationRequest {
                key: key("expect-ios-0000"),
                expectation: new_expectation("ana", NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()),
                thread: None,
            },
            now,
        )
        .unwrap();
    let decision_item = Item::Decision {
        decision: decision.decision.id.clone(),
    };
    try_join(decision_item.clone()).unwrap();
    try_join(Item::Question {
        question: QuestionId::numbered(1),
    })
    .unwrap();
    let joined = try_join(Item::Expectation {
        expectation: ExpectationId::numbered(1),
    })
    .unwrap()
    .epic;
    assert_eq!(joined.epic.items.len(), 3);
    assert_eq!(joined.in_the_way.decisions, vec![did("D-1")]);
    assert_eq!(joined.in_the_way.questions, vec![QuestionId::numbered(1)]);
    assert_eq!(
        joined.in_the_way.expectations,
        vec![ExpectationId::numbered(1)]
    );
    // Issues and pull requests are not what the counts hold here.
    assert_eq!((joined.counts.issues, joined.counts.pull_requests), (0, 0));
    let second = register
        .join_epic(
            &sam,
            &rid(2),
            joining(&register, &rid(2), decision_item, false),
            now,
        )
        .unwrap();
    assert_eq!(second.moved_from, None);
    assert_eq!(second.epic.in_the_way.decisions, vec![did("D-1")]);
}

#[test]
fn should_say_what_is_in_the_way_of_an_epic_through_its_github_issue() {
    let register = team();
    let sam = person("sam");
    report(
        &register,
        vec![seen(
            7005,
            "Epic: post-quantum keys",
            true,
            3,
            noon(2026, 12, 17),
        )],
        noon(2026, 12, 17),
    );
    let epic_about = About::Epic {
        repo: repo("dashpay/platform"),
        number: 7005,
    };

    // A decision that blocks the epic issue, a question that waits on it
    // and an expectation about it.
    let mut blocking = filing();
    blocking.links = vec![NewLink::blocks(LinkTarget::Epic {
        repo: repo("dashpay/platform"),
        number: 7005,
        release: false,
        next_step: true,
    })];
    file(&register, &mac("ana"), "host", blocking, 0);
    // One that blocks another epic is not in this one's way.
    let mut other = filing();
    other.links = vec![NewLink::blocks(LinkTarget::Epic {
        repo: repo("dashpay/platform"),
        number: 7006,
        release: false,
        next_step: false,
    })];
    file(&register, &mac("ana"), "other", other, 1);
    let mut asked = new_question("ana");
    asked.blocks = vec![epic_about.clone()];
    register
        .file_question(
            &sam,
            FileQuestionRequest {
                key: key("ask-keys-0000"),
                question: asked,
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    let mut expected = new_expectation("ana", NaiveDate::from_ymd_opt(2026, 12, 19).unwrap());
    expected.about = vec![epic_about];
    register
        .file_expectation(
            &sam,
            FileExpectationRequest {
                key: key("expect-ios-0000"),
                expectation: expected,
                thread: None,
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    register
        .move_expectation(
            &person("ana"),
            &ExpectationId::numbered(1),
            MoveExpectationRequest {
                thread: None,
                version: 1,
                movement: ExpectationMove::Agree,
            },
            noon(2026, 12, 18),
        )
        .unwrap();

    // Read on the 20th: the expectation agreed for the 19th is late.
    let view = read(&register, &rid(1));
    assert_eq!(view.in_the_way.decisions, vec![did("D-1")]);
    assert_eq!(view.in_the_way.questions, vec![QuestionId::numbered(1)]);
    assert_eq!(
        view.in_the_way.expectations,
        vec![ExpectationId::numbered(1)]
    );
    assert_eq!(view.late_expectations, 1);
    // Why it slipped, in the answer about this one epic: the expectation
    // agreed for the 19th, late from the start of the 20th. The decision
    // and the question each wait on someone.
    let slip = view.slip.clone().unwrap();
    assert_eq!(slip.level, SlipLevel::Late);
    assert_eq!(
        slip.causes,
        [SlipCause::Expectation {
            expectation: ExpectationId::numbered(1),
            at: Utc.with_ymd_and_hms(2026, 12, 20, 0, 0, 0).unwrap(),
            chain: vec![ExpectationId::numbered(1)],
        }]
    );
    assert_eq!(slip.decisions.len(), 1);
    assert!(slip.decisions[0].in_the_way);
    assert_eq!(slip.waits.len(), 2);
    // The roadmap shows the same view, without why it slipped, where
    // each item stands or its tasks.
    let on_the_roadmap = &roadmap(&register, EpicFilter::Open).uncategorized[0];
    assert_eq!(on_the_roadmap.slip, None);
    assert_eq!(
        on_the_roadmap,
        &EpicView {
            slip: None,
            item_states: None,
            tasks: None,
            ..view.clone()
        }
    );

    // Once the question is answered it is out of the way.
    register
        .move_question(
            &person("ana"),
            &QuestionId::numbered(1),
            decisions_core::api::MoveQuestionRequest {
                version: 1,
                movement: decisions_core::question::Move::Answer {
                    choice: Some(0),
                    text: None,
                },
            },
            noon(2026, 12, 19),
        )
        .unwrap();
    assert!(read(&register, &rid(1)).in_the_way.questions.is_empty());
}

#[test]
fn should_keep_epics_in_categories_that_exist_and_free_them_when_one_is_removed() {
    let register = team();
    let sam = person("sam");
    // A category must exist before an epic names it.
    let error = refused(
        register.create_epic(
            &sam,
            CreateEpicRequest {
                key: key("epic-early-0000"),
                epic: NewEpic {
                    category: Some(category("pqai")),
                    ..new_epic("Segwit")
                },
            },
            noon(2026, 12, 17),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "category");

    // Any person makes one, and edits it; who made it stays.
    let made = register
        .put_category(
            &person("ana"),
            &category("pqai"),
            PutCategoryRequest {
                title: " PQAI ".to_owned(),
                summary: Some("Post-quantum and AI work.".to_owned()),
            },
            noon(2026, 12, 17),
        )
        .unwrap()
        .category;
    assert_eq!(made.title, "PQAI");
    assert_eq!(
        made.made_by,
        Source::Person {
            login: login("ana")
        }
    );
    let edited = register
        .put_category(
            &person("bob"),
            &category("pqai"),
            PutCategoryRequest {
                title: "Post-quantum and AI".to_owned(),
                summary: None,
            },
            noon(2026, 12, 18),
        )
        .unwrap()
        .category;
    assert_eq!(edited.summary, None);
    assert_eq!(edited.made_by, made.made_by);
    assert_eq!(edited.created_at, noon(2026, 12, 17));
    let error = refused(
        register.put_category(
            &sam,
            &category("core"),
            PutCategoryRequest {
                title: " ".to_owned(),
                summary: None,
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].message, "The category's title is empty.");
    put_category(&register, "core", "Core");

    create(
        &register,
        &sam,
        "segwit",
        NewEpic {
            category: Some(category("pqai")),
            ..new_epic("segwit")
        },
    );
    create(
        &register,
        &sam,
        "addresses",
        NewEpic {
            category: Some(category("pqai")),
            ..new_epic("Addresses")
        },
    );
    create(&register, &sam, "zebra", new_epic("Zebra"));
    change(
        &register,
        &sam,
        &rid(2),
        vec![EpicChange::State(StateKind::Dropped)],
    );

    // Categories by title; inside, open ones first, then by title.
    let all = roadmap(&register, EpicFilter::All);
    let names: Vec<&str> = all
        .categories
        .iter()
        .map(|view| view.category.name.as_str())
        .collect();
    assert_eq!(names, ["core", "pqai"]);
    assert!(all.categories[0].epics.is_empty());
    assert_eq!(titles(&all.categories[1].epics), ["segwit", "Addresses"]);
    assert_eq!(titles(&all.uncategorized), ["Zebra"]);
    let open = roadmap(&register, EpicFilter::Open);
    assert_eq!(titles(&open.categories[1].epics), ["segwit"]);
    let closed = roadmap(&register, EpicFilter::Closed);
    assert_eq!(titles(&closed.categories[1].epics), ["Addresses"]);
    assert!(closed.uncategorized.is_empty());
    // Open is what a reader gets who does not say.
    let default = register
        .read_roadmap(
            &person("bob"),
            ReadRoadmapQuery::default(),
            noon(2026, 12, 20),
        )
        .unwrap();
    assert_eq!(default, open);

    // Removing a category refuses nothing: its epics are in none after.
    register
        .remove_category(&person("bob"), &category("pqai"), noon(2026, 12, 19))
        .unwrap();
    let after = roadmap(&register, EpicFilter::All);
    assert_eq!(after.categories.len(), 1);
    assert_eq!(
        titles(&after.uncategorized),
        ["segwit", "Zebra", "Addresses"]
    );
    let freed = read(&register, &rid(1)).epic;
    assert_eq!(freed.category, None);
    assert!(!freed.held.category);
    assert_eq!(freed.version, 2);
    refused(
        register.remove_category(&sam, &category("pqai"), noon(2026, 12, 19)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_import_each_epic_issue_once_and_refresh_what_was_seen_after() {
    let register = team();
    let first = report(
        &register,
        vec![
            seen(7005, "Epic: post-quantum keys", true, 3, noon(2026, 12, 17)),
            seen(7006, "Epic: withdrawals", false, 8, noon(2026, 12, 17)),
        ],
        noon(2026, 12, 17),
    );
    assert_eq!(first.created, vec![rid(1), rid(2)]);
    assert!(first.changed.is_empty());

    let imported = read(&register, &rid(1)).epic;
    assert_eq!(imported.title, "Epic: post-quantum keys");
    assert_eq!(imported.made_by, Source::Import);
    assert_eq!(imported.project, Some(repo("dashpay/platform")));
    assert_eq!(imported.anchor, Some(issue_ref(7005)));
    assert_eq!(imported.state, EpicState::Open);
    assert_eq!(imported.held, Held::default());
    let observed = imported.observed.unwrap();
    assert_eq!(observed.milestone.as_deref(), Some("v5.2"));
    assert_eq!(observed.sub_issues, Some(SubIssues { total: 8, done: 3 }));
    // A closed issue makes a done epic.
    assert_eq!(
        read(&register, &rid(2)).epic.state,
        EpicState::Done {
            at: noon(2026, 12, 17)
        }
    );

    // The same report again: nothing is made and nothing changes.
    let again = report(
        &register,
        vec![
            seen(7005, "Epic: post-quantum keys", true, 3, noon(2026, 12, 18)),
            seen(7006, "Epic: withdrawals", false, 8, noon(2026, 12, 18)),
        ],
        noon(2026, 12, 18),
    );
    assert_eq!(again, ReportEpicIssuesResponse::default());
    assert_eq!(roadmap(&register, EpicFilter::All).uncategorized.len(), 2);

    // Later the issue has moved on: the epic's own record stays, what was
    // seen is refreshed, and the version does not move.
    let later = report(
        &register,
        vec![seen(7005, "Epic: PQ keys", true, 5, noon(2026, 12, 19))],
        noon(2026, 12, 19),
    );
    assert_eq!(later.changed, vec![rid(1)]);
    assert!(later.created.is_empty());
    let refreshed = read(&register, &rid(1)).epic;
    assert_eq!(refreshed.title, "Epic: post-quantum keys");
    assert_eq!(refreshed.version, 1);
    let observed = refreshed.observed.unwrap();
    assert_eq!(observed.title, "Epic: PQ keys");
    assert_eq!(observed.sub_issues, Some(SubIssues { total: 8, done: 5 }));
    assert_eq!(observed.observed_at, noon(2026, 12, 19));
}

#[test]
fn should_never_import_an_issue_twice_whatever_became_of_its_epic() {
    let register = team();
    let sam = person("sam");
    let sight = |day| {
        seen(
            7005,
            "Epic: post-quantum keys",
            true,
            3,
            noon(2026, 12, day),
        )
    };
    report(&register, vec![sight(17)], noon(2026, 12, 17));
    // A person gives the epic another issue, then none.
    change(
        &register,
        &sam,
        &rid(1),
        vec![EpicChange::Anchor(Some(issue_ref(7999)))],
    );
    assert_eq!(
        report(&register, vec![sight(18)], noon(2026, 12, 18)),
        ReportEpicIssuesResponse::default()
    );
    change(&register, &sam, &rid(1), vec![EpicChange::Anchor(None)]);
    assert_eq!(
        report(&register, vec![sight(19)], noon(2026, 12, 19)),
        ReportEpicIssuesResponse::default()
    );
    assert_eq!(roadmap(&register, EpicFilter::All).uncategorized.len(), 1);

    // An epic a person made for an issue is that issue's epic: the report
    // refreshes it and makes no second one, then or later.
    create(
        &register,
        &sam,
        "by-hand",
        NewEpic {
            anchor: Some(issue_ref(7006)),
            ..new_epic("Withdrawals")
        },
    );
    let seen_7006 = |day| seen(7006, "Epic: withdrawals", true, 1, noon(2026, 12, day));
    let noted = report(&register, vec![seen_7006(19)], noon(2026, 12, 19));
    assert_eq!(noted.changed, vec![rid(2)]);
    assert!(noted.created.is_empty());
    let by_hand = read(&register, &rid(2)).epic;
    assert_eq!(by_hand.title, "Withdrawals");
    assert_eq!(
        by_hand.made_by,
        Source::Person {
            login: login("sam")
        }
    );
    change(&register, &sam, &rid(2), vec![EpicChange::Anchor(None)]);
    assert_eq!(
        report(&register, vec![seen_7006(20)], noon(2026, 12, 20)),
        ReportEpicIssuesResponse::default()
    );
    assert_eq!(roadmap(&register, EpicFilter::All).uncategorized.len(), 2);
}

#[test]
fn should_note_that_an_epics_issue_closed_and_leave_the_epic_open() {
    let register = team();
    let sam = person("sam");
    let open = |number, day| seen(number, "Epic: keys", true, 3, noon(2026, 12, day));
    let closed = |number, day| seen(number, "Epic: keys renamed", false, 8, noon(2026, 12, day));
    report(
        &register,
        vec![open(7005, 17), open(7006, 17)],
        noon(2026, 12, 17),
    );
    // Sam gives the second a title of his own.
    let held = change(
        &register,
        &sam,
        &rid(2),
        vec![EpicChange::Title("Voting keys".to_owned())],
    );
    assert!(held.epic.held.title);

    let after = report(
        &register,
        vec![closed(7005, 19), closed(7006, 19)],
        noon(2026, 12, 19),
    );
    assert_eq!(after.changed, vec![rid(1), rid(2)]);
    // Both stay open at the same version: only a person closes an epic.
    // What was seen says closed, so a screen can say so.
    let first = read(&register, &rid(1)).epic;
    assert_eq!(first.state, EpicState::Open);
    assert_eq!(first.version, 1);
    assert_eq!(first.title, "Epic: keys");
    assert!(!first.observed.unwrap().open);
    let second = read(&register, &rid(2)).epic;
    assert_eq!(second.state, EpicState::Open);
    assert_eq!(second.title, "Voting keys");
    assert_eq!(second.version, held.epic.version);

    // Seen closed again: nothing new.
    assert_eq!(
        report(&register, vec![closed(7005, 20)], noon(2026, 12, 20)),
        ReportEpicIssuesResponse::default()
    );
}

/// What an app saw of `item` on GitHub at noon on that December day.
fn item_seen(item: Item, state: GithubState, day: u32) -> EpicItemReport {
    EpicItemReport {
        item,
        title: " Hybrid signer ".to_owned(),
        state,
        closed_at: (state != GithubState::Open).then(|| noon(2026, 12, 18)),
        observed_at: noon(2026, 12, day),
    }
}

fn report_items(register: &Register, items: Vec<EpicItemReport>, day: u32) -> Vec<EpicId> {
    register
        .report_epic_items(
            &mac("sam"),
            ReportEpicItemsRequest { items },
            noon(2026, 12, day),
        )
        .unwrap()
        .changed
}

#[test]
fn should_note_what_an_app_saw_of_an_epics_items_and_count_how_far_it_got() {
    let register = team();
    let sam = person("sam");
    let made = create(&register, &sam, "epic-items-0001", new_epic("Segwit"));
    let id = made.epic.id.clone();
    for item in [issue(7100), issue(7101), pull_request(6101)] {
        join(&register, &sam, &id, item);
    }
    let version = read(&register, &id).epic.version;
    let before = register.changes_after(0, 1000).unwrap().len();

    let changed = report_items(
        &register,
        vec![
            item_seen(pull_request(6101), GithubState::Merged, 19),
            item_seen(issue(7100), GithubState::NotPlanned, 19),
            // In no epic: passed over.
            item_seen(issue(9999), GithubState::Open, 19),
        ],
        19,
    );
    assert_eq!(changed, vec![id.clone()]);
    let view = read(&register, &id);
    assert_eq!(view.epic.version, version);
    assert_eq!(view.epic.state, EpicState::Open);
    let seen = view.epic.items[2].seen.as_ref().unwrap();
    assert_eq!(seen.title, "Hybrid signer");
    assert_eq!(seen.state, GithubState::Merged);
    assert_eq!(view.progress.all.done, 1);
    assert_eq!(view.progress.all.dropped, 1);
    assert_eq!(view.progress.all.unseen, 1);
    let states: Vec<ItemState> = view
        .item_states
        .unwrap()
        .iter()
        .map(|entry| entry.state)
        .collect();
    assert_eq!(
        states,
        [ItemState::Dropped, ItemState::Unseen, ItemState::Done]
    );
    // One change, naming the epic.
    let events = register.changes_after(0, 1000).unwrap();
    assert_eq!(events.len(), before + 1);

    // The same again: nothing new, and nothing announced.
    let again = report_items(
        &register,
        vec![item_seen(pull_request(6101), GithubState::Merged, 20)],
        20,
    );
    assert!(again.is_empty());
    assert_eq!(register.changes_after(0, 1000).unwrap().len(), before + 1);

    // A report core refuses changes nothing.
    let error = refused(
        register.report_epic_items(
            &mac("sam"),
            ReportEpicItemsRequest {
                items: vec![item_seen(issue(7101), GithubState::Merged, 21)],
            },
            noon(2026, 12, 21),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "items[0].state");
    assert_eq!(read(&register, &id).epic.items[1].seen, None);
}

#[test]
fn a_sighting_from_a_fast_clock_does_not_pin_an_item() {
    let register = team();
    let sam = person("sam");
    let id = create(&register, &sam, "epic-items-skew1", new_epic("Segwit"))
        .epic
        .id
        .clone();
    join(&register, &sam, &id, pull_request(6101));
    let mut fast = item_seen(pull_request(6101), GithubState::Open, 19);
    fast.observed_at = noon(2027, 12, 19);
    report_items(&register, vec![fast], 19);
    // Kept as seen when the register heard of it.
    let held = read(&register, &id).epic.items[0].seen.clone().unwrap();
    assert_eq!(held.observed_at, noon(2026, 12, 19));
    report_items(
        &register,
        vec![item_seen(pull_request(6101), GithubState::Merged, 20)],
        20,
    );
    assert_eq!(
        read(&register, &id).epic.items[0]
            .seen
            .clone()
            .unwrap()
            .state,
        GithubState::Merged
    );
}

#[test]
fn an_epic_issue_seen_from_a_fast_clock_does_not_pin_what_was_seen() {
    let register = team();
    // The import itself, from a clock a year ahead.
    report(
        &register,
        vec![seen(7005, "Epic: keys", true, 3, noon(2027, 12, 17))],
        noon(2026, 12, 17),
    );
    let made = read(&register, &rid(1)).epic.observed.unwrap();
    assert_eq!(made.observed_at, noon(2026, 12, 17));
    // Again from the fast clock, then from a right one.
    report(
        &register,
        vec![seen(7005, "Epic: keys", true, 4, noon(2027, 12, 18))],
        noon(2026, 12, 18),
    );
    let later = report(
        &register,
        vec![seen(7005, "Epic: keys", false, 8, noon(2026, 12, 19))],
        noon(2026, 12, 19),
    );
    assert_eq!(later.changed, vec![rid(1)]);
    let observed = read(&register, &rid(1)).epic.observed.unwrap();
    assert!(!observed.open);
    assert_eq!(observed.sub_issues, Some(SubIssues { total: 8, done: 8 }));
}

#[test]
fn should_hold_the_areas_a_person_sets_and_filter_the_roadmap_by_area() {
    let register = team();
    let sam = person("sam");
    put_category(&register, "pqai", "PQAI");
    let mut mobile = new_epic("Wallet keys");
    mobile.category = Some(category("pqai"));
    mobile.areas = vec![Area::Mobile];
    let made = create(&register, &sam, "epic-areas-0001", mobile);
    assert!(made.epic.held.areas);
    assert_eq!(made.areas, vec![Area::Mobile]);
    assert!(!made.areas_guessed);
    let mut core = new_epic("Node keys");
    core.project = Some(repo("dashpay/dash"));
    let guessed = create(&register, &sam, "epic-areas-0002", core);
    assert_eq!(guessed.areas, vec![Area::Core]);
    assert!(guessed.areas_guessed);
    let changed = change(
        &register,
        &sam,
        &guessed.epic.id,
        vec![EpicChange::Areas(vec![Area::Core, Area::Platform])],
    );
    assert_eq!(changed.epic.areas, vec![Area::Platform, Area::Core]);
    assert!(changed.epic.held.areas);

    let read_in = |area| {
        register
            .read_roadmap(
                &person("bob"),
                ReadRoadmapQuery {
                    show: Some(EpicFilter::Open),
                    area,
                    ..ReadRoadmapQuery::default()
                },
                noon(2026, 12, 20),
            )
            .unwrap()
    };
    let all = read_in(None);
    assert_eq!(all.categories.len(), 1);
    assert_eq!(all.categories[0].rollup.areas, vec![Area::Mobile]);
    assert_eq!(
        all.uncategorized_rollup.areas,
        vec![Area::Platform, Area::Core]
    );
    let only_core = read_in(Some(Area::Core));
    assert!(only_core.categories.is_empty());
    assert_eq!(titles(&only_core.uncategorized), ["Node keys"]);
    let only_mobile = read_in(Some(Area::Mobile));
    assert_eq!(titles(&only_mobile.categories[0].epics), ["Wallet keys"]);
    assert!(only_mobile.uncategorized.is_empty());
    assert_eq!(only_mobile.uncategorized_rollup.epics.total(), 0);
}

#[test]
fn should_hold_the_version_a_person_sets_and_lay_the_roadmap_out_by_version() {
    let register = team();
    let sam = person("sam");
    put_category(&register, "pqai", "PQAI");
    // Made with a version: held from the start.
    let mut keys = new_epic("Wallet keys");
    keys.category = Some(category("pqai"));
    keys.release = Some(" Platform  v5.2 ".to_owned());
    let keys = create(&register, &sam, "epic-release-0001", keys);
    assert_eq!(keys.epic.release.as_deref(), Some("Platform v5.2"));
    assert!(keys.epic.held.release && !keys.release_guessed);
    // Imported from an issue in the milestone v5.2: guessed from it.
    report(
        &register,
        vec![seen(7005, "Epic: node keys", true, 0, noon(2026, 12, 18))],
        noon(2026, 12, 18),
    );
    let imported = read(&register, &rid(2));
    assert_eq!(imported.epic.release, None);
    assert_eq!(imported.release.as_deref(), Some("Platform v5.2"));
    assert!(imported.release_guessed);
    // A person plans a third for another version, and a fourth for none.
    let witnesses = create(&register, &sam, "epic-release-0003", new_epic("Witnesses"));
    let changed = change(
        &register,
        &sam,
        &witnesses.epic.id,
        vec![EpicChange::Release(Some("Core v24".to_owned()))],
    );
    assert_eq!(changed.release.as_deref(), Some("Core v24"));
    assert!(changed.epic.held.release);
    create(&register, &sam, "epic-release-0004", new_epic("Loose"));

    let read_with = |category: Option<CategoryName>| {
        register
            .read_roadmap(
                &sam,
                ReadRoadmapQuery {
                    show: Some(EpicFilter::All),
                    releases: Some(true),
                    category,
                    ..ReadRoadmapQuery::default()
                },
                noon(2026, 12, 20),
            )
            .unwrap()
    };
    let all = read_with(None).releases.unwrap();
    let laid_out: Vec<(Option<&str>, Vec<String>)> = all
        .iter()
        .map(|view| {
            (
                view.release.as_deref(),
                view.epics.iter().map(ToString::to_string).collect(),
            )
        })
        .collect();
    assert_eq!(
        laid_out,
        [
            (Some("Core v24"), vec!["R-3".to_owned()]),
            (
                Some("Platform v5.2"),
                vec!["R-2".to_owned(), "R-1".to_owned()]
            ),
            (None, vec!["R-4".to_owned()]),
        ]
    );
    // Only the category asked for is laid out; the categories stay.
    let pqai = read_with(Some(category("pqai")));
    let releases = pqai.releases.unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].epics, vec![rid(1)]);
    assert_eq!(pqai.uncategorized.len(), 3);
    // The plain roadmap says nothing by version.
    assert_eq!(roadmap(&register, EpicFilter::All).releases, None);

    // One epic is answered with its tasks.
    let joined = join(&register, &sam, &rid(1), issue(7100));
    let tasks = joined.tasks.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].item, issue(7100));
}

#[test]
fn should_refuse_a_report_that_is_too_long_or_not_of_github() {
    let register = team();
    let many: Vec<EpicIssueReport> = (1..=501)
        .map(|number| seen(number, "Epic", true, 0, noon(2026, 12, 17)))
        .collect();
    let error = refused(
        register.report_epic_issues(
            &mac("sam"),
            ReportEpicIssuesRequest { issues: many },
            noon(2026, 12, 17),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "There are 501 issues in this report; the most is 500."
    );
    let mut odd = seen(7005, "Epic", true, 0, noon(2026, 12, 17));
    odd.url = "https://example.org/7005".to_owned();
    let error = refused(
        register.report_epic_issues(
            &mac("sam"),
            ReportEpicIssuesRequest { issues: vec![odd] },
            noon(2026, 12, 17),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "issues[0].url");
    assert!(roadmap(&register, EpicFilter::All).uncategorized.is_empty());
    // An empty report is fine, and does nothing.
    assert_eq!(
        report(&register, Vec::new(), noon(2026, 12, 17)),
        ReportEpicIssuesResponse::default()
    );
}

#[test]
fn should_announce_every_change_to_the_roadmap_once_and_to_everyone() {
    let register = team();
    let changes = register.subscribe();
    let sam = person("sam");
    let count = || changes.try_iter().count();

    put_category(&register, "pqai", "PQAI");
    create(&register, &sam, "first", new_epic("Segwit"));
    create(&register, &sam, "second", new_epic("Voting keys"));
    let seen_so_far: Vec<_> = changes.try_iter().collect();
    assert_eq!(seen_so_far.len(), 3);
    // A change to one epic names it. A change to a category names none.
    let named = [None, Some(rid(1)), Some(rid(2))];
    for ((change, seq), epic) in seen_so_far.iter().zip(1..).zip(named) {
        assert!(change.visible_to(&login("bob")));
        assert_eq!(
            change.event,
            ChangeEvent::Roadmap {
                seq,
                at: noon(2026, 12, 17),
                epic,
            }
        );
    }
    // A reader that lost its place gets the same back from the file.
    assert_eq!(register.changes_after(0, 100).unwrap(), seen_so_far);

    change(
        &register,
        &sam,
        &rid(1),
        vec![EpicChange::Category(Some(category("pqai")))],
    );
    assert_eq!(count(), 1);
    join(&register, &sam, &rid(1), issue(7100));
    let joined: Vec<_> = changes.try_iter().collect();
    assert_eq!(joined.len(), 1);
    assert!(matches!(
        &joined[0].event,
        ChangeEvent::Roadmap { epic: Some(epic), .. } if epic == &rid(1)
    ));
    // A move changes two epics and is one change, which names neither.
    register
        .join_epic(
            &sam,
            &rid(2),
            joining(&register, &rid(2), issue(7100), true),
            noon(2026, 12, 18),
        )
        .unwrap();
    let moved: Vec<_> = changes.try_iter().collect();
    assert_eq!(moved.len(), 1);
    assert!(matches!(
        moved[0].event,
        ChangeEvent::Roadmap { epic: None, .. }
    ));
    // The file says the same as the subscribers were told.
    let stored = register.changes_after(moved[0].seq() - 1, 1).unwrap();
    assert_eq!(stored, moved);
    register
        .leave_epic(
            &sam,
            &rid(2),
            LeaveEpicRequest {
                version: 2,
                item: issue(7100),
            },
            noon(2026, 12, 18),
        )
        .unwrap();
    assert_eq!(count(), 1);
    // Removing a category frees its epic: still one change.
    register
        .remove_category(&sam, &category("pqai"), noon(2026, 12, 18))
        .unwrap();
    assert_eq!(count(), 1);

    // A refusal announces nothing.
    refused(
        register.update_epic(
            &sam,
            &rid(1),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Title("Later".to_owned())],
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(count(), 0);

    // A report announces only when a screen would show something new.
    let sight = |done, day| seen(7005, "Epic: keys", true, done, noon(2026, 12, day));
    report(&register, vec![sight(3, 18)], noon(2026, 12, 18));
    assert_eq!(count(), 1);
    report(&register, vec![sight(3, 19)], noon(2026, 12, 19));
    assert_eq!(count(), 0);
    report(&register, vec![sight(4, 20)], noon(2026, 12, 20));
    assert_eq!(count(), 1);
}

#[test]
fn should_keep_the_roadmap_out_of_a_restricted_local_register() {
    let register = local();
    let sam = mac("sam");
    let now = noon(2026, 12, 17);
    let error = refused(
        register.read_roadmap(&sam, ReadRoadmapQuery::default(), now),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "The roadmap lives in the team's register, not on one computer."
    );
    refused(
        register.read_epic(&sam, &rid(1), now),
        ErrorCode::NotAllowed,
    );
    refused(
        register.create_epic(
            &sam,
            CreateEpicRequest {
                key: key("epic-local-0000"),
                epic: new_epic("Segwit"),
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.update_epic(
            &sam,
            &rid(1),
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Title("Later".to_owned())],
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.join_epic(
            &sam,
            &rid(1),
            JoinEpicRequest {
                version: 1,
                item: issue(7100),
                move_here: false,
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.leave_epic(
            &sam,
            &rid(1),
            LeaveEpicRequest {
                version: 1,
                item: issue(7100),
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.put_category(
            &sam,
            &category("pqai"),
            PutCategoryRequest {
                title: "PQAI".to_owned(),
                summary: None,
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.remove_category(&sam, &category("pqai"), now),
        ErrorCode::NotAllowed,
    );
    refused(
        register.report_epic_issues(
            &sam,
            ReportEpicIssuesRequest {
                issues: vec![seen(7005, "Epic", true, 0, now)],
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
}

#[test]
fn should_carry_epics_and_categories_in_the_export() {
    let register = team();
    let sam = person("sam");
    put_category(&register, "pqai", "PQAI");
    create(
        &register,
        &sam,
        "segwit",
        NewEpic {
            category: Some(category("pqai")),
            ..new_epic("Segwit")
        },
    );
    join(&register, &sam, &rid(1), issue(7100));
    report(
        &register,
        vec![seen(7005, "Epic: keys", true, 3, noon(2026, 12, 18))],
        noon(2026, 12, 18),
    );
    let export = register.operator_export(noon(2026, 12, 19)).unwrap();
    assert_eq!(export.categories.len(), 1);
    assert_eq!(export.categories[0].title, "PQAI");
    assert_eq!(export.epics.len(), 2);
    assert_eq!(export.epics[0].id, rid(1));
    assert_eq!(export.epics[0].items.len(), 1);
    assert_eq!(export.epics[1].made_by, Source::Import);
    assert!(export.epics[1].observed.is_some());
    // The issues an app reported, each with when it first did: without
    // them a restored register would import every issue a second time.
    report(
        &register,
        vec![
            seen(7005, "Epic: keys", true, 4, noon(2026, 12, 19)),
            seen(7001, "Epic: withdrawals", false, 8, noon(2026, 12, 19)),
        ],
        noon(2026, 12, 19),
    );
    let export = register.operator_export(noon(2026, 12, 20)).unwrap();
    assert_eq!(
        export.epic_imports,
        vec![
            EpicImport {
                anchor: issue_ref(7001),
                at: noon(2026, 12, 19),
            },
            EpicImport {
                anchor: issue_ref(7005),
                at: noon(2026, 12, 18),
            },
        ]
    );
    let written = serde_json::to_value(&export).unwrap();
    assert_eq!(
        written["epicImports"][1],
        serde_json::json!({
            "anchor": {"repo": "dashpay/platform", "number": 7005},
            "at": "2026-12-18T12:00:00Z"
        })
    );
    assert_eq!(written["groupingRuns"], serde_json::json!([]));
}

#[test]
fn should_hold_the_project_and_the_github_issue_a_person_set() {
    let register = team();
    let sam = person("sam");
    // Imported: nothing is held, and the project and the issue are the
    // import's.
    report(
        &register,
        vec![seen(7005, "Epic: keys", true, 3, noon(2026, 12, 18))],
        noon(2026, 12, 18),
    );
    assert_eq!(read(&register, &rid(1)).epic.held, Held::default());
    // Sam says it is about another repository, and has no issue.
    let changed = change(
        &register,
        &sam,
        &rid(1),
        vec![
            EpicChange::Project(Some(repo("dashpay/grovedb"))),
            EpicChange::Anchor(None),
        ],
    );
    assert_eq!(
        changed.epic.held,
        Held {
            project: true,
            anchor: true,
            ..Held::default()
        }
    );
    // An epic made by hand holds what its maker gave.
    let made = create(
        &register,
        &sam,
        "anchored",
        NewEpic {
            project: Some(repo("dashpay/platform")),
            anchor: Some(issue_ref(7006)),
            ..new_epic("Withdrawals")
        },
    );
    assert!(made.epic.held.project && made.epic.held.anchor);
    assert!(!made.epic.held.category && !made.epic.held.summary);
    // An epic stored before the two were recorded reads as holding
    // neither.
    let old: Held =
        serde_json::from_str(r#"{"title":true,"summary":false,"category":false,"state":false}"#)
            .unwrap();
    assert!(old.title && !old.project && !old.anchor);
}

#[test]
fn should_record_what_a_person_set_of_a_category() {
    let register = team();
    put_category(&register, "pqai", "PQAI");
    let roadmap = roadmap(&register, EpicFilter::All);
    let held = roadmap.categories[0].category.held;
    assert!(held.title && !held.summary);
    let edited = register
        .put_category(
            &person("ana"),
            &category("pqai"),
            PutCategoryRequest {
                title: "PQAI".to_owned(),
                summary: Some("Post-quantum and AI work.".to_owned()),
            },
            noon(2026, 12, 18),
        )
        .unwrap()
        .category;
    assert!(edited.held.title && edited.held.summary);
    assert_eq!(edited.made_by, Source::person(login("sam")));
}
