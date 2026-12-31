//! Deciding with colleagues, through the register: who sees it, what is
//! kept and said of it, and that no other call gets around it. The rules
//! themselves are tested in core.
//!
//! `sam` decides and is the CTO. `sam`, `bob`, `eve` and `max` may agree to
//! an override. `ana` files, `joe` is on the list and nothing more.

use decisions_core::action::{ActionKind, ActionState};
use decisions_core::api::*;
use decisions_core::decision::Visibility;
use decisions_core::edit::FieldChange;
use decisions_core::event::EventKind;
use decisions_core::ids::DecisionId;
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::outcome::Answer;
use decisions_core::status::{DeferUntil, StatusKind};
use decisions_core::together::{TogetherState, TogetherStep};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::{
    at, did, file, filing, grade, local, local_filing, login, mac, option, option_id, person, repo,
    team, thread,
};
use crate::{Caller, Marks, Register};

fn register() -> Register {
    let register = team();
    for (name, overrides, cto) in [
        ("sam", true, true),
        ("bob", true, false),
        ("eve", true, false),
        ("max", true, false),
        ("joe", false, false),
    ] {
        register
            .operator_add_person(
                &login(name),
                false,
                Marks {
                    dcg: None,
                    overrides: Some(overrides),
                    cto: Some(cto),
                },
                at(-50),
            )
            .unwrap();
    }
    register
}

fn read(register: &Register, who: &str, id: &DecisionId) -> DecisionView {
    register
        .read_decision(&person(who), id, at(40))
        .unwrap()
        .decision
}

fn try_step(
    register: &Register,
    who: &Caller,
    id: &DecisionId,
    step: TogetherStep,
    minute: i64,
) -> Result<DecideTogetherResponse, ApiError> {
    let expected_version = register
        .read_decision(who, id, at(minute))?
        .decision
        .decision
        .version;
    register.decide_together(
        who,
        id,
        DecideTogetherRequest {
            expected_version,
            step,
        },
        at(minute),
    )
}

fn step(register: &Register, who: &str, id: &DecisionId, step: TogetherStep, minute: i64) {
    try_step(register, &person(who), id, step, minute).unwrap();
}

fn involve(who: &str) -> TogetherStep {
    TogetherStep::Involve { login: login(who) }
}

fn choose(option: &str) -> TogetherStep {
    TogetherStep::Choose {
        answer: Answer::option(option_id(option)),
        note: None,
    }
}

fn ask(option: &str) -> TogetherStep {
    TogetherStep::AskOverride {
        option: option_id(option),
        reason: "It holds up the release.".to_owned(),
    }
}

const AGREE: TogetherStep = TogetherStep::AnswerOverride {
    agrees: true,
    note: None,
};
const FINAL: TogetherStep = TogetherStep::MakeFinal { note: None };

/// `D-1`, which `ana` filed for `sam`. It blocks a pull request and a
/// thread. `sam` involved `joe`: `sam` chose A and `joe` B.
fn deadlock(register: &Register, visibility: Visibility) -> DecisionId {
    let mut new = filing();
    new.visibility = visibility;
    new.links = vec![
        NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 9)),
        NewLink::blocks(LinkTarget::Thread {
            thread: thread("t-waiting"),
        }),
    ];
    let id = file(register, &mac("ana"), "one", new, 0).decision.id;
    step(register, "sam", &id, involve("joe"), 1);
    step(register, "sam", &id, choose("A"), 2);
    step(register, "joe", &id, choose("B"), 3);
    id
}

fn waits_on(register: &Register, who: &str) -> Vec<String> {
    register
        .list_decisions(
            &person(who),
            ListDecisionsQuery {
                waits_on: Some(login(who)),
                ..ListDecisionsQuery::default()
            },
            at(40),
        )
        .unwrap()
        .items
        .iter()
        .map(|view| view.decision.id.to_string())
        .collect()
}

