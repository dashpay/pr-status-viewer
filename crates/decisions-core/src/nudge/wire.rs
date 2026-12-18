//! Pins the JSON of a person's nudge settings as the register answers
//! with them: the settings, whether the service sends nudges, and what it
//! last set out to send. A change to a field's name, order or form fails
//! here first. The fixture is also the example to write a screen against.
//!
//! The example is made through the rules: the settings are changed and
//! the nudges planned and finished as the service would.

use pretty_assertions::assert_eq;

use super::plan::{PlanOptions, UtcOnly};
use super::testing::{slack, utc};
use super::{Detail, NudgeChange, NudgeSettings, Outcome, QuietHours, World, plan};
use crate::api::NudgeSettingsView;
use crate::expectation::testing::{day, expectation};
use crate::question::testing::question;
use crate::testing::login;

const NUDGES_JSON: &str = include_str!("../../tests/fixtures/nudge-settings.json");

/// Bruno links their Slack account in Berlin, with quiet hours from 20:00 to
/// 08:00 and at weekends. The welcome goes out. An expectation lands on
/// them and goes out too, and so does a question, but Slack gives no clear
/// answer for that one.
fn example() -> NudgeSettingsView {
    let mut settings = NudgeSettings::new(login("bruno"));
    settings
        .apply(
            NudgeChange {
                slack_user: Some(slack("U012AB3CD")),
                on: true,
                time_zone: "Europe/Berlin".to_owned(),
                quiet: QuietHours {
                    from: 20,
                    to: 8,
                    weekends: true,
                },
            },
            0,
            utc(2026, 12, 16, 9, 0),
        )
        .unwrap();
    let people = [login("ana"), login("bruno")];
    let expectations = [expectation(7, "ana", "bruno", day(2027, 1, 15))];
    let questions = [question(3, "ana", "bruno")];
    let mut records = Vec::new();
    for (at, outcome) in [
        (utc(2026, 12, 16, 10, 0), Outcome::Sent),
        (utc(2026, 12, 17, 13, 0), Outcome::Sent),
        (
            utc(2026, 12, 17, 13, 0),
            Outcome::Unknown {
                reason: "Slack gave no answer in time.".to_owned(),
            },
        ),
    ] {
        let mut planned = plan(
            &World {
                settings: std::slice::from_ref(&settings),
                people: &people,
                expectations: &expectations,
                questions: &questions,
                records: &records,
            },
            &PlanOptions {
                detail: Detail::Full,
                origin: None,
                zones: &UtcOnly,
                max: 1,
            },
            at,
        )
        .remove(0)
        .record;
        planned.finish(&outcome, at + chrono::TimeDelta::seconds(1));
        records.push(planned);
    }
    records.reverse();
    NudgeSettingsView {
        settings,
        delivery: true,
        recent: records,
    }
}

fn pretty(view: &NudgeSettingsView) -> String {
    let mut text = serde_json::to_string_pretty(view).unwrap();
    text.push('\n');
    text
}

#[test]
fn should_write_nudge_settings_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), NUDGES_JSON);
}

#[test]
fn should_read_the_nudge_settings_fixture_back_unchanged() {
    let read: NudgeSettingsView = serde_json::from_str(NUDGES_JSON).unwrap();
    assert_eq!(read, example());
}

#[test]
fn should_write_kinds_and_states_by_name_and_times_in_utc() {
    let json: serde_json::Value = serde_json::from_str(NUDGES_JSON).unwrap();
    assert_eq!(json["settings"]["slackUser"], "U012AB3CD");
    assert_eq!(json["settings"]["timeZone"], "Europe/Berlin");
    assert_eq!(json["settings"]["quiet"]["from"], 20);
    assert_eq!(json["settings"]["since"], "2026-12-16T09:00:00Z");
    assert_eq!(json["settings"]["version"], 1);
    assert_eq!(json["delivery"], true);
    assert_eq!(json["recent"][0]["kind"], "arrived");
    assert_eq!(json["recent"][0]["about"]["kind"], "question");
    assert_eq!(json["recent"][0]["about"]["question"], "Q-3");
    assert_eq!(json["recent"][0]["state"], "unknown");
    assert_eq!(json["recent"][1]["about"]["expectation"], "E-7");
    assert_eq!(json["recent"][1]["state"], "sent");
    assert_eq!(json["recent"][2]["kind"], "welcome");
    assert_eq!(json["recent"][2]["about"], serde_json::Value::Null);
}
