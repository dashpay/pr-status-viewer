//! Slack nudges: a person's own settings, and how the register hands
//! nudges to the service and notes how each try ended, so that none is
//! ever sent twice.

use chrono::{DateTime, TimeZone, Utc};
use decisions_core::api::{
    ErrorCode, FileExpectationRequest, FileQuestionRequest, PutNudgeSettingsRequest,
};
use decisions_core::expectation::NewExpectation;
use decisions_core::ids::SlackUserId;
use decisions_core::nudge::{
    Detail, NudgeChange, NudgeKind, NudgeState, Outcome, PlanOptions, Planned, QuietHours, UtcOnly,
};
use pretty_assertions::assert_eq;

use super::expectations::new_expectation;
use super::questions::new_question;
use super::refused;
use crate::Register;
use crate::testing::*;

/// That time in UTC. December 2026: the 16th is a Wednesday.
fn utc(day: u32, hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
}

fn member(text: &str) -> SlackUserId {
    SlackUserId::parse(text).unwrap()
}

fn turn_on(register: &Register, who: &str, slack: &str, version: u64, now: DateTime<Utc>) {
    register
        .put_nudge_settings(
            &person(who),
            PutNudgeSettingsRequest {
                expected_version: version,
                change: NudgeChange {
                    slack_user: Some(member(slack)),
                    on: true,
                    time_zone: "UTC".to_owned(),
                    quiet: QuietHours::default(),
                },
            },
            now,
        )
        .unwrap();
}

fn claim(register: &Register, now: DateTime<Utc>) -> Vec<Planned> {
    register
        .claim_nudges(
            &PlanOptions {
                detail: Detail::Full,
                origin: Some("https://decisions.example.org"),
                zones: &UtcOnly,
                max: 20,
            },
            now,
        )
        .unwrap()
}

fn expect(register: &Register, by: &str, new: NewExpectation, name: &str, now: DateTime<Utc>) {
    register
        .file_expectation(
            &person(by),
            FileExpectationRequest {
                key: key(&format!("expect-{name}-0000")),
                expectation: new,
                thread: None,
            },
            now,
        )
        .unwrap();
}

#[test]
fn should_start_from_the_defaults_and_keep_what_a_person_sets() {
    let register = team();
    let view = register.read_nudge_settings(&person("bob")).unwrap();
    assert_eq!(view.settings.login, login("bob"));
    assert_eq!(view.settings.slack_user, None);
    assert!(!view.settings.on);
    assert_eq!(view.settings.time_zone, "UTC");
    assert_eq!(view.settings.version, 0);
    assert!(!view.delivery);
    assert!(view.recent.is_empty());

    register.set_nudge_delivery(true);
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let view = register.read_nudge_settings(&mac("bob")).unwrap();
    assert!(view.delivery);
    assert_eq!(view.settings.slack_user, Some(member("U0BOB")));
    assert_eq!(view.settings.since, Some(utc(16, 9)));
    assert_eq!(view.settings.version, 1);
    // Another person's settings are not touched.
    assert_eq!(
        register
            .read_nudge_settings(&person("ana"))
            .unwrap()
            .settings
            .version,
        0
    );
}

#[test]
fn should_refuse_a_stale_or_unusable_change() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let stale = PutNudgeSettingsRequest {
        expected_version: 0,
        change: NudgeChange {
            slack_user: None,
            on: false,
            time_zone: "UTC".to_owned(),
            quiet: QuietHours::default(),
        },
    };
    let error = refused(
        register.put_nudge_settings(&person("bob"), stale.clone(), utc(16, 10)),
        ErrorCode::VersionConflict,
    );
    assert_eq!(error.current_version, Some(1));
    let unusable = PutNudgeSettingsRequest {
        expected_version: 1,
        change: NudgeChange {
            on: true,
            ..stale.change
        },
    };
    let error = refused(
        register.put_nudge_settings(&person("bob"), unusable, utc(16, 10)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "slackUser");
}