fn history(register: &Register, who: &str, id: &DecisionId) -> Vec<String> {
    register
        .list_events(
            &person(who),
            ListEventsQuery {
                decision: Some(id.clone()),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items
        .iter()
        .map(|entry| entry.event.summary.clone())
        .collect()
}

#[test]
fn should_make_final_what_everyone_chose_and_plan_it_once() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    assert!(
        register
            .list_decision_actions(&person("sam"), &id, Empty {}, at(4))
            .unwrap()
            .actions
            .is_empty(),
        "a choice runs nothing"
    );
    step(&register, "sam", &id, choose("B"), 4);
    let view = read(&register, "joe", &id);
    let together = view.together.unwrap();
    assert_eq!(together.state, TogetherState::Agreed);
    assert_eq!(together.final_answer, Some(Answer::option(option_id("B"))));

    let answer = try_step(&register, &person("joe"), &id, FINAL, 5).unwrap();
    assert_eq!(answer.decision.decision.status.kind(), StatusKind::Decided);
    assert_eq!(answer.decision.together, None, "nothing is left to choose");
    assert_eq!(answer.actions.len(), 2);
    assert!(answer.summary.unwrap().starts_with("Choosing B"));
    let told = answer
        .actions
        .iter()
        .find_map(|action| match &action.kind {
            ActionKind::MessageThread { text, .. } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        told.starts_with("Decision D-1 has been answered by sam and joe together."),
        "{told}"
    );
    assert_eq!(
        history(&register, "sam", &id)[0],
        "Made the final decision: option B, \"Option B\". Decided by sam and joe together."
    );
}

#[test]
fn should_refuse_what_an_older_app_sends_for_an_answer() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let error = refused(
        register.record_outcome(
            &person("sam"),
            &id,
            RecordOutcomeRequest {
                expected_version: read(&register, "sam", &id).decision.version,
                answer: Answer::option(option_id("A")),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
            at(4),
        ),
        ErrorCode::InvalidTransition,
    );
    assert!(
        error
            .message
            .starts_with("This is decided together with joe"),
        "{}",
        error.message
    );
    assert!(error.message.ends_with("update it."), "{}", error.message);
}

#[test]
fn should_override_the_cto_with_a_grading_and_three_people() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let blocked = read(&register, "joe", &id).together.unwrap();
    assert_eq!(blocked.state, TogetherState::Deadlock);
    assert!(
        blocked
            .override_blocked
            .unwrap()
            .contains("needs a grading")
    );
    refused(
        try_step(&register, &person("joe"), &id, ask("B"), 5),
        ErrorCode::InvalidTransition,
    );
    grade(&register, &mac("joe"), &id, 10);
    assert_eq!(
        read(&register, "joe", &id).together.unwrap().can_override,
        Some(option_id("B"))
    );

    step(&register, "joe", &id, ask("B"), 11);
    assert_eq!(waits_on(&register, "bob"), ["D-1"]);
    assert_eq!(waits_on(&register, "sam"), Vec::<String>::new());
    refused(
        try_step(&register, &person("sam"), &id, AGREE, 12),
        ErrorCode::NotAllowed,
    );
    for who in ["bob", "eve"] {
        step(&register, who, &id, AGREE, 12);
        assert_eq!(waits_on(&register, who), Vec::<String>::new());
        refused(
            try_step(&register, &person("joe"), &id, FINAL, 12),
            ErrorCode::InvalidTransition,
        );
    }
    step(&register, "max", &id, AGREE, 13);
    let answer = try_step(&register, &person("joe"), &id, FINAL, 14).unwrap();

    // Sam does not hold it back by not confirming, and nobody comments on
    // GitHub in sam's name but sam.
    let confirmed = register
        .confirm_plan(
            &person("joe"),
            &id,
            ConfirmPlanRequest {
                expected_version: answer.decision.decision.version,
            },
            at(15),
        )
        .unwrap()
        .actions;
    for action in confirmed {
        assert_eq!(action.state, ActionState::Planned);
        let runs = match action.kind {
            ActionKind::Comment { .. } => "joe",
            _ => "ana",
        };
        assert_eq!(action.run_by, login(runs));
    }
    assert!(
        history(&register, "sam", &id)
            .iter()
            .any(|line| line.ends_with("Decided by joe, over sam's choice."))
    );
}

#[test]
fn should_let_only_the_people_who_decide_confirm() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    step(&register, "sam", &id, choose("B"), 4);
    let answer = try_step(&register, &person("sam"), &id, FINAL, 5).unwrap();
    let request = ConfirmPlanRequest {
        expected_version: answer.decision.decision.version,
    };
    refused(
        register.confirm_plan(&person("bob"), &id, request, at(6)),
        ErrorCode::NotTheDecider,
    );
    let confirmed = register
        .confirm_plan(&person("sam"), &id, request, at(6))
        .unwrap();
    assert!(
        confirmed
            .actions
            .iter()
            .any(|action| matches!(action.kind, ActionKind::Comment { .. })
                && action.run_by == login("sam"))
    );
}

