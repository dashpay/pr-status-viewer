//! Slack nudges through the service: a person's own settings over HTTP,
//! and the sender's passes against a fake Slack. Nothing here talks to
//! Slack: every message goes to the fake, which keeps it.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use common::*;
use decisions_core::api::{
    ErrorCode, FileExpectationRequest, NudgeSettingsView, PutNudgeSettingsRequest,
};
use decisions_core::expectation::{NewExpectation, NewParty};
use decisions_core::ids::{IdempotencyKey, SlackUserId};
use decisions_core::nudge::{Detail, NudgeChange, NudgeKind, NudgeState, QuietHours};
use decisions_register::{Caller, Register};
use decisions_service::app::Options;
use decisions_service::nudge::{Nudger, TOKEN_PAUSE, UNREACHED_PAUSE};
use decisions_service::slack::SlackError;
use pretty_assertions::assert_eq;

/// That time in UTC. December 2026: the 16th is a Wednesday.
fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .unwrap()
}

fn member(text: &str) -> SlackUserId {
    SlackUserId::parse(text).unwrap()
}

fn change(slack: &str) -> NudgeChange {
    NudgeChange {
        slack_user: Some(member(slack)),
        on: true,
        time_zone: "UTC".to_owned(),
        quiet: QuietHours::default(),
    }
}

fn turn_on(register: &Register, who: &str, slack: &str, now: DateTime<Utc>) {
    register
        .put_nudge_settings(
            &Caller::person(login(who)),
            PutNudgeSettingsRequest {
                expected_version: 0,
                change: change(slack),
            },
            now,
        )
        .unwrap();
}

fn expect(register: &Register, by: &str, of: &str, name: &str, now: DateTime<Utc>) {
    register
        .file_expectation(
            &Caller::person(login(by)),
            FileExpectationRequest {
                key: IdempotencyKey::parse(&format!("expect-{name}-0000")).unwrap(),
                expectation: NewExpectation {
                    what: "The register runs on the new host.".to_owned(),
                    why: String::new(),
                    expected_of: NewParty::Person { login: login(of) },
                    due: NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
                    parent: None,
                    project: None,
                    about: Vec::new(),
                },
                thread: None,
            },
            now,
        )
        .unwrap();
}

fn nudger(slack: &FakeSlack) -> Nudger {
    Nudger::new(
        Arc::new(slack.clone()),
        Detail::Full,
        Some(ORIGIN.to_owned()),
    )
    .with_gap(Duration::ZERO)
}

#[tokio::test]
async fn should_let_a_person_set_their_own_nudges_and_never_an_agents_token() {
    let service = service(Options::default());
    let app = &service.app;
    let token = service.token("bob", "Mac");
    let read = get("/api/v1/me/nudges").bearer(&token).send(app).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
    let view: NudgeSettingsView = read.json();
    assert_eq!(view.settings.version, 0);
    assert!(!view.delivery);

    service.state.register().set_nudge_delivery(true);
    let put = call(Method::PUT, "/api/v1/me/nudges")
        .bearer(&token)
        .json(&serde_json::json!({
            "expectedVersion": 0,
            "slackUser": "U0BOB",
            "on": true,
            "timeZone": "Europe/Berlin",
            "quiet": {"from": 20, "to": 8, "weekends": true}
        }))
        .send(app)
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text());
    let view: NudgeSettingsView = put.json();
    assert!(view.delivery);
    assert_eq!(view.settings.slack_user, Some(member("U0BOB")));
    assert_eq!(view.settings.time_zone, "Europe/Berlin");
    assert_eq!(view.settings.version, 1);

    // The same change again is against an old version.
    let stale = call(Method::PUT, "/api/v1/me/nudges")
        .bearer(&token)
        .json(&serde_json::json!({
            "expectedVersion": 0,
            "slackUser": "U0BOB",
            "on": false,
            "timeZone": "UTC",
            "quiet": {"from": 19, "to": 9, "weekends": true}
        }))
        .send(app)
        .await;
    assert_eq!(stale.error().code, ErrorCode::VersionConflict);
    let bad = call(Method::PUT, "/api/v1/me/nudges")
        .bearer(&token)
        .json(&serde_json::json!({
            "expectedVersion": 1,
            "slackUser": "@bob",
            "on": true,
            "timeZone": "UTC",
            "quiet": {"from": 19, "to": 9, "weekends": true}
        }))
        .send(app)
        .await;
    assert_eq!(bad.error().code, ErrorCode::InvalidInput, "{}", bad.text());
    // With the service's zone database, as `serve` sets it, a zone it does
    // not know is refused rather than kept as UTC.
    service
        .state
        .register()
        .set_time_zones(Arc::new(decisions_service::nudge::IanaZones));
    let unknown = call(Method::PUT, "/api/v1/me/nudges")
        .bearer(&token)
        .json(&serde_json::json!({
            "expectedVersion": 1,
            "slackUser": "U0BOB",
            "on": true,
            "timeZone": "europe/berlin",
            "quiet": {"from": 19, "to": 9, "weekends": true}
        }))
        .send(app)
        .await;
    let refusal = unknown.error();
    assert_eq!(refusal.code, ErrorCode::InvalidInput);
    assert_eq!(refusal.problems[0].field, "timeZone");

    // An agent's token reads and changes nothing here, even its owner's.
    let agent = service.agent_token("bob", "decide on Bob's Mac");
    let refused = get("/api/v1/me/nudges").bearer(&agent).send(app).await;
    assert_eq!(refused.error().code, ErrorCode::NotAllowed);
    // Nobody signed in learns anything.
    let anonymous = get("/api/v1/me/nudges").send(app).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn should_welcome_then_nudge_once_with_a_link_to_the_page() {
    let service = service(Options::default());
    let register = service.state.register();
    let slack = FakeSlack::default();
    let nudger = nudger(&slack);
    turn_on(register, "bob", "U0BOB", utc(16, 9, 0));

    let report = nudger.pass(&service.state, utc(16, 10, 0)).await.unwrap();
    assert_eq!(report.sent, 1);
    expect(register, "ana", "bob", "host", utc(16, 11, 0));
    let report = nudger.pass(&service.state, utc(16, 11, 1)).await.unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.pause, None);
    // Never twice.
    let report = nudger.pass(&service.state, utc(16, 11, 2)).await.unwrap();
    assert_eq!(report, Default::default());

    let sent = slack.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, "U0BOB");
    assert!(sent[0].1.contains("Quiet hours"), "{}", sent[0].1);
    assert_eq!(
        sent[1].1,
        "*E-1* · ana expects this of you by Fri 15 Jan 2027. Agree, offer another date, ask, or decline.\n\
         The register runs on the new host.\n\
         Open it: https://decisions.example.org/#/e/E-1"
    );
    let view = register
        .read_nudge_settings(&Caller::person(login("bob")))
        .unwrap();
    let states: Vec<(NudgeKind, NudgeState)> = view
        .recent
        .iter()
        .map(|record| (record.kind, record.state))
        .collect();
    assert_eq!(
        states,
        vec![
            (NudgeKind::Arrived, NudgeState::Sent),
            (NudgeKind::Welcome, NudgeState::Sent)
        ]
    );
}