#[test]
fn should_keep_each_nudge_as_sending_before_the_service_sends_it() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let welcome = claim(&register, utc(16, 10));
    assert_eq!(welcome.len(), 1);
    assert_eq!(welcome[0].record.kind, NudgeKind::Welcome);
    assert_eq!(welcome[0].slack_user, member("U0BOB"));
    // Kept before it is sent: a second pass, or a restart, never sends it
    // again, whatever came of the first.
    assert_eq!(claim(&register, utc(16, 10)), vec![]);
    let recent = register.read_nudge_settings(&person("bob")).unwrap().recent;
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].state, NudgeState::Sending);

    register
        .finish_nudge(&welcome[0].record.key, &Outcome::Sent, utc(16, 10))
        .unwrap();
    let recent = register.read_nudge_settings(&person("bob")).unwrap().recent;
    assert_eq!(recent[0].state, NudgeState::Sent);

    expect(
        &register,
        "ana",
        new_expectation("bob", chrono::NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()),
        "e1",
        utc(16, 11),
    );
    register
        .file_question(
            &person("sam"),
            FileQuestionRequest {
                key: key("ask-q1-0000"),
                question: new_question("bob"),
            },
            utc(16, 11),
        )
        .unwrap();
    let both = claim(&register, utc(16, 12));
    let about: Vec<&str> = both
        .iter()
        .map(|nudge| nudge.record.about.as_ref().unwrap().id())
        .collect();
    assert_eq!(about, vec!["E-1", "Q-1"]);
    assert!(
        both[0].text.contains("ana expects this of you"),
        "{}",
        both[0].text
    );
    assert!(
        both[1].text.contains("sam asks you a question"),
        "{}",
        both[1].text
    );
}

#[test]
fn should_give_a_released_nudge_back_and_never_retry_one_that_may_have_gone() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let welcome = claim(&register, utc(16, 10)).remove(0);
    register
        .finish_nudge(&welcome.record.key, &Outcome::Released, utc(16, 10))
        .unwrap();
    assert!(
        register
            .read_nudge_settings(&person("bob"))
            .unwrap()
            .recent
            .is_empty()
    );
    let again = claim(&register, utc(16, 11)).remove(0);
    assert_eq!(again.record.key, welcome.record.key);
    assert_eq!(again.record.attempts, 1);
    register
        .finish_nudge(
            &again.record.key,
            &Outcome::Unknown {
                reason: "Slack gave no answer in time.".to_owned(),
            },
            utc(16, 11),
        )
        .unwrap();
    assert_eq!(claim(&register, utc(16, 14)), vec![]);
    refused(
        register.finish_nudge("welcome:nobody:x", &Outcome::Sent, utc(16, 14)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_never_welcome_twice_however_long_ago_the_welcome_was() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let welcome = claim(&register, utc(16, 10)).remove(0);
    register
        .finish_nudge(&welcome.record.key, &Outcome::Sent, utc(16, 10))
        .unwrap();
    // Weeks later the welcome is far older than what a pass reads by its
    // time, and still counts as done with.
    let later = Utc.with_ymd_and_hms(2027, 1, 20, 10, 0, 0).unwrap();
    assert_eq!(claim(&register, later), vec![]);
}

#[test]
fn should_keep_a_retrys_earlier_tries_when_it_is_given_back() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let first = claim(&register, utc(16, 10)).remove(0);
    let refused_by_slack = Outcome::Failed {
        reason: "Slack refused it (msg_too_long).".to_owned(),
    };
    register
        .finish_nudge(&first.record.key, &refused_by_slack, utc(16, 10))
        .unwrap();
    let retry = claim(&register, utc(16, 11)).remove(0);
    assert_eq!(retry.record.attempts, 2);
    register
        .finish_nudge(&retry.record.key, &Outcome::Released, utc(16, 11))
        .unwrap();
    let recent = register.read_nudge_settings(&person("bob")).unwrap().recent;
    assert_eq!(
        (recent[0].state, recent[0].attempts),
        (NudgeState::Failed, 1)
    );
    // It waits the usual time again, then is the second try once more.
    let minutes = |m: i64| utc(16, 11) + chrono::TimeDelta::minutes(m);
    assert_eq!(claim(&register, minutes(5)), vec![]);
    assert_eq!(claim(&register, minutes(10)).remove(0).record.attempts, 2);
}

#[test]
fn should_settle_what_was_being_sent_when_the_service_stopped() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    turn_on(&register, "ana", "U0ANA", 0, utc(16, 9));
    let claimed = claim(&register, utc(16, 10));
    assert_eq!(claimed.len(), 2);
    register
        .finish_nudge(&claimed[0].record.key, &Outcome::Sent, utc(16, 10))
        .unwrap();
    // The service stops before it hears how the second ended.
    assert_eq!(register.settle_interrupted_nudges(utc(16, 11)).unwrap(), 1);
    assert_eq!(register.settle_interrupted_nudges(utc(16, 11)).unwrap(), 0);
    let who = claimed[1].record.to.as_str().to_owned();
    let recent = register.read_nudge_settings(&person(&who)).unwrap().recent;
    assert_eq!(recent[0].state, NudgeState::Unknown);
    assert_eq!(claim(&register, utc(16, 12)), vec![]);
}