#[test]
fn should_drop_an_override_in_the_open_when_someone_changes_what_it_rests_on() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    grade(&register, &mac("joe"), &id, 10);
    step(&register, "joe", &id, ask("B"), 11);
    step(&register, "bob", &id, AGREE, 12);
    register
        .add_option(
            &person("sam"),
            &id,
            AddOptionRequest {
                expected_version: read(&register, "sam", &id).decision.version,
                option: option("C"),
            },
            at(13),
        )
        .unwrap();
    let view = read(&register, "joe", &id);
    assert_eq!(view.decision.together.unwrap().override_asked, None);
    assert_eq!(view.together.unwrap().state, TogetherState::Deadlock);
    let page = register
        .list_events(
            &person("joe"),
            ListEventsQuery {
                decision: Some(id.clone()),
                ..ListEventsQuery::default()
            },
        )
        .unwrap()
        .items;
    let dropped = page
        .iter()
        .find(|entry| entry.event.summary.contains("no longer holds"))
        .unwrap();
    assert_eq!(dropped.event.who.login, login("sam"), "it says who did it");
    assert_eq!(dropped.event.kind, EventKind::Updated);
}

#[test]
fn should_not_take_a_grading_that_was_running_while_a_text_changed() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let grader = mac("joe");
    register
        .request_regrade(&grader, &id, RegradeRequest::default(), at(5))
        .unwrap();
    let mut reworded = option("A");
    reworded.what_it_means = "Something better.".to_owned();
    register
        .edit_option(
            &person("sam"),
            &id,
            &option_id("A"),
            EditOptionRequest {
                expected_version: read(&register, "sam", &id).decision.version,
                option: reworded,
            },
            at(6),
        )
        .unwrap();
    // The job waited since before the change, so it may have read either.
    grade(&register, &grader, &id, 7);
    let error = refused(
        try_step(&register, &grader, &id, ask("B"), 8),
        ErrorCode::InvalidTransition,
    );
    assert!(error.message.contains("out of date"), "{}", error.message);
    grade(&register, &grader, &id, 9);
    step(&register, "joe", &id, ask("B"), 10);
}

