//! Lists: decisions in both orders, search, and the team log, page by page.

use decisions_core::api::{
    ErrorCode, FindDecisionsQuery, ListDecisionsQuery, ListEventsQuery, ListOrder, StatusFilter,
    UpdateDecisionRequest,
};
use decisions_core::edit::FieldChange;
use decisions_core::event::EventKind;
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::status::StatusKind;
use pretty_assertions::assert_eq;

use super::refused;
use crate::Register;
use crate::testing::*;

/// Five decisions that free 0, 1, 2, 3 and 4 threads, in that order, the
/// last one for `bob` and about another repository.
fn five() -> Register {
    let register = team();
    for (index, name) in ["zero", "one", "two", "three", "four"].iter().enumerate() {
        let mut filing = filing();
        filing.question = format!("How should number {name} be built?");
        filing.links = (0..index)
            .map(|thread_number| {
                NewLink::blocks(LinkTarget::Thread {
                    thread: thread(&format!("t-{name}-{thread_number}")),
                })
            })
            .collect();
        if index == 4 {
            filing.decider = Some(login("bob"));
            filing.project = Some(repo("dashpay/tenderdash"));
            filing.options[0].title = "Use a zebra crossing".to_owned();
        }
        file(&register, &mac("ana"), name, filing, index as i64);
    }
    register
}

fn all_pages(register: &Register, query: ListDecisionsQuery) -> (Vec<String>, usize) {
    let mut ids = Vec::new();
    let mut pages = 0;
    let mut cursor = None;
    loop {
        let page = register
            .list_decisions(
                &person("sam"),
                ListDecisionsQuery {
                    cursor,
                    ..query.clone()
                },
                at(60),
            )
            .unwrap();
        pages += 1;
        ids.extend(page.items.iter().map(|view| view.decision.id.to_string()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            return (ids, pages);
        }
    }
}

#[test]
fn should_list_in_the_order_of_needs_me_page_by_page() {
    let register = five();
    let (ids, pages) = all_pages(
        &register,
        ListDecisionsQuery {
            limit: Some(2),
            ..ListDecisionsQuery::default()
        },
    );
    // The level first: two, three and four threads are High, and among
    // them the lower number comes first, not the one that frees the most;
    // then one (Medium), none (Low).
    assert_eq!(ids, vec!["D-3", "D-4", "D-5", "D-2", "D-1"]);
    assert_eq!(pages, 3);
    // One page holds them all when it is big enough, with no cursor.
    let whole = register
        .list_decisions(&person("sam"), ListDecisionsQuery::default(), at(60))
        .unwrap();
    assert_eq!(whole.items.len(), 5);
    assert_eq!(whole.next_cursor, None);
    assert_eq!(whole.items[0].frees.threads, 2);
}

#[test]
fn should_list_most_recently_changed_first_page_by_page() {
    let register = five();
    // The oldest is edited last, so it comes first.
    register
        .update_decision(
            &person("sam"),
            &did("D-1"),
            UpdateDecisionRequest {
                expected_version: 1,
                changes: vec![FieldChange::Area(Some("sdk".to_owned()))],
            },
            at(30),
        )
        .unwrap();
    let (ids, pages) = all_pages(
        &register,
        ListDecisionsQuery {
            order: Some(ListOrder::Recent),
            limit: Some(2),
            ..ListDecisionsQuery::default()
        },
    );
    assert_eq!(ids, vec!["D-1", "D-5", "D-4", "D-3", "D-2"]);
    assert_eq!(pages, 3);
}

#[test]
fn should_list_what_frees_the_most_first_page_by_page() {
    let register = five();
    // D-1 frees nothing but is set to Critical by hand: first in the order
    // of Needs me, last in the order of what frees the most.
    register
        .update_decision(
            &person("sam"),
            &did("D-1"),
            UpdateDecisionRequest {
                expected_version: 1,
                changes: vec![FieldChange::Level(Some(
                    decisions_core::decision::Level::Critical,
                ))],
            },
            at(30),
        )
        .unwrap();
    let importance = all_pages(&register, ListDecisionsQuery::default()).0;
    assert_eq!(importance, vec!["D-1", "D-3", "D-4", "D-5", "D-2"]);
    let (ids, pages) = all_pages(
        &register,
        ListDecisionsQuery {
            order: Some(ListOrder::Frees),
            limit: Some(2),
            ..ListDecisionsQuery::default()
        },
    );
    assert_eq!(ids, vec!["D-5", "D-4", "D-3", "D-2", "D-1"]);
    assert_eq!(pages, 3);
    // A cursor of one order is refused in the other.
    let first = register
        .list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                order: Some(ListOrder::Frees),
                limit: Some(2),
                ..ListDecisionsQuery::default()
            },
            at(60),
        )
        .unwrap();
    let refused_cursor = register.list_decisions(
        &person("sam"),
        ListDecisionsQuery {
            cursor: first.next_cursor,
            ..ListDecisionsQuery::default()
        },
        at(60),
    );
    refused(refused_cursor, ErrorCode::InvalidInput);
}

