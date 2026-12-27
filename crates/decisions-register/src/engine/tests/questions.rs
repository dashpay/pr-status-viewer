//! Questions: what one person asks another, the moves between the two,
//! and how one computer of the asker takes an answer to tell the
//! question's threads.

use chrono::{DateTime, TimeZone, Utc};
use decisions_core::api::{
    ChangeEvent, ErrorCode, FileExpectationRequest, FileQuestionRequest, ListQuestionsQuery,
    MoveQuestionRequest, PutTeamRequest, QuestionFilter, QuestionView,
};
use decisions_core::expectation::{About, NewParty};
use decisions_core::ids::{QuestionId, TeamName};
use decisions_core::question::{Move, MoveKind, NewQuestion, State, StepKind};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

/// Noon UTC on that day.
fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
}

fn qid(number: u64) -> QuestionId {
    QuestionId::numbered(number)
}

/// A yes or no question for the person `of`.
pub(crate) fn new_question(of: &str) -> NewQuestion {
    NewQuestion {
        question: "Are we using ML-DSA-44 for voting keys?".to_owned(),
        context: String::new(),
        asked_of: NewParty::Person { login: login(of) },
        choices: vec!["Yes".to_owned(), "No".to_owned()],
        project: None,
        blocks: Vec::new(),
        threads: Vec::new(),
    }
}

/// The same question, naming two threads to tell.
fn with_threads(of: &str) -> NewQuestion {
    NewQuestion {
        threads: vec![thread("thr_wallet"), thread("thr_sdk")],
        ..new_question(of)
    }
}

fn ask(register: &Register, by: &Caller, name: &str, new: NewQuestion) -> QuestionView {
    register
        .file_question(
            by,
            FileQuestionRequest {
                key: key(&format!("ask-{name}-0000")),
                question: new,
            },
            noon(2026, 12, 17),
        )
        .unwrap()
        .question
}

/// Makes a move at the question's current version.
fn go(
    register: &Register,
    who: &Caller,
    id: &QuestionId,
    movement: Move,
    now: DateTime<Utc>,
) -> QuestionView {
    let version = register
        .read_question(who, id, now)
        .unwrap()
        .question
        .question
        .version;
    register
        .move_question(who, id, MoveQuestionRequest { version, movement }, now)
        .unwrap()
        .question
}

fn yes() -> Move {
    Move::Answer {
        choice: Some(0),
        text: None,
    }
}

