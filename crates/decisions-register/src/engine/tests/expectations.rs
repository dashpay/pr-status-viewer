//! Expectations: what one person expects of another or of a team, the
//! moves between the two, sub-expectations and the trace of a miss.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use decisions_core::api::{
    ChangeEvent, ErrorCode, ExpectationFilter, ExpectationView, FileExpectationRequest,
    ListExpectationsQuery, MoveExpectationRequest, PutTeamRequest,
};
use decisions_core::expectation::{
    About, Cause, Move, MoveKind, NewExpectation, NewParty, Standing, State, Trouble,
};
use decisions_core::ids::{ExpectationId, TeamName};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

fn day(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// Noon UTC on that day.
fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
}

fn eid(number: u64) -> ExpectationId {
    ExpectationId::numbered(number)
}

fn mobile() -> TeamName {
    TeamName::parse("mobile").unwrap()
}

/// An expectation of the person `of`, due on `due`.
pub(crate) fn new_expectation(of: &str, due: NaiveDate) -> NewExpectation {
    NewExpectation {
        what: "Post-quantum identity registration is complete on iOS.".to_owned(),
        why: String::new(),
        expected_of: NewParty::Person { login: login(of) },
        due,
        parent: None,
        project: None,
        about: Vec::new(),
    }
}

fn file(register: &Register, by: &Caller, name: &str, new: NewExpectation) -> ExpectationView {
    register
        .file_expectation(
            by,
            FileExpectationRequest {
                key: key(&format!("expect-{name}-0000")),
                expectation: new,
            },
            noon(2026, 12, 17),
        )
        .unwrap()
        .expectation
}

/// Makes a move at the expectation's current version.
fn go(
    register: &Register,
    who: &Caller,
    id: &ExpectationId,
    movement: Move,
    now: DateTime<Utc>,
) -> ExpectationView {
    let version = register
        .read_expectation(who, id, now)
        .unwrap()
        .expectation
        .expectation
        .version;
    register
        .move_expectation(who, id, MoveExpectationRequest { version, movement }, now)
        .unwrap()
        .expectation
}

#[test]
fn should_file_an_expectation_once_and_show_it_to_both_sides() {
    let register = team();
    let filed = file(
        &register,
        &person("sam"),
        "ios",
        new_expectation("ana", day(2027, 1, 15)),
    );
    assert_eq!(filed.expectation.id, eid(1));
    assert_eq!(filed.expectation.expected_by, login("sam"));
    assert_eq!(filed.expectation.state, State::Proposed);
    assert_eq!(filed.standing, Standing::Unanswered);
    assert_eq!(filed.waits_on, Some(login("ana")));
    assert!(!filed.critical_for_me);
    assert_eq!(filed.moves, [MoveKind::Propose, MoveKind::Withdraw]);

    // The same key again files nothing new.
    let again = register
        .file_expectation(
            &person("sam"),
            FileExpectationRequest {
                key: key("expect-ios-0000"),
                expectation: new_expectation("bob", day(2027, 2, 1)),
            },
            noon(2026, 12, 17),
        )
        .unwrap();
    assert!(again.already_existed);
    assert_eq!(again.expectation.expectation, filed.expectation);

    // For ana it comes first, with her moves.
    let for_ana = register
        .read_expectation(&person("ana"), &eid(1), noon(2026, 12, 17))
        .unwrap()
        .expectation;
    assert!(for_ana.critical_for_me);
    assert_eq!(
        for_ana.moves,
        [
            MoveKind::Agree,
            MoveKind::Counter,
            MoveKind::Ask,
            MoveKind::Decline
        ]
    );
    // Anyone on the team can read it, and can do nothing to it.
    let for_bob = register
        .read_expectation(&person("bob"), &eid(1), noon(2026, 12, 17))
        .unwrap()
        .expectation;
    assert!(for_bob.moves.is_empty());
    assert!(!for_bob.critical_for_me);
}