#[test]
fn should_filter_a_list_by_decider_status_project_and_text() {
    let register = five();
    // Every filing waits for its decider; D-2 is answered.
    let two = register
        .read_decision(&person("sam"), &did("D-2"), at(20))
        .unwrap()
        .decision;
    decide(&register, &two, "A", 20);
    let list = |query: ListDecisionsQuery| all_pages(&register, query).0;
    assert_eq!(
        list(ListDecisionsQuery {
            decider: Some(login("BOB")),
            ..ListDecisionsQuery::default()
        }),
        vec!["D-5"]
    );
    assert_eq!(
        list(ListDecisionsQuery {
            status: Some(StatusFilter(vec![StatusKind::Decided])),
            ..ListDecisionsQuery::default()
        }),
        vec!["D-2"]
    );
    assert_eq!(
        list(ListDecisionsQuery {
            status: Some(StatusFilter(vec![StatusKind::Grading])),
            ..ListDecisionsQuery::default()
        }),
        Vec::<String>::new()
    );
    assert_eq!(
        list(ListDecisionsQuery {
            status: Some(StatusFilter(vec![StatusKind::NeedsYou])),
            project: Some(repo("dashpay/platform")),
            ..ListDecisionsQuery::default()
        }),
        vec!["D-3", "D-4", "D-1"]
    );
    // Every word must be there; the start of a word is enough.
    assert_eq!(
        list(ListDecisionsQuery {
            text: Some("number thr".to_owned()),
            ..ListDecisionsQuery::default()
        }),
        vec!["D-4"]
    );
    assert_eq!(
        list(ListDecisionsQuery {
            text: Some("zebra".to_owned()),
            ..ListDecisionsQuery::default()
        }),
        vec!["D-5"]
    );
    assert!(
        list(ListDecisionsQuery {
            text: Some("zebra three".to_owned()),
            ..ListDecisionsQuery::default()
        })
        .is_empty()
    );
    // Text that holds no word matches nothing, and is not an error.
    assert!(
        list(ListDecisionsQuery {
            text: Some("?!".to_owned()),
            ..ListDecisionsQuery::default()
        })
        .is_empty()
    );
}

#[test]
fn should_refuse_a_cursor_it_did_not_hand_out_for_this_list() {
    let register = five();
    let importance = register
        .list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                limit: Some(2),
                ..ListDecisionsQuery::default()
            },
            at(60),
        )
        .unwrap();
    let error = refused(
        register.list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                order: Some(ListOrder::Recent),
                cursor: importance.next_cursor.clone(),
                ..ListDecisionsQuery::default()
            },
            at(60),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "cursor");
    refused(
        register.list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                cursor: Some("garbage".to_owned()),
                ..ListDecisionsQuery::default()
            },
            at(60),
        ),
        ErrorCode::InvalidInput,
    );
    refused(
        register.list_events(
            &person("sam"),
            ListEventsQuery {
                cursor: importance.next_cursor,
                ..ListEventsQuery::default()
            },
        ),
        ErrorCode::InvalidInput,
    );
}

#[test]
fn should_keep_its_place_when_the_list_changes_between_pages() {
    let register = five();
    let first = register
        .list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                limit: Some(2),
                ..ListDecisionsQuery::default()
            },
            at(60),
        )
        .unwrap();
    // A new decision goes to the top meanwhile: it holds up five threads,
    // so it is Critical, and the level comes before the number.
    let mut filing = filing();
    filing.links = (0..5)
        .map(|n| {
            NewLink::blocks(LinkTarget::Thread {
                thread: thread(&format!("t-new-{n}")),
            })
        })
        .collect();
    file(&register, &mac("ana"), "new", filing, 61);
    let top = register
        .list_decisions(&person("sam"), ListDecisionsQuery::default(), at(62))
        .unwrap();
    assert_eq!(top.items[0].decision.id.as_str(), "D-6");
    let second = register
        .list_decisions(
            &person("sam"),
            ListDecisionsQuery {
                limit: Some(2),
                cursor: first.next_cursor,
                ..ListDecisionsQuery::default()
            },
            at(62),
        )
        .unwrap();
    let ids: Vec<&str> = second
        .items
        .iter()
        .map(|view| view.decision.id.as_str())
        .collect();
    // No row is shown twice: the page starts after the last one seen.
    assert_eq!(ids, vec!["D-5", "D-2"]);
}

