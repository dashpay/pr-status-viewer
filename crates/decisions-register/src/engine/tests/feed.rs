//! The feed, read through the engine: what is in it, for whom, and the
//! token that reads it and nothing else.

use decisions_core::api::{
    CreateDeviceRequest, DeviceKind, ErrorCode, FileExpectationRequest, FileQuestionRequest,
    ListDecisionsQuery, ReadFeedQuery,
};
use decisions_core::expectation::About;
use decisions_core::feed::{FeedKind, FeedPage, FeedTarget};
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::roadmap::IssueRef;
use pretty_assertions::assert_eq;

use super::expectations::new_expectation;
use super::questions::new_question;
use super::refused;
use super::roadmap::{create, new_epic, noon};
use crate::testing::*;
use crate::{Caller, Register};

/// The epic issue the examples hold up.
fn epic_issue() -> LinkTarget {
    LinkTarget::Epic {
        repo: repo("dashpay/platform"),
        number: 7020,
        release: false,
        next_step: true,
    }
}

/// A team register holding: D-1 waiting for sam, which blocks the epic
/// issue 7020 and the pull request 7044; D-2, answered by sam; Q-1, asked
/// by ana of sam about the epic issue; E-1, which ana expects of bob; and
/// R-1, the epic anchored to issue 7020.
fn register_with_records() -> Register {
    let register = team();
    let mut blocking = filing();
    blocking.links = vec![
        NewLink::blocks(epic_issue()),
        NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7044)),
    ];
    let waiting = filed_and_graded(&register, "waiting", blocking);
    assert_eq!(waiting.decision.id.as_str(), "D-1");
    let answered = filed_and_graded(&register, "answered", filing());
    decide(&register, &answered, "B", 20);

    let mut asked = new_question("sam");
    asked.blocks = vec![About::Epic {
        repo: repo("dashpay/platform"),
        number: 7020,
    }];
    register
        .file_question(
            &person("ana"),
            FileQuestionRequest {
                key: key("ask-feed-0000"),
                question: asked,
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    register
        .file_expectation(
            &person("ana"),
            FileExpectationRequest {
                key: key("expect-feed-0000"),
                expectation: new_expectation(
                    "bob",
                    chrono::NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
                ),
                thread: None,
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    let mut epic = new_epic("Limits and fees decisions");
    epic.anchor = Some(IssueRef {
        repo: repo("dashpay/platform"),
        number: 7020,
    });
    create(&register, &person("sam"), "limits", epic);
    register
}

fn read(register: &Register, caller: &Caller, query: ReadFeedQuery) -> FeedPage {
    register
        .read_feed(caller, query, noon(2026, 12, 20))
        .unwrap()
}

fn ids(page: &FeedPage) -> Vec<&str> {
    page.items.iter().map(|item| item.id.as_str()).collect()
}

/// A feed token of sam's, as the transport would make its caller.
fn feed_token(register: &Register) -> Caller {
    let made = register
        .operator_create_device(&login("sam"), "Roadmap tool", DeviceKind::Feed, at(0))
        .unwrap();
    register
        .authenticate_token(made.token.expose(), at(1))
        .unwrap()
}

#[test]
fn should_hold_the_teams_open_and_recently_answered_records_for_anyone() {
    let register = register_with_records();
    let page = read(&register, &person("bob"), ReadFeedQuery::default());
    assert_eq!(page.version, 1);
    assert_eq!(page.generated_at, noon(2026, 12, 20));
    assert_eq!(ids(&page), vec!["D-1", "D-2", "Q-1", "E-1"]);
    assert_eq!(page.next_cursor, None);

    let d1 = &page.items[0];
    assert!(d1.open);
    assert_eq!(d1.waits_on, Some(login("sam")));
    assert_eq!(d1.epics.len(), 1);
    assert_eq!(d1.epics[0].id.as_str(), "R-1");
    assert!(d1.blocks.iter().any(
        |target| matches!(target, FeedTarget::PullRequest(pr) if pr.key == "dashpay/platform#7044")
    ));
    let d2 = &page.items[1];
    assert!(!d2.open);
    assert_eq!(
        d2.answer.as_ref().map(|answer| answer.text.as_str()),
        Some("Option B")
    );
    assert_eq!(page.items[2].epics[0].id.as_str(), "R-1");
    assert_eq!(page.items[3].waits_on, Some(login("bob")));

    // Who reads it changes nothing: the feed has no "mine".
    for caller in [
        person("sam"),
        mac("ana"),
        on("ana", "tool-ana").with_kind(DeviceKind::Agent),
    ] {
        assert_eq!(read(&register, &caller, ReadFeedQuery::default()), page);
    }
    // The answer of the 16th is four days old on the 20th.
    let fresh = read(
        &register,
        &person("bob"),
        ReadFeedQuery {
            closed_within_days: Some(3),
            ..ReadFeedQuery::default()
        },
    );
    assert_eq!(ids(&fresh), vec!["D-1", "Q-1", "E-1"]);
    let blocking = read(
        &register,
        &person("bob"),
        ReadFeedQuery {
            blocks: Some("dashpay/platform#7044".to_owned()),
            ..ReadFeedQuery::default()
        },
    );
    assert_eq!(ids(&blocking), vec!["D-1"]);
    let expectations = read(
        &register,
        &person("bob"),
        ReadFeedQuery {
            kind: Some(FeedKind::Expectation),
            ..ReadFeedQuery::default()
        },
    );
    assert_eq!(ids(&expectations), vec!["E-1"]);
}

#[test]
fn should_page_with_a_cursor_of_its_own() {
    let register = register_with_records();
    let first = read(
        &register,
        &person("bob"),
        ReadFeedQuery {
            limit: Some(3),
            ..ReadFeedQuery::default()
        },
    );
    assert_eq!(ids(&first), vec!["D-1", "D-2", "Q-1"]);
    let second = read(
        &register,
        &person("bob"),
        ReadFeedQuery {
            limit: Some(3),
            cursor: first.next_cursor.clone(),
            ..ReadFeedQuery::default()
        },
    );
    assert_eq!(ids(&second), vec!["E-1"]);
    assert_eq!(second.next_cursor, None);

    // A cursor of another list is refused, and so is made-up text.
    let listed = register
        .list_decisions(
            &person("bob"),
            ListDecisionsQuery {
                limit: Some(1),
                ..ListDecisionsQuery::default()
            },
            at(30),
        )
        .unwrap();
    for cursor in [listed.next_cursor.unwrap(), "not-a-cursor".to_owned()] {
        let error = refused(
            register.read_feed(
                &person("bob"),
                ReadFeedQuery {
                    cursor: Some(cursor),
                    ..ReadFeedQuery::default()
                },
                noon(2026, 12, 20),
            ),
            ErrorCode::InvalidInput,
        );
        assert_eq!(error.problems[0].field, "cursor");
    }
    refused(
        register.read_feed(
            &person("bob"),
            ReadFeedQuery {
                blocks: Some("7044".to_owned()),
                ..ReadFeedQuery::default()
            },
            noon(2026, 12, 20),
        ),
        ErrorCode::InvalidInput,
    );
}

#[test]
fn should_have_no_feed_on_one_computer() {
    let register = local();
    let error = refused(
        register.read_feed(&mac("sam"), ReadFeedQuery::default(), at(0)),
        ErrorCode::NotAllowed,
    );
    assert!(
        error.message.contains("team's register"),
        "{}",
        error.message
    );
    let error = refused(
        register.operator_create_device(&login("sam"), "Roadmap tool", DeviceKind::Feed, at(0)),
        ErrorCode::NotAllowed,
    );
    assert!(error.message.contains("no feed"), "{}", error.message);
}

#[test]
fn should_let_a_feed_token_read_the_feed_and_nothing_else() {
    let register = register_with_records();
    let tool = feed_token(&register);
    assert_eq!(tool.kind, DeviceKind::Feed);
    assert_eq!(tool.login, login("sam"));
    assert_eq!(
        read(&register, &tool, ReadFeedQuery::default()),
        read(&register, &person("bob"), ReadFeedQuery::default())
    );
    // Not who it is, not a decision, not a device.
    let error = refused(register.who_am_i(&tool), ErrorCode::NotAllowed);
    assert_eq!(
        error.message,
        "A feed token can only read the feed (whoAmI is something else)."
    );
    refused(
        register.list_decisions(&tool, ListDecisionsQuery::default(), at(30)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.read_decision(&tool, &did("D-1"), at(30)),
        ErrorCode::NotAllowed,
    );
}

#[test]
fn should_let_only_an_admin_make_a_feed_token() {
    let register = team();
    let feed = || CreateDeviceRequest {
        name: "Roadmap tool".to_owned(),
        kind: DeviceKind::Feed,
    };
    // sam is the admin, signed in through a browser.
    let made = register
        .create_device(&person("sam"), feed(), at(0))
        .unwrap();
    assert_eq!(made.device.kind, DeviceKind::Feed);
    assert_eq!(made.device.owner, login("sam"));
    // ana is not an admin, in a browser or as the operator names her.
    let error = refused(
        register.create_device(&person("ana"), feed(), at(0)),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Only an admin may make a feed token, and ana is not one."
    );
    refused(
        register.operator_create_device(&login("ana"), "Roadmap tool", DeviceKind::Feed, at(0)),
        ErrorCode::NotAllowed,
    );
    // A device never makes a token, a feed token's least of all.
    refused(
        register.create_device(&mac("sam").with_admin(), feed(), at(0)),
        ErrorCode::NotAllowed,
    );
    let tool = feed_token(&register);
    refused(
        register.create_device(&tool, feed(), at(0)),
        ErrorCode::NotAllowed,
    );
    // ana's own devices are hers to make as before.
    register
        .create_device(
            &person("ana"),
            CreateDeviceRequest {
                name: "Laptop".to_owned(),
                kind: DeviceKind::Person,
            },
            at(0),
        )
        .unwrap();

    // Revoked, it reads nothing.
    let device = made.device.id.clone();
    register
        .revoke_device(&person("sam"), &device, at(2))
        .unwrap();
    assert_eq!(
        register.authenticate_token(made.token.expose(), at(3)),
        None
    );
}