#[test]
fn should_refuse_a_filing_core_refuses_and_one_nobody_could_answer() {
    let register = team();
    let now = noon(2026, 12, 17);
    let request = |new| FileExpectationRequest {
        key: key("expect-bad-0000"),
        expectation: new,
    };
    // Of oneself, and already past.
    let error = refused(
        register.file_expectation(
            &person("sam"),
            request(new_expectation("sam", day(2026, 12, 1))),
            now,
        ),
        ErrorCode::InvalidInput,
    );
    let fields: Vec<_> = error.problems.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["expectedOf", "due"]);

    // Of someone who cannot sign in.
    let error = refused(
        register.file_expectation(
            &person("sam"),
            request(new_expectation("stranger", day(2027, 1, 15))),
            now,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "stranger is not on the list of people who may sign in, so could never answer."
    );

    // About a decision the register does not hold, and a restricted one.
    let mut about = new_expectation("ana", day(2027, 1, 15));
    about.about = vec![
        About::Decision {
            decision: did("D-9"),
        },
        About::Decision {
            decision: did("L-1"),
        },
    ];
    let error = refused(
        register.file_expectation(&person("sam"), request(about), now),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].message, "There is no decision D-9.");
    assert!(
        error.problems[1]
            .message
            .starts_with("L-1 is a restricted decision")
    );

    // Nothing was stored by any of them.
    assert!(
        register
            .list_expectations(
                &person("sam"),
                ListExpectationsQuery {
                    show: Some(ExpectationFilter::All),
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
fn should_name_a_decision_the_register_holds() {
    let register = team();
    let decision = filed_and_graded(&register, "host", filing());
    let mut about = new_expectation("ana", day(2027, 1, 15));
    about.about = vec![About::Decision {
        decision: decision.decision.id.clone(),
    }];
    let filed = file(&register, &person("sam"), "about", about);
    assert_eq!(filed.expectation.about.len(), 1);
}

#[test]
fn should_address_a_team_expectation_to_its_lead() {
    let register = team();
    let admin = person("sam").with_admin();
    let put = |lead: &str| PutTeamRequest {
        title: "Mobile".to_owned(),
        lead: login(lead),
        members: vec![login("bob")],
    };
    // Only an admin makes a team, and only of people who can sign in.
    refused(
        register.put_team(&person("ana"), &mobile(), put("ana")),
        ErrorCode::NotAllowed,
    );
    let error = refused(
        register.put_team(&admin, &mobile(), put("stranger")),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "lead");
    register.put_team(&admin, &mobile(), put("ana")).unwrap();
    assert_eq!(register.list_teams(&person("bob")).unwrap().teams.len(), 1);

    let mut of_team = new_expectation("ana", day(2027, 1, 15));
    of_team.expected_of = NewParty::Team { team: mobile() };
    let filed = file(&register, &person("sam"), "team", of_team.clone());
    assert_eq!(filed.expectation.expected_of.answers(), &login("ana"));
    assert_eq!(filed.waits_on, Some(login("ana")));

    // A new lead does not take over what was already asked of the old one.
    register.put_team(&admin, &mobile(), put("bob")).unwrap();
    let kept = register
        .read_expectation(&person("sam"), &eid(1), noon(2026, 12, 18))
        .unwrap()
        .expectation;
    assert_eq!(kept.expectation.expected_of.answers(), &login("ana"));
    let listed = register
        .list_expectations(
            &person("sam"),
            ListExpectationsQuery {
                team: Some(mobile()),
                ..Default::default()
            },
            noon(2026, 12, 18),
        )
        .unwrap();
    assert_eq!(listed.items.len(), 1);

    // An unknown team is refused, and a removed one is gone.
    of_team.expected_of = NewParty::Team {
        team: TeamName::parse("core").unwrap(),
    };
    let error = refused(
        register.file_expectation(
            &person("sam"),
            FileExpectationRequest {
                key: key("expect-core-0000"),
                expectation: of_team,
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].message, "There is no team named core.");
    refused(
        register.remove_team(&person("ana"), &mobile()),
        ErrorCode::NotAllowed,
    );
    register.remove_team(&admin, &mobile()).unwrap();
    refused(register.remove_team(&admin, &mobile()), ErrorCode::NotFound);
}

#[test]
fn should_agree_on_a_countered_date_and_refuse_the_wrong_side() {
    let register = team();
    let (sam, ana, bob) = (person("sam"), person("ana"), person("bob"));
    file(
        &register,
        &sam,
        "ios",
        new_expectation("ana", day(2027, 1, 15)),
    );
    let at18 = noon(2026, 12, 18);

    // Not sam's to agree to, and nobody else's at all.
    let agree = || MoveExpectationRequest {
        version: 1,
        movement: Move::Agree,
    };
    let error = refused(
        register.move_expectation(&sam, &eid(1), agree(), at18),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Only ana, whom it is expected of, can do this."
    );
    refused(
        register.move_expectation(&bob, &eid(1), agree(), at18),
        ErrorCode::NotAllowed,
    );

    let countered = go(
        &register,
        &ana,
        &eid(1),
        Move::Counter {
            due: day(2027, 1, 20),
            reason: Some("The signer lands on the 16th.".to_owned()),
        },
        at18,
    );
    assert_eq!(countered.waits_on, Some(login("sam")));
    assert_eq!(countered.expectation.due, day(2027, 1, 15));

    // A move against the version before the counter is refused.
    let error = refused(
        register.move_expectation(
            &sam,
            &eid(1),
            MoveExpectationRequest {
                version: 1,
                movement: Move::Accept,
            },
            at18,
        ),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(2));

    let agreed = go(&register, &sam, &eid(1), Move::Accept, at18);
    assert_eq!(agreed.expectation.state, State::Agreed);
    assert_eq!(agreed.expectation.due, day(2027, 1, 20));
    assert_eq!(agreed.expectation.first_due, day(2027, 1, 15));
    assert_eq!(agreed.standing, Standing::OnTrack);
    assert_eq!(agreed.waits_on, None);

    // Declining an agreed expectation is not a move there is.
    let version = agreed.expectation.version;
    refused(
        register.move_expectation(
            &ana,
            &eid(1),
            MoveExpectationRequest {
                version,
                movement: Move::Decline {
                    reason: "No.".to_owned(),
                },
            },
            at18,
        ),
        ErrorCode::InvalidTransition,
    );
    refused(
        register.read_expectation(&sam, &eid(9), at18),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_trace_a_miss_down_its_sub_expectations() {
    let register = team();
    let (sam, ana, bob) = (person("sam"), person("ana"), person("bob"));
    // Sam expects the feature of ana by the 15th; ana agrees, and expects
    // the signer of bob by the 6th; bob agrees.
    file(
        &register,
        &sam,
        "feature",
        new_expectation("ana", day(2027, 1, 15)),
    );
    go(&register, &ana, &eid(1), Move::Agree, noon(2026, 12, 18));
    let mut signer = new_expectation("bob", day(2027, 1, 6));
    signer.what = "The signer for the new key types is merged.".to_owned();
    signer.parent = Some(eid(1));

    // Only ana, whom the feature is expected of, can hang something under it.
    let error = refused(
        register.file_expectation(
            &sam,
            FileExpectationRequest {
                key: key("expect-signer-sam-0000"),
                expectation: signer.clone(),
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "parent");
    let sub = file(&register, &ana, "signer", signer);
    assert_eq!(sub.expectation.id, eid(2));
    assert_eq!(sub.expectation.parent, Some(eid(1)));
    go(&register, &bob, &eid(2), Move::Agree, noon(2026, 12, 19));

    // On the 8th the signer is late, and the feature is at risk.
    let on_the_8th = noon(2027, 1, 8);
    let top = register
        .read_expectation(&sam, &eid(1), on_the_8th)
        .unwrap()
        .expectation;
    assert_eq!(top.standing, Standing::AtRisk);
    assert_eq!(top.sub_expectations, [eid(2)]);
    let trace = register
        .trace_expectation(&sam, &eid(1), on_the_8th)
        .unwrap();
    assert_eq!(trace.causes, [eid(2)]);
    assert_eq!(trace.steps[1].troubles, [Trouble::Late]);
    assert_eq!(trace.steps[1].days_late, Some(2));

    // Ana says why, and names the signer. A stranger to this chain cannot
    // be named.
    file(
        &register,
        &sam,
        "other",
        new_expectation("bob", day(2027, 2, 1)),
    );
    let explain = |of: u64| Move::Explain {
        note: "The feature cannot merge without the signer.".to_owned(),
        because: Some(Cause::Expectation {
            expectation: eid(of),
        }),
    };
    let version = top.expectation.version;
    let error = refused(
        register.move_expectation(
            &ana,
            &eid(1),
            MoveExpectationRequest {
                version,
                movement: explain(3),
            },
            on_the_8th,
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(
        error.problems[0].message,
        "E-3 is not a sub-expectation of E-1."
    );
    go(&register, &ana, &eid(1), explain(2), on_the_8th);

    // Too early to close it as not met; on the 16th sam does.
    let version = register
        .read_expectation(&sam, &eid(1), on_the_8th)
        .unwrap()
        .expectation
        .expectation
        .version;
    refused(
        register.move_expectation(
            &sam,
            &eid(1),
            MoveExpectationRequest {
                version,
                movement: Move::Miss { note: None },
            },
            on_the_8th,
        ),
        ErrorCode::InvalidTransition,
    );
    let missed = go(
        &register,
        &sam,
        &eid(1),
        Move::Miss { note: None },
        noon(2027, 1, 16),
    );
    assert_eq!(missed.standing, Standing::NotMet);
    assert_eq!(missed.days_late, Some(1));

    let trace = register
        .trace_expectation(&bob, &eid(1), noon(2027, 1, 20))
        .unwrap();
    let path: Vec<_> = trace
        .steps
        .iter()
        .map(|step| (step.expectation.number(), step.standing, step.named))
        .collect();
    assert_eq!(
        path,
        [(1, Standing::NotMet, false), (2, Standing::Late, true)]
    );
    assert_eq!(trace.causes, [eid(2)]);
    assert_eq!(
        trace.steps[0].explanations[0].note,
        "The feature cannot merge without the signer."
    );
    refused(
        register.trace_expectation(&sam, &eid(9), on_the_8th),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_list_by_who_is_involved_and_page_newest_first() {
    let register = team();
    let (sam, ana) = (person("sam"), person("ana"));
    for name in ["one", "two", "three"] {
        file(
            &register,
            &sam,
            name,
            new_expectation("ana", day(2027, 1, 15)),
        );
    }
    file(
        &register,
        &ana,
        "four",
        new_expectation("bob", day(2027, 1, 15)),
    );
    let now = noon(2026, 12, 18);
    go(
        &register,
        &sam,
        &eid(1),
        Move::Withdraw { reason: None },
        now,
    );
    let numbers = |query: ListExpectationsQuery| -> Vec<u64> {
        register
            .list_expectations(&sam, query, now)
            .unwrap()
            .items
            .iter()
            .map(|view| view.expectation.id.number())
            .collect()
    };
    // Open ones by default, newest first.
    assert_eq!(numbers(ListExpectationsQuery::default()), [4, 3, 2]);
    assert_eq!(
        numbers(ListExpectationsQuery {
            show: Some(ExpectationFilter::Closed),
            ..Default::default()
        }),
        [1]
    );
    assert_eq!(
        numbers(ListExpectationsQuery {
            waits_on: Some(login("ana")),
            ..Default::default()
        }),
        [3, 2]
    );
    assert_eq!(
        numbers(ListExpectationsQuery {
            involves: Some(login("bob")),
            ..Default::default()
        }),
        [4]
    );

    let first = register
        .list_expectations(
            &sam,
            ListExpectationsQuery {
                limit: Some(2),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert_eq!(first.items.len(), 2);
    let second = register
        .list_expectations(
            &sam,
            ListExpectationsQuery {
                limit: Some(2),
                cursor: first.next_cursor.clone(),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert_eq!(second.items[0].expectation.id, eid(2));
    assert_eq!(second.next_cursor, None);
    refused(
        register.list_expectations(
            &sam,
            ListExpectationsQuery {
                cursor: Some("nonsense".to_owned()),
                ..Default::default()
            },
            now,
        ),
        ErrorCode::InvalidInput,
    );
}

#[test]
fn should_announce_every_filing_and_move_to_everyone() {
    let register = team();
    let changes = register.subscribe();
    let (sam, ana) = (person("sam"), person("ana"));
    file(
        &register,
        &sam,
        "ios",
        new_expectation("ana", day(2027, 1, 15)),
    );
    go(&register, &ana, &eid(1), Move::Agree, noon(2026, 12, 18));
    let seen: Vec<_> = changes.try_iter().collect();
    assert_eq!(seen.len(), 2);
    for (change, version) in seen.iter().zip([1, 2]) {
        assert!(change.visible_to(&login("bob")));
        match &change.event {
            ChangeEvent::Expectation {
                expectation,
                version: at,
                ..
            } => {
                assert_eq!(expectation, &eid(1));
                assert_eq!(*at, version);
            }
            other => panic!("not an expectation change: {other:?}"),
        }
    }
    // A reader that lost its place gets the same two back from the file.
    let replayed = register.changes_after(0, 100).unwrap();
    assert_eq!(replayed, seen);
    // A refused move announces nothing.
    refused(
        register.move_expectation(
            &sam,
            &eid(1),
            MoveExpectationRequest {
                version: 2,
                movement: Move::Agree,
            },
            noon(2026, 12, 18),
        ),
        ErrorCode::NotAllowed,
    );
    assert_eq!(changes.try_iter().count(), 0);
}

#[test]
fn should_keep_expectations_out_of_a_restricted_local_register() {
    let register = local();
    let sam = person("sam");
    let now = noon(2026, 12, 17);
    let error = refused(
        register.file_expectation(
            &sam,
            FileExpectationRequest {
                key: key("expect-local-0000"),
                expectation: new_expectation("ana", day(2027, 1, 15)),
            },
            now,
        ),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "Expectations live in the team's register, not on one computer."
    );
    refused(
        register.list_expectations(&sam, Default::default(), now),
        ErrorCode::NotAllowed,
    );
    refused(register.list_teams(&sam), ErrorCode::NotAllowed);
}

#[test]
fn should_carry_expectations_and_teams_in_the_export() {
    let register = team();
    let admin = person("sam").with_admin();
    register
        .put_team(
            &admin,
            &mobile(),
            PutTeamRequest {
                title: "Mobile".to_owned(),
                lead: login("ana"),
                members: Vec::new(),
            },
        )
        .unwrap();
    file(
        &register,
        &admin,
        "ios",
        new_expectation("ana", day(2027, 1, 15)),
    );
    let export = register.operator_export(noon(2026, 12, 18)).unwrap();
    assert_eq!(export.expectations.len(), 1);
    assert_eq!(export.expectations[0].id, eid(1));
    assert_eq!(export.teams[0].name, mobile());
}