#[test]
fn should_leave_the_decider_no_quiet_way_out() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let sam = person("sam");
    let version = read(&register, "sam", &id).decision.version;
    refused(
        register.update_decision(
            &sam,
            &id,
            UpdateDecisionRequest {
                expected_version: version,
                changes: vec![FieldChange::Decider(login("bob"))],
            },
            at(5),
        ),
        ErrorCode::InvalidTransition,
    );
    let no_reason = refused(
        register.withdraw(
            &sam,
            &id,
            WithdrawRequest {
                expected_version: version,
                reason: None,
                thread: None,
            },
            at(5),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(no_reason.problems[0].field, "reason");
    refused(
        register.mark_not_a_decision(
            &sam,
            &id,
            NotADecisionRequest {
                expected_version: version,
                reason: Some(" ".to_owned()),
                thread: None,
            },
            at(5),
        ),
        ErrorCode::InvalidInput,
    );
    let other = file(&register, &mac("ana"), "two", filing(), 5).decision.id;
    refused(
        register.replace(
            &sam,
            &id,
            ReplaceRequest {
                expected_version: version,
                by: other,
                reason: None,
                thread: None,
            },
            at(5),
        ),
        ErrorCode::InvalidInput,
    );
    // Put aside, joe brings it back.
    register
        .defer(
            &sam,
            &id,
            DeferRequest {
                expected_version: version,
                until: DeferUntil::Event {
                    name: "never".to_owned(),
                },
            },
            at(6),
        )
        .unwrap();
    let resumed = register
        .resume(
            &person("joe"),
            &id,
            ResumeRequest {
                expected_version: version + 1,
            },
            at(7),
        )
        .unwrap()
        .decision;
    assert_eq!(resumed.together.unwrap().state, TogetherState::Deadlock);
    // With a reason it closes, and everyone can read why.
    register
        .withdraw(
            &sam,
            &id,
            WithdrawRequest {
                expected_version: version + 2,
                reason: Some("The release was cancelled.".to_owned()),
                thread: None,
            },
            at(8),
        )
        .unwrap();
    assert_eq!(
        history(&register, "joe", &id)[0],
        "Withdrew the decision. The release was cancelled."
    );
}

#[test]
fn should_show_a_restricted_decision_to_a_colleague_while_they_are_in_it() {
    let register = register();
    let mut new = filing();
    new.visibility = Visibility::Restricted;
    let id = file(&register, &mac("ana"), "one", new, 0).decision.id;
    let joe = person("joe");
    let sees = |minute: i64| {
        let found = register.read_decision(&joe, &id, at(minute)).is_ok();
        let log = register
            .list_events(&joe, ListEventsQuery::default())
            .unwrap()
            .items
            .len();
        let told = register
            .changes_after(0, 100)
            .unwrap()
            .iter()
            .filter(|change| change.only_for.is_none() && change.visible_to_caller(&joe))
            .count();
        assert_eq!(log > 0, found, "the log");
        assert_eq!(told > 0, found, "the change stream");
        found
    };
    assert!(!sees(1));
    refused(
        register.decide_together(
            &joe,
            &id,
            DecideTogetherRequest {
                expected_version: 1,
                step: choose("A"),
            },
            at(1),
        ),
        ErrorCode::NotFound,
    );
    let live = register.subscribe();
    step(&register, "sam", &id, involve("joe"), 2);
    assert!(live.try_iter().any(|change| change.visible_to_caller(&joe)));
    assert!(sees(3));
    assert_eq!(waits_on(&register, "joe"), ["S-1"]);
    assert_eq!(
        register
            .read_feed(&joe, ReadFeedQuery::default(), at(3))
            .unwrap()
            .items
            .len(),
        0
    );

    step(
        &register,
        "sam",
        &id,
        TogetherStep::Remove {
            login: login("joe"),
        },
        4,
    );
    let last: Vec<_> = live
        .try_iter()
        .filter(|change| change.visible_to_caller(&joe))
        .collect();
    assert_eq!(last.len(), 1, "told once, that it is gone");
    assert!(!last[0].visible_to_caller(&person("eve")));
    assert!(!sees(5));
}

#[test]
fn should_say_in_the_feed_who_else_it_waits_on() {
    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let item = |minute: i64| {
        register
            .read_feed(&person("ana"), ReadFeedQuery::default(), at(minute))
            .unwrap()
            .items
            .remove(0)
    };
    assert_eq!(item(4).waits_on, Some(login("sam")));
    assert_eq!(item(4).also_waits_on, [login("joe")]);
    grade(&register, &mac("joe"), &id, 10);
    step(&register, "joe", &id, ask("B"), 11);
    assert_eq!(item(12).waits_on, Some(login("bob")));
    assert_eq!(item(12).also_waits_on, [login("eve"), login("max")]);
}

#[test]
fn should_keep_local_decisions_and_agents_out_of_it() {
    let alone = local();
    let id = file(&alone, &mac("sam"), "one", local_filing(), 0)
        .decision
        .id;
    let error = refused(
        try_step(&alone, &mac("sam"), &id, involve("ana"), 1),
        ErrorCode::InvalidTransition,
    );
    assert!(
        error.message.starts_with("A local decision"),
        "{}",
        error.message
    );

    let register = register();
    let id = deadlock(&register, Visibility::Team);
    let agent = mac("joe").with_kind(DeviceKind::Agent);
    for one in [involve("bob"), choose("A"), ask("B"), AGREE, FINAL] {
        refused(
            try_step(&register, &agent, &id, one, 5),
            ErrorCode::NotAllowed,
        );
    }
    let sams = mac("sam").with_kind(DeviceKind::Agent);
    let error = refused(
        register.withdraw(
            &sams,
            &id,
            WithdrawRequest {
                expected_version: read(&register, "sam", &id).decision.version,
                reason: Some("Asked to.".to_owned()),
                thread: None,
            },
            at(5),
        ),
        ErrorCode::NotAllowed,
    );
    assert!(
        error.message.contains("an agent cannot close it"),
        "{}",
        error.message
    );
}

#[test]
fn should_let_only_an_admin_say_who_overrides_and_who_the_cto_is() {
    let register = register();
    let set = |who: &Caller, overrides, cto| {
        register.add_person(
            who,
            AddPersonRequest {
                login: login("joe"),
                dcg: None,
                overrides,
                cto,
            },
            at(1),
        )
    };
    refused(set(&person("joe"), Some(true), None), ErrorCode::NotAllowed);
    let admin = person("sam").with_admin();
    assert!(set(&admin, Some(true), None).unwrap().person.overrides);
    let kept = set(&admin, None, Some(true)).unwrap().person;
    assert!(kept.overrides && kept.cto, "what is not given stays");
    let listed = register.list_people(&admin).unwrap().people;
    assert!(listed.contains(&kept));
    assert!(
        !set(&admin, Some(false), Some(false))
            .unwrap()
            .person
            .overrides
    );
}

#[test]
fn should_find_what_is_not_there_missing() {
    let register = register();
    refused(
        register.decide_together(
            &person("sam"),
            &did("D-9"),
            DecideTogetherRequest {
                expected_version: 1,
                step: FINAL,
            },
            at(1),
        ),
        ErrorCode::NotFound,
    );
}