#[tokio::test]
async fn should_give_every_nudge_back_and_wait_when_slack_refuses_the_token() {
    let service = service(Options::default());
    let register = service.state.register();
    let slack = FakeSlack::default();
    let nudger = nudger(&slack);
    turn_on(register, "bob", "U0BOB", utc(16, 9, 0));
    turn_on(register, "ana", "U0ANA", utc(16, 9, 0));

    slack.answer(Err(SlackError::Token("invalid_auth".into())));
    let report = nudger.pass(&service.state, utc(16, 10, 0)).await.unwrap();
    assert_eq!(report.released, 2);
    assert_eq!(report.pause, Some(TOKEN_PAUSE));
    assert!(slack.sent().is_empty());
    // Nothing was noted against them: both go once the token works.
    let report = nudger.pass(&service.state, utc(16, 11, 0)).await.unwrap();
    assert_eq!(report.sent, 2);

    slack.answer(Err(SlackError::RateLimited(Duration::from_secs(30))));
    expect(register, "ana", "bob", "rate", utc(16, 12, 0));
    let report = nudger.pass(&service.state, utc(16, 12, 1)).await.unwrap();
    assert_eq!(report.released, 1);
    assert_eq!(report.pause, Some(Duration::from_secs(30)));
    slack.answer(Err(SlackError::NotReached("connection refused".into())));
    let report = nudger.pass(&service.state, utc(16, 12, 2)).await.unwrap();
    assert_eq!(report.pause, Some(UNREACHED_PAUSE));
    let report = nudger.pass(&service.state, utc(16, 12, 3)).await.unwrap();
    assert_eq!(report.sent, 1);
}

#[tokio::test]
async fn should_never_send_again_what_may_have_gone_and_show_who_cannot_be_reached() {
    let service = service(Options::default());
    let register = service.state.register();
    let slack = FakeSlack::default();
    let nudger = nudger(&slack);
    turn_on(register, "bob", "U0BOB", utc(16, 9, 0));
    turn_on(register, "ana", "U0ANA", utc(16, 9, 0));

    // Welcomes: bob's ends with no clear answer, ana's cannot be
    // delivered. Logins are taken in order, so ana's goes first.
    slack.answer(Err(SlackError::Unreachable("user_not_found".into())));
    slack.answer(Err(SlackError::Unknown("timed out".into())));
    let report = nudger.pass(&service.state, utc(16, 10, 0)).await.unwrap();
    assert_eq!((report.unreachable, report.unknown), (1, 1));
    let report = nudger.pass(&service.state, utc(16, 13, 0)).await.unwrap();
    assert_eq!(report, Default::default());
    assert!(slack.sent().is_empty());

    let ana = register
        .read_nudge_settings(&Caller::person(login("ana")))
        .unwrap();
    assert!(
        ana.settings
            .problem
            .as_deref()
            .is_some_and(|problem| problem.contains("user_not_found")),
        "{ana:?}"
    );
    let bob = register
        .read_nudge_settings(&Caller::person(login("bob")))
        .unwrap();
    assert_eq!(bob.settings.problem, None);
    assert_eq!(bob.recent[0].state, NudgeState::Unknown);
}

#[tokio::test]
async fn should_try_again_later_what_slack_refused() {
    let service = service(Options::default());
    let register = service.state.register();
    let slack = FakeSlack::default();
    let nudger = nudger(&slack);
    turn_on(register, "bob", "U0BOB", utc(16, 9, 0));
    slack.answer(Err(SlackError::Refused("msg_too_long".into())));
    let report = nudger.pass(&service.state, utc(16, 10, 0)).await.unwrap();
    assert_eq!(report.failed, 1);
    let report = nudger.pass(&service.state, utc(16, 10, 5)).await.unwrap();
    assert_eq!(report, Default::default());
    let report = nudger.pass(&service.state, utc(16, 10, 10)).await.unwrap();
    assert_eq!(report.sent, 1);
}