#[test]
fn should_find_similar_decisions_before_filing() {
    let register = five();
    let find = |query: FindDecisionsQuery| -> Vec<String> {
        register
            .find_decisions(&mac("ana"), query, at(60))
            .unwrap()
            .decisions
            .into_iter()
            .map(|view| view.decision.id.to_string())
            .collect()
    };
    // Any of the words; the best match first.
    let found = find(FindDecisionsQuery {
        text: "zebra crossing for number four".to_owned(),
        ..FindDecisionsQuery::default()
    });
    assert_eq!(found[0], "D-5");
    assert_eq!(found.len(), 5);
    assert_eq!(
        find(FindDecisionsQuery {
            text: "number".to_owned(),
            limit: Some(2),
            ..FindDecisionsQuery::default()
        })
        .len(),
        2
    );
    assert_eq!(
        find(FindDecisionsQuery {
            text: "number".to_owned(),
            decider: Some(login("bob")),
            ..FindDecisionsQuery::default()
        }),
        vec!["D-5"]
    );
    assert_eq!(
        find(FindDecisionsQuery {
            text: "number".to_owned(),
            project: Some(repo("dashpay/tenderdash")),
            ..FindDecisionsQuery::default()
        }),
        vec!["D-5"]
    );
    // An answered question is still found, unless the caller says not.
    let graded = grade(&register, &mac("ana"), &did("D-1"), 20);
    decide(&register, &graded, "A", 21);
    let by_note = FindDecisionsQuery {
        text: "ahead".to_owned(),
        ..FindDecisionsQuery::default()
    };
    assert_eq!(find(by_note.clone()), vec!["D-1"]);
    assert!(
        find(FindDecisionsQuery {
            include_closed: Some(false),
            ..by_note
        })
        .is_empty()
    );
    // What a person types is never read as query syntax.
    assert!(
        find(FindDecisionsQuery {
            text: "(\"xyzzy\" qqq:^* -".to_owned(),
            ..FindDecisionsQuery::default()
        })
        .is_empty()
    );
    refused(
        register.find_decisions(
            &mac("ana"),
            FindDecisionsQuery {
                text: " ?? ".to_owned(),
                ..FindDecisionsQuery::default()
            },
            at(60),
        ),
        ErrorCode::InvalidInput,
    );
    refused(
        register.find_decisions(
            &mac("ana"),
            FindDecisionsQuery {
                text: "word ".repeat(60),
                ..FindDecisionsQuery::default()
            },
            at(60),
        ),
        ErrorCode::InvalidInput,
    );
}

#[test]
fn should_page_the_team_log_newest_first_and_filter_it() {
    let register = five();
    let graded = grade(&register, &mac("ana"), &did("D-2"), 20);
    decide(&register, &graded, "B", 25);

    let mut all = Vec::new();
    let mut cursor = None;
    loop {
        let page = register
            .list_events(
                &person("bob"),
                ListEventsQuery {
                    cursor,
                    limit: Some(4),
                    ..ListEventsQuery::default()
                },
            )
            .unwrap();
        assert!(page.items.len() <= 4);
        all.extend(page.items);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    // Five filings with one line each, then a grading asked for, graded,
    // decided.
    assert_eq!(all.len(), 8);
    assert_eq!(all[0].event.kind, EventKind::Decided);
    assert_eq!(all[2].event.kind, EventKind::GradingRequested);
    assert_eq!(all[7].event.kind, EventKind::Filed);
    let ids: Vec<&str> = all.iter().map(|entry| entry.event.id.as_str()).collect();
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(unique.len(), 8);
    assert!(
        all.windows(2)
            .all(|pair| pair[0].event.at >= pair[1].event.at)
    );
    // Each row carries enough of its decision to be shown.
    assert_eq!(all[0].question, "How should number one be built?");
    assert_eq!(all[0].project, Some(repo("dashpay/platform")));

    let list = |query: ListEventsQuery| register.list_events(&person("bob"), query).unwrap().items;
    // The log of answers.
    let answers = list(ListEventsQuery {
        kind: Some(EventKind::Decided),
        ..ListEventsQuery::default()
    });
    assert_eq!(answers.len(), 1);
    assert_eq!(
        answers[0].event.summary,
        "Answered: option B, \"Option B\"."
    );
    assert_eq!(answers[0].event.who.login, login("sam"));
    // By person, by decision, by repository, by time, by words.
    assert_eq!(
        list(ListEventsQuery {
            person: Some(login("sam")),
            ..ListEventsQuery::default()
        })
        .len(),
        1
    );
    assert_eq!(
        list(ListEventsQuery {
            decision: Some(did("D-2")),
            ..ListEventsQuery::default()
        })
        .len(),
        4
    );
    assert_eq!(
        list(ListEventsQuery {
            project: Some(repo("dashpay/tenderdash")),
            ..ListEventsQuery::default()
        })
        .len(),
        1
    );
    assert_eq!(
        list(ListEventsQuery {
            from: Some(at(20)),
            to: Some(at(25)),
            ..ListEventsQuery::default()
        })
        .len(),
        2
    );
    assert_eq!(
        list(ListEventsQuery {
            text: Some("number four".to_owned()),
            ..ListEventsQuery::default()
        })
        .len(),
        1
    );
    assert_eq!(
        list(ListEventsQuery {
            text: Some("answered".to_owned()),
            ..ListEventsQuery::default()
        })
        .len(),
        1
    );
    assert!(
        list(ListEventsQuery {
            text: Some("100%".to_owned()),
            ..ListEventsQuery::default()
        })
        .is_empty()
    );
}