#[test]
fn should_ask_a_question_once_and_show_it_to_both_sides() {
    let register = team();
    let asked = ask(&register, &person("sam"), "keys", new_question("ana"));
    assert_eq!(asked.question.id, qid(1));
    assert_eq!(asked.question.asked_by, login("sam"));
    assert_eq!(asked.question.state, State::Asked);
    assert_eq!(asked.question.answers, 0);
    assert_eq!(asked.waits_on, Some(login("ana")));
    assert!(!asked.needs_me);
    assert_eq!(asked.moves, [MoveKind::AddContext, MoveKind::Withdraw]);

    // The same key again asks nothing new.
    let again = register
        .file_question(
            &person("sam"),
            FileQuestionRequest {
                key: key("ask-keys-0000"),
                question: new_question("bob"),
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.question.question, asked.question);

    // It waits on ana, who has her moves.
    let for_ana = register
        .read_question(&person("ana"), &qid(1), noon(2026, 12, 17))
        .unwrap()
        .question;
    assert!(for_ana.needs_me);
    assert_eq!(for_ana.moves, [MoveKind::Answer, MoveKind::AskBack]);
    // Anyone on the team can read it, and can do nothing to it.
    let for_bob = register
        .read_question(&person("bob"), &qid(1), noon(2026, 12, 17))
        .unwrap()
        .question;
    assert!(for_bob.moves.is_empty());
    assert!(!for_bob.needs_me);
    refused(
        register.read_question(&person("sam"), &qid(9), noon(2026, 12, 17)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_refuse_a_question_core_refuses_and_one_nobody_could_answer() {
    let register = team();
    let now = noon(2026, 12, 17);
    let request = |new| FileQuestionRequest {
        key: key("ask-bad-0000"),
        question: new,
    };
    // For oneself, and not a question.
    let mut bad = new_question("sam");
    bad.question = "Use ML-DSA-44".to_owned();
    let error = refused(
        register.file_question(&person("sam"), request(bad), now),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<_> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["question", "askedOf"]);

    // For someone who cannot sign in.
    let error = refused(
        register.file_question(&person("sam"), request(new_question("stranger")), now),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "askedOf");
    assert_eq!(
        error.problems[0].message,
        "stranger is not on the list of people who may sign in, so could never answer."
    );

    // Blocking a decision the register does not hold, and a restricted one.
    let mut blocking = new_question("ana");
    blocking.blocks = vec![
        About::Decision {
            decision: did("D-9"),
        },
        About::Decision {
            decision: did("L-1"),
        },
    ];
    let error = refused(
        register.file_question(&person("sam"), request(blocking), now),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "blocks[0]");
    assert_eq!(error.problems[0].message, "There is no decision D-9.");
    assert!(
        error.problems[1]
            .message
            .starts_with("L-1 is a restricted decision")
    );

    // Nothing was stored by any of them.
    assert!(
        register
            .list_questions(
                &person("sam"),
                ListQuestionsQuery {
                    show: Some(QuestionFilter::All),
                    ..Default::default()
                },
                now
            )
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn should_keep_a_key_to_the_one_thing_it_filed() {
    let register = team();
    let now = noon(2026, 12, 17);
    let shared = key("one-key-for-two-0000");
    register
        .file_question(
            &person("sam"),
            FileQuestionRequest {
                key: shared.clone(),
                question: new_question("ana"),
            },
            now,
        )
        .unwrap();
    // The key that asked a question files no expectation and no decision.
    let error = refused(
        register.file_expectation(
            &person("sam"),
            FileExpectationRequest {
                key: shared.clone(),
                expectation: super::expectations::new_expectation(
                    "ana",
                    chrono::NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
                ),
                thread: None,
            },
            now,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "key");
    let error = refused(
        register.file_decision(
            &person("sam"),
            decisions_core::api::FileDecisionRequest {
                key: shared,
                filing: filing(),
                thread: None,
                moved: None,
            },
            now,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "This key has already asked a question. Use a new key for a decision."
    );
    // And a key that filed a decision asks no question.
    file(&register, &person("sam"), "host", filing(), 0);
    let error = refused(
        register.file_question(
            &person("sam"),
            FileQuestionRequest {
                key: key("key-host-0000"),
                question: new_question("ana"),
            },
            now,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "This key has already filed something else. Use a new key for a question."
    );
}

#[test]
fn should_name_a_decision_the_register_holds_and_address_a_team_to_its_lead() {
    let register = team();
    let decision = filed_and_graded(&register, "host", filing());
    let admin = person("sam").with_admin();
    let mobile = TeamName::parse("mobile").unwrap();
    register
        .put_team(
            &admin,
            &mobile,
            PutTeamRequest {
                title: "Mobile".to_owned(),
                lead: login("ana"),
                members: vec![login("bob")],
            },
        )
        .unwrap();
    let mut for_team = new_question("ana");
    for_team.asked_of = NewParty::Team {
        team: mobile.clone(),
    };
    for_team.blocks = vec![About::Decision {
        decision: decision.decision.id.clone(),
    }];
    let asked = ask(&register, &person("sam"), "team", for_team.clone());
    assert_eq!(asked.question.asked_of.answers(), &login("ana"));
    assert_eq!(asked.question.asked_of.team(), Some(&mobile));
    assert_eq!(asked.waits_on, Some(login("ana")));
    assert_eq!(asked.question.blocks.len(), 1);

    // A new lead does not take over what was already asked of the old one.
    register
        .put_team(
            &admin,
            &mobile,
            PutTeamRequest {
                title: "Mobile".to_owned(),
                lead: login("bob"),
                members: Vec::new(),
            },
        )
        .unwrap();
    let kept = register
        .read_question(&person("sam"), &qid(1), noon(2026, 12, 18))
        .unwrap()
        .question;
    assert_eq!(kept.question.asked_of.answers(), &login("ana"));

    // An unknown team is refused.
    for_team.asked_of = NewParty::Team {
        team: TeamName::parse("core").unwrap(),
    };
    let error = refused(
        register.file_question(
            &person("sam"),
            FileQuestionRequest {
                key: key("ask-core-0000"),
                question: for_team,
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].message, "There is no team named core.");
}

#[test]
fn should_carry_a_question_from_asked_back_to_a_changed_answer() {
    let register = team();
    let (sam, ana, bob) = (person("sam"), person("ana"), person("bob"));
    ask(&register, &sam, "keys", new_question("ana"));
    let at18 = noon(2026, 12, 18);

    // Not sam's to answer, and nobody else's at all.
    let answer = || MoveQuestionRequest {
        version: 1,
        movement: yes(),
    };
    let error = refused(
        register.move_question(&sam, &qid(1), answer(), at18),
        ErrorCode::NotAllowed,
    );
    assert_eq!(error.message, "Only ana, who was asked, can do this.");
    refused(
        register.move_question(&bob, &qid(1), answer(), at18),
        ErrorCode::NotAllowed,
    );

    let back = go(
        &register,
        &ana,
        &qid(1),
        Move::AskBack {
            question: "For identity keys too, or only voting?".to_owned(),
        },
        at18,
    );
    assert_eq!(back.question.state, State::Clarifying);
    assert_eq!(back.waits_on, Some(login("sam")));

    // A move against the version before that is refused.
    let error = refused(
        register.move_question(
            &sam,
            &qid(1),
            MoveQuestionRequest {
                version: 1,
                movement: Move::Clarify {
                    text: "Only voting.".to_owned(),
                },
            },
            at18,
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(2));
    // Nothing is answered while it waits on the asker.
    let error = refused(
        register.move_question(
            &ana,
            &qid(1),
            MoveQuestionRequest {
                version: 2,
                movement: yes(),
            },
            at18,
        ),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        error.message,
        "\"Answer\" is not possible for a question that is waiting for a reply to what was asked back."
    );

    let clarified = go(
        &register,
        &sam,
        &qid(1),
        Move::Clarify {
            text: "Only voting.".to_owned(),
        },
        at18,
    );
    assert_eq!(clarified.waits_on, Some(login("ana")));

    // An answer that says nothing is refused with its problem.
    let error = refused(
        register.move_question(
            &ana,
            &qid(1),
            MoveQuestionRequest {
                version: 3,
                movement: Move::Answer {
                    choice: None,
                    text: None,
                },
            },
            at18,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "text");

    let answered = go(&register, &ana, &qid(1), yes(), at18);
    assert_eq!(answered.question.answers, 1);
    assert_eq!(answered.waits_on, None);
    assert_eq!(answered.moves, [MoveKind::Answer]);
    let changed = go(
        &register,
        &ana,
        &qid(1),
        Move::Answer {
            choice: Some(1),
            text: Some("I checked: it is Falcon.".to_owned()),
        },
        noon(2026, 12, 19),
    );
    assert_eq!(changed.question.answers, 2);
    assert_eq!(changed.question.answer().unwrap().choice, Some(1));
    let kinds: Vec<_> = changed
        .question
        .exchange
        .iter()
        .map(|step| step.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            StepKind::Asked,
            StepKind::AskedBack,
            StepKind::Clarified,
            StepKind::Answered,
            StepKind::Answered
        ]
    );
    // Stored, not only answered with.
    let read = register
        .read_question(&sam, &qid(1), noon(2026, 12, 19))
        .unwrap()
        .question;
    assert_eq!(read.question, changed.question);
    assert!(read.moves.is_empty());
}

#[test]
fn should_list_only_the_questions_whose_threads_are_still_to_be_told_when_asked() {
    let register = team();
    let (sam, ana) = (mac("sam"), person("ana"));
    let now = noon(2026, 12, 18);
    // Q-1 names threads and is answered. Q-2 names threads and still
    // waits. Q-3 is answered and names none. Q-4 is ana's, answered, with
    // threads of hers.
    ask(&register, &sam, "told", with_threads("ana"));
    ask(&register, &sam, "waits", with_threads("ana"));
    ask(&register, &sam, "silent", new_question("ana"));
    ask(&register, &ana, "hers", with_threads("sam"));
    go(&register, &ana, &qid(1), yes(), now);
    go(&register, &ana, &qid(3), yes(), now);
    go(&register, &sam, &qid(4), yes(), now);
    let numbers = |query: ListQuestionsQuery| -> Vec<u64> {
        register
            .list_questions(&sam, query, now)
            .unwrap()
            .items
            .iter()
            .map(|view| view.question.id.number())
            .collect()
    };
    let telling = |wanted: bool, show: QuestionFilter| ListQuestionsQuery {
        needs_telling: Some(wanted),
        show: Some(show),
        ..Default::default()
    };
    // Answered, with threads, and no computer has taken the answer.
    assert_eq!(numbers(telling(true, QuestionFilter::All)), [4, 1]);
    assert_eq!(numbers(telling(true, QuestionFilter::Closed)), [4, 1]);
    // An open question has no answer to tell.
    assert_eq!(numbers(telling(true, QuestionFilter::Open)), [0_u64; 0]);
    assert_eq!(numbers(telling(false, QuestionFilter::All)), [3, 2]);
    // With the other filters: only the ones sam asked or was asked.
    let mine = ListQuestionsQuery {
        involves: Some(login("sam")),
        ..telling(true, QuestionFilter::Closed)
    };
    assert_eq!(numbers(mine.clone()), [4, 1]);
    // The same as core says of each question, one by one.
    for view in register
        .list_questions(&sam, telling(true, QuestionFilter::All), now)
        .unwrap()
        .items
    {
        assert!(view.question.needs_telling(), "{}", view.question.id);
    }

    // Sam's computer takes the answer to Q-1: it is no longer listed.
    register.claim_question_notice(&sam, &qid(1), now).unwrap();
    assert_eq!(numbers(mine.clone()), [4]);
    // It gives the answer back: listed again.
    register
        .release_question_notice(&sam, &qid(1), now)
        .unwrap();
    assert_eq!(numbers(mine.clone()), [4, 1]);
    // Taken again, and then ana changes her answer: to be told once more.
    register.claim_question_notice(&sam, &qid(1), now).unwrap();
    go(
        &register,
        &ana,
        &qid(1),
        Move::Answer {
            choice: Some(1),
            text: None,
        },
        now,
    );
    assert_eq!(numbers(mine), [4, 1]);
    // An agent's device may list this way too: it reads, and cannot tell.
    let tool = mac("sam").with_kind(decisions_core::api::DeviceKind::Agent);
    assert_eq!(
        register
            .list_questions(&tool, telling(true, QuestionFilter::All), now)
            .unwrap()
            .items
            .len(),
        2
    );
}

#[test]
fn should_list_by_who_is_involved_and_page_newest_first() {
    let register = team();
    let (sam, ana) = (person("sam"), person("ana"));
    for name in ["one", "two", "three"] {
        ask(&register, &sam, name, new_question("ana"));
    }
    ask(&register, &ana, "four", new_question("bob"));
    let now = noon(2026, 12, 18);
    go(
        &register,
        &sam,
        &qid(1),
        Move::Withdraw { reason: None },
        now,
    );
    go(&register, &ana, &qid(2), yes(), now);
    let numbers = |query: ListQuestionsQuery| -> Vec<u64> {
        register
            .list_questions(&sam, query, now)
            .unwrap()
            .items
            .iter()
            .map(|view| view.question.id.number())
            .collect()
    };
    // Open ones by default, newest first.
    assert_eq!(numbers(ListQuestionsQuery::default()), [4, 3]);
    assert_eq!(
        numbers(ListQuestionsQuery {
            show: Some(QuestionFilter::Closed),
            ..Default::default()
        }),
        [2, 1]
    );
    assert_eq!(
        numbers(ListQuestionsQuery {
            show: Some(QuestionFilter::All),
            ..Default::default()
        }),
        [4, 3, 2, 1]
    );
    assert_eq!(
        numbers(ListQuestionsQuery {
            waits_on: Some(login("ana")),
            ..Default::default()
        }),
        [3]
    );
    assert_eq!(
        numbers(ListQuestionsQuery {
            involves: Some(login("bob")),
            ..Default::default()
        }),
        [4]
    );
    assert_eq!(
        numbers(ListQuestionsQuery {
            involves: Some(login("sam")),
            show: Some(QuestionFilter::Closed),
            ..Default::default()
        }),
        [2, 1]
    );

    let all = |cursor| ListQuestionsQuery {
        show: Some(QuestionFilter::All),
        limit: Some(3),
        cursor,
        ..Default::default()
    };
    let first = register.list_questions(&sam, all(None), now).unwrap();
    assert_eq!(first.items.len(), 3);
    let second = register
        .list_questions(&sam, all(first.next_cursor.clone()), now)
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_eq!(second.items[0].question.id, qid(1));
    assert_eq!(second.next_cursor, None);
    refused(
        register.list_questions(
            &sam,
            ListQuestionsQuery {
                cursor: Some("nonsense".to_owned()),
                ..Default::default()
            },
            now,
        ),
        ErrorCode::InvalidInput,
    );
}

#[test]
fn should_announce_every_asking_and_move_to_everyone() {
    let register = team();
    let changes = register.subscribe();
    let (sam, ana) = (person("sam"), person("ana"));
    ask(&register, &sam, "keys", new_question("ana"));
    go(&register, &ana, &qid(1), yes(), noon(2026, 12, 18));
    let seen: Vec<_> = changes.try_iter().collect();
    assert_eq!(seen.len(), 2);
    for (change, version) in seen.iter().zip([1, 2]) {
        assert!(change.visible_to(&login("bob")));
        match &change.event {
            ChangeEvent::Question {
                question,
                version: at,
                ..
            } => {
                assert_eq!(question, &qid(1));
                assert_eq!(*at, version);
            }
            other => panic!("not a question change: {other:?}"),
        }
    }
    // A reader that lost its place gets the same two back from the file.
    let replayed = register.changes_after(0, 100).unwrap();
    assert_eq!(replayed, seen);
    // A refused move announces nothing.
    refused(
        register.move_question(
            &sam,
            &qid(1),
            MoveQuestionRequest {
                version: 2,
                movement: yes(),
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::NotAllowed,
    );
    assert_eq!(changes.try_iter().count(), 0);
}

#[test]
fn should_keep_questions_out_of_a_restricted_local_register() {
    let register = local();
    let sam = mac("sam");
    let now = noon(2026, 12, 17);
    let error = refused(
        register.file_question(
            &sam,
            FileQuestionRequest {
                key: key("ask-local-0000"),
                question: new_question("ana"),
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Questions live in the team's register, not on one computer."
    );
    refused(
        register.list_questions(&sam, Default::default(), now),
        ErrorCode::NotAllowed,
    );
    refused(
        register.read_question(&sam, &qid(1), now),
        ErrorCode::NotAllowed,
    );
    refused(
        register.move_question(
            &sam,
            &qid(1),
            MoveQuestionRequest {
                version: 1,
                movement: yes(),
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.claim_question_notice(&sam, &qid(1), now),
        ErrorCode::NotAllowed,
    );
    refused(
        register.release_question_notice(&sam, &qid(1), now),
        ErrorCode::NotAllowed,
    );
}

#[test]
fn should_carry_questions_in_the_export() {
    let register = team();
    ask(&register, &person("sam"), "keys", with_threads("ana"));
    go(
        &register,
        &person("ana"),
        &qid(1),
        yes(),
        noon(2026, 12, 18),
    );
    let export = register.operator_export(noon(2026, 12, 18)).unwrap();
    assert_eq!(export.questions.len(), 1);
    assert_eq!(export.questions[0].id, qid(1));
    assert_eq!(export.questions[0].exchange.len(), 2);
    assert_eq!(export.questions[0].threads.len(), 2);
}

#[test]
fn should_let_one_computer_of_the_asker_take_an_answer_to_tell_its_threads() {
    let register = team();
    let ana = person("ana");
    ask(&register, &person("sam"), "keys", with_threads("ana"));
    let at18 = noon(2026, 12, 18);

    // Nothing to tell before there is an answer.
    let error = refused(
        register.claim_question_notice(&mac("sam"), &qid(1), at18),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(
        error.message,
        "The question is waiting for an answer, so there is no answer to tell."
    );
    let answered = go(&register, &ana, &qid(1), yes(), at18);

    // Only a computer with its own token, and only the asker's.
    let error = refused(
        register.claim_question_notice(&person("sam"), &qid(1), at18),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Only a computer with its own token can take work."
    );
    let error = refused(
        register.claim_question_notice(&mac("ana"), &qid(1), at18),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Only a computer of sam, who asked, tells its threads the answer."
    );

    let changes = register.subscribe();
    let claimed = register
        .claim_question_notice(&mac("sam"), &qid(1), at18)
        .unwrap();
    assert_eq!(
        claimed.message,
        "Question Q-1 has been answered by ana.\n\nQuestion: Are we using ML-DSA-44 for voting keys?\nAnswer: Yes\n\nsam asked this and named this thread to be told the answer."
    );
    let told = claimed.question.question.told.clone().unwrap();
    assert_eq!(told.answer, 1);
    assert_eq!(told.by.as_str(), "mac-sam");
    assert_eq!(told.at, at18);
    // A computer's doing, not a move: the version stays, and the change
    // is announced all the same.
    assert_eq!(claimed.question.question.version, answered.question.version);
    assert_eq!(changes.try_iter().count(), 1);

    // A second claim for the same answer is refused, on any computer.
    for second in [on("sam", "laptop-sam"), mac("sam")] {
        let error = refused(
            register.claim_question_notice(&second, &qid(1), at18),
            ErrorCode::InvalidTransition,
        );
        assert_eq!(
            error.message,
            "Its threads are already told of this answer, by mac-sam."
        );
    }
    // Stored: a later read shows who took it.
    let read = register
        .read_question(&ana, &qid(1), at18)
        .unwrap()
        .question;
    assert_eq!(read.question.told, Some(told));
    refused(
        register.claim_question_notice(&mac("sam"), &qid(9), at18),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_give_an_answer_back_so_that_it_can_be_tried_again() {
    let register = team();
    let ana = person("ana");
    ask(&register, &person("sam"), "keys", with_threads("ana"));
    let at18 = noon(2026, 12, 18);
    go(&register, &ana, &qid(1), yes(), at18);

    // Nothing is held yet.
    refused(
        register.release_question_notice(&mac("sam"), &qid(1), at18),
        ErrorCode::InvalidTransition,
    );
    register
        .claim_question_notice(&mac("sam"), &qid(1), at18)
        .unwrap();
    // Only the computer that took it gives it back.
    let error = refused(
        register.release_question_notice(&on("sam", "laptop-sam"), &qid(1), at18),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Only mac-sam, the computer that took this answer, can give it back."
    );
    refused(
        register.release_question_notice(&mac("ana"), &qid(1), at18),
        ErrorCode::NotAllowed,
    );
    refused(
        register.release_question_notice(&person("sam"), &qid(1), at18),
        ErrorCode::NotAllowed,
    );
    let back = register
        .release_question_notice(&mac("sam"), &qid(1), at18)
        .unwrap();
    assert_eq!(back.question.question.told, None);

    // The other computer may now take it, and tells the threads.
    register
        .claim_question_notice(&on("sam", "laptop-sam"), &qid(1), at18)
        .unwrap();

    // The answer changes: it is taken again, and giving that back leaves
    // the first telling as it was.
    go(
        &register,
        &ana,
        &qid(1),
        Move::Answer {
            choice: Some(1),
            text: None,
        },
        noon(2026, 12, 19),
    );
    let again = register
        .claim_question_notice(&mac("sam"), &qid(1), noon(2026, 12, 19))
        .unwrap();
    assert!(
        again
            .message
            .starts_with("The answer to question Q-1 was changed by ana.")
    );
    assert_eq!(again.question.question.told.as_ref().unwrap().answer, 2);
    let back = register
        .release_question_notice(&mac("sam"), &qid(1), noon(2026, 12, 19))
        .unwrap();
    let told = back.question.question.told.unwrap();
    assert_eq!(told.answer, 1);
    assert_eq!(told.by.as_str(), "laptop-sam");
    assert_eq!(told.before, None);
}

#[test]
fn should_take_no_answer_of_a_question_that_names_no_thread() {
    let register = team();
    ask(&register, &person("sam"), "keys", new_question("ana"));
    go(
        &register,
        &person("ana"),
        &qid(1),
        yes(),
        noon(2026, 12, 18),
    );
    let error = refused(
        register.claim_question_notice(&mac("sam"), &qid(1), noon(2026, 12, 18)),
        ErrorCode::InvalidTransition,
    );
    assert_eq!(error.message, "The question names no thread to tell.");
}