#[test]
fn should_refuse_a_time_zone_the_service_does_not_know() {
    struct OnlyBerlin;
    impl decisions_core::nudge::Zones for OnlyBerlin {
        fn offset(&self, zone: &str, _: DateTime<Utc>) -> Option<chrono::FixedOffset> {
            (zone == "Europe/Berlin")
                .then(|| chrono::FixedOffset::east_opt(3600))
                .flatten()
        }
    }
    let register = team();
    let change = |zone: &str| PutNudgeSettingsRequest {
        expected_version: 0,
        change: NudgeChange {
            slack_user: Some(member("U0BOB")),
            on: true,
            time_zone: zone.to_owned(),
            quiet: QuietHours::default(),
        },
    };
    // Before the service says which zones there are, a name is taken.
    register
        .put_nudge_settings(&person("ana"), change("Mars/Olympus"), utc(16, 9))
        .unwrap();
    register.set_time_zones(std::sync::Arc::new(OnlyBerlin));
    let error = refused(
        register.put_nudge_settings(&person("bob"), change("europe/berlin"), utc(16, 9)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "timeZone");
    register
        .put_nudge_settings(&person("bob"), change("Europe/Berlin"), utc(16, 9))
        .unwrap();
}

#[test]
fn should_show_why_slack_cannot_reach_someone_until_it_can() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    let welcome = claim(&register, utc(16, 10)).remove(0);
    register
        .finish_nudge(
            &welcome.record.key,
            &Outcome::Unreachable {
                reason: "user_not_found".to_owned(),
            },
            utc(16, 10),
        )
        .unwrap();
    let view = register.read_nudge_settings(&person("bob")).unwrap();
    assert_eq!(view.recent[0].state, NudgeState::Unreachable);
    let problem = view.settings.problem.expect("a problem is shown");
    assert!(problem.contains("U0BOB"), "{problem}");
    assert!(problem.contains("user_not_found"), "{problem}");
    // A machine's observation does not raise the version.
    assert_eq!(view.settings.version, 1);

    // Linking the right account clears it, and welcomes that one.
    turn_on(&register, "bob", "U0BOB2", 1, utc(16, 11));
    let view = register.read_nudge_settings(&person("bob")).unwrap();
    assert_eq!(view.settings.problem, None);
    let welcome = claim(&register, utc(16, 12));
    assert_eq!(welcome.len(), 1);
    assert_eq!(welcome[0].slack_user, member("U0BOB2"));
}

#[test]
fn should_forget_the_slack_account_of_someone_taken_off_the_list() {
    let register = team();
    turn_on(&register, "bob", "U0BOB", 0, utc(16, 9));
    register
        .remove_person(&person("sam").with_admin(), &login("bob"), utc(16, 9))
        .unwrap();
    assert_eq!(claim(&register, utc(16, 10)), vec![]);
    assert!(register.operator_nudge_settings().unwrap().is_empty());
}

#[test]
fn should_let_the_operator_link_and_unlink_only_people_on_the_list() {
    let register = team();
    let linked = register
        .operator_link_slack(&login("ana"), member("U0ANA"), utc(16, 9))
        .unwrap();
    assert!(linked.on);
    assert_eq!(linked.since, Some(utc(16, 9)));
    assert_eq!(claim(&register, utc(16, 10)).len(), 1);
    refused(
        register.operator_link_slack(&login("zoe"), member("U0ZOE"), utc(16, 9)),
        ErrorCode::NotFound,
    );
    let unlinked = register
        .operator_unlink_slack(&login("ana"), utc(16, 11))
        .unwrap();
    assert_eq!(unlinked.slack_user, None);
    assert!(!unlinked.on);
    let all = register.operator_nudge_settings().unwrap();
    assert_eq!(all.len(), 1);
    // The export holds the settings and the nudges, and no message text.
    let export = register.operator_export(utc(16, 12)).unwrap();
    assert_eq!(export.nudge_settings.len(), 1);
    assert_eq!(export.nudges.len(), 1);
    assert_eq!(export.nudges[0].kind, NudgeKind::Welcome);
}

#[test]
fn should_refuse_every_nudge_call_on_a_restricted_local_register() {
    let register = local();
    refused(
        register.read_nudge_settings(&mac("sam")),
        ErrorCode::NotAllowed,
    );
    refused(
        register.put_nudge_settings(
            &mac("sam"),
            PutNudgeSettingsRequest {
                expected_version: 0,
                change: NudgeChange {
                    slack_user: Some(member("U0SAM")),
                    on: true,
                    time_zone: "UTC".to_owned(),
                    quiet: QuietHours::default(),
                },
            },
            utc(16, 9),
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.claim_nudges(
            &PlanOptions {
                detail: Detail::Full,
                origin: None,
                zones: &UtcOnly,
                max: 20,
            },
            utc(16, 10),
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.operator_link_slack(&login("sam"), member("U0SAM"), utc(16, 9)),
        ErrorCode::NotAllowed,
    );
}
