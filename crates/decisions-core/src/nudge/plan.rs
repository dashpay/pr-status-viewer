//! Which nudges are due: every rule about who is nudged, about what, and
//! when.
//!
//! A nudge goes to whoever an expectation or a question waits on, and only
//! while it still does:
//!
//! - **Waits on you** ([`NudgeKind::Arrived`]): it has just landed on them.
//!   Once per turn: a new step that hands it to them again is a new turn.
//! - **Answer overdue** ([`NudgeKind::AnswerOverdue`]): it has waited on
//!   their answer for two days, as the app's "Answer overdue" says.
//! - **Due soon** ([`NudgeKind::DueSoon`]): an expectation's date is three
//!   days away or nearer, and it waits on them: on their answer, or, once
//!   agreed, on their work. Once per date.
//! - **Late** ([`NudgeKind::Overdue`]): the date has passed and it still
//!   waits on them. Once per date.
//! - **Welcome** ([`NudgeKind::Welcome`]): once when nudges are turned on
//!   for a Slack account, so its owner sees where they come from. Nothing
//!   else goes to them before it is done with, however long it waits.
//!
//! And it is polite: nothing about what happened before nudges were turned
//! on, nothing in someone's quiet hours (it waits until they are over),
//! nothing stale (more than [`NUDGE_STALE_HOURS`] after the moment it is
//! about; the welcome excepted), at most [`MAX_NUDGES_PER_DAY`] a person
//! a day (the welcome included), one message for several reasons about the
//! same thing at once, and never twice for one thing: every nudge has a
//! key, and a key that was sent, or may have been, is never sent again.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, NaiveDate, SecondsFormat, TimeDelta, Utc};

use super::message::{self, Detail, Source};
use super::{NudgeKind, NudgeRecord, NudgeSettings, NudgeState, Subject};
use crate::expectation::{self, Expectation};
use crate::ids::{Login, SlackUserId};
use crate::limits::{
    EXPECTATION_DUE_SOON_DAYS, EXPECTATION_RESPONSE_DAYS, MAX_NUDGES_PER_DAY, NUDGE_STALE_HOURS,
    QUESTION_RESPONSE_DAYS,
};
use crate::question::Question;

/// Time zones, as the service knows them. Core has no time zone database.
pub trait Zones {
    /// The offset from UTC of the zone named `zone` at `at`. `None` for a
    /// name the service does not know, which then counts as UTC.
    fn offset(&self, zone: &str, at: DateTime<Utc>) -> Option<FixedOffset>;
}

/// Every zone is UTC. For tests, and for a service without a zone
/// database.
#[derive(Debug, Clone, Copy, Default)]
pub struct UtcOnly;

impl Zones for UtcOnly {
    fn offset(&self, _zone: &str, _at: DateTime<Utc>) -> Option<FixedOffset> {
        FixedOffset::east_opt(0)
    }
}

/// What the rules look at, as the team's register holds it.
#[derive(Debug, Clone, Copy)]
pub struct World<'a> {
    /// Everyone's settings.
    pub settings: &'a [NudgeSettings],
    /// Who is on the list of people who may sign in. Nobody else is
    /// nudged.
    pub people: &'a [Login],
    /// Every expectation.
    pub expectations: &'a [Expectation],
    /// Every question.
    pub questions: &'a [Question],
    /// The nudges set out since at least [`NUDGE_STALE_HOURS`] plus a day
    /// before now, which are all that can be due again, and the welcome of
    /// each person's current settings however old it is
    /// ([`welcome_key`]), since a welcome never goes stale.
    pub records: &'a [NudgeRecord],
}

/// How the messages are written, and how many go at once.
#[derive(Clone, Copy)]
pub struct PlanOptions<'a> {
    /// How much of a record a message carries.
    pub detail: Detail,
    /// The origin of the register's web page, such as
    /// `https://decisions.example.org`, for the link in each message.
    /// `None` when there is no page to link to.
    pub origin: Option<&'a str>,
    /// The time zones.
    pub zones: &'a dyn Zones,
    /// Most nudges in this pass.
    pub max: usize,
}

/// One nudge to send now: its record, already in the state
/// [`NudgeState::Sending`] for the store to keep before anything is sent,
/// where it goes, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The record to keep, then to finish with the outcome.
    pub record: NudgeRecord,
    /// The Slack account it goes to.
    pub slack_user: SlackUserId,
    /// The message.
    pub text: String,
}

/// The time as a nudge's key writes it.
fn stamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Midnight UTC at the start of `day`.
fn start_of(day: NaiveDate) -> DateTime<Utc> {
    day.and_time(chrono::NaiveTime::MIN).and_utc()
}

/// A nudge that could be sent, before the checks of who and when.
struct Candidate<'a> {
    kind: NudgeKind,
    source: Source<'a>,
    key: String,
    /// The moment it is about: when it landed, when the date nears.
    moment: DateTime<Utc>,
}

impl Candidate<'_> {
    fn subject(&self) -> Option<Subject> {
        match self.source {
            Source::Welcome(_) => None,
            Source::Expectation(expectation) => Some(Subject::Expectation {
                expectation: expectation.id.clone(),
            }),
            Source::Question(question) => Some(Subject::Question {
                question: question.id.clone(),
            }),
        }
    }

    /// Which reason wins when several about one thing are due together:
    /// that it just landed says the most, then that it is late, then that
    /// it is due soon. The message always gives the date as well.
    fn rank(&self) -> u8 {
        match self.kind {
            NudgeKind::Welcome => 0,
            NudgeKind::Arrived => 1,
            NudgeKind::Overdue => 2,
            NudgeKind::DueSoon => 3,
            NudgeKind::AnswerOverdue => 4,
        }
    }
}

/// The key of the welcome for these settings, the one nudge that never
/// goes stale: `None` while nudges cannot go to them. A store hands its
/// record to [`plan`] however old it is.
pub fn welcome_key(settings: &NudgeSettings) -> Option<String> {
    settings.reachable()?;
    let since = settings.since?;
    Some(format!(
        "welcome:{}:{}",
        settings.login.as_str().to_ascii_lowercase(),
        stamp(since)
    ))
}

/// Since when an expectation has waited on whoever's turn it is: the time
/// of the last step that passed the turn. An explanation of why it is late
/// passes nothing on, so it does not start the turn again (as context does
/// not for a question).
pub(crate) fn turn_since(expectation: &Expectation) -> DateTime<Utc> {
    expectation
        .exchange
        .iter()
        .rev()
        .find(|step| step.kind != expectation::StepKind::Explained)
        .map_or(expectation.created_at, |step| step.at)
}

fn key(id: &str, kind: NudgeKind, to: &Login, marker: &str) -> String {
    format!(
        "{id}:{}:{}:{marker}",
        kind.key(),
        to.as_str().to_ascii_lowercase()
    )
}

/// Who an expectation's date waits on: whoever must answer while it is
/// being agreed, and whoever it is expected of once it is agreed. Nobody
/// once it is reported done or over.
fn date_waits_on(expectation: &Expectation) -> Option<&Login> {
    match expectation.state {
        expectation::State::Proposed
        | expectation::State::Asked
        | expectation::State::Countered { .. } => expectation.waits_on(),
        expectation::State::Agreed => Some(expectation.expected_of.answers()),
        _ => None,
    }
}

/// The nudges an expectation could give `to` now.
fn expectation_candidates<'a>(
    expectation: &'a Expectation,
    to: &Login,
    out: &mut Vec<Candidate<'a>>,
) {
    if !expectation.is_open() {
        return;
    }
    let id = expectation.id.as_str();
    let since = turn_since(expectation);
    let source = Source::Expectation(expectation);
    if expectation.waits_on() == Some(to) {
        out.push(Candidate {
            kind: NudgeKind::Arrived,
            source,
            key: key(id, NudgeKind::Arrived, to, &stamp(since)),
            moment: since,
        });
        out.push(Candidate {
            kind: NudgeKind::AnswerOverdue,
            source,
            key: key(id, NudgeKind::AnswerOverdue, to, &stamp(since)),
            moment: since + TimeDelta::days(EXPECTATION_RESPONSE_DAYS),
        });
    }
    if date_waits_on(expectation) == Some(to) {
        let due = expectation.due;
        let soon = start_of(due - TimeDelta::days(EXPECTATION_DUE_SOON_DAYS));
        let late = start_of(due + TimeDelta::days(1));
        // A reminder about the date is for a turn that began before the
        // reminder's moment. One that landed later already said the date
        // when it landed, or the person just agreed to it.
        if soon > since {
            out.push(Candidate {
                kind: NudgeKind::DueSoon,
                source,
                key: key(id, NudgeKind::DueSoon, to, &due.to_string()),
                moment: soon,
            });
        }
        if late > since {
            out.push(Candidate {
                kind: NudgeKind::Overdue,
                source,
                key: key(id, NudgeKind::Overdue, to, &due.to_string()),
                moment: late,
            });
        }
    }
}

/// The nudges a question could give `to` now.
fn question_candidates<'a>(question: &'a Question, to: &Login, out: &mut Vec<Candidate<'a>>) {
    if question.waits_on() != Some(to) {
        return;
    }
    let id = question.id.as_str();
    let since = question.waiting_since();
    let source = Source::Question(question);
    out.push(Candidate {
        kind: NudgeKind::Arrived,
        source,
        key: key(id, NudgeKind::Arrived, to, &stamp(since)),
        moment: since,
    });
    out.push(Candidate {
        kind: NudgeKind::AnswerOverdue,
        source,
        key: key(id, NudgeKind::AnswerOverdue, to, &stamp(since)),
        moment: since + TimeDelta::days(QUESTION_RESPONSE_DAYS),
    });
}

/// The nudges due now, oldest moment first, at most `options.max`.
///
/// Each comes as a record in the state "sending": the store keeps it
/// before the service sends anything, so a restart never sends it again.
pub fn plan(world: &World<'_>, options: &PlanOptions<'_>, now: DateTime<Utc>) -> Vec<Planned> {
    // Keys that are done with: sent, being sent, of unknown fate, or
    // failed for good, and every key such a message stood for.
    let mut settled: HashSet<&str> = HashSet::new();
    // Keys that failed and may be tried again: how many tries so far, and
    // whether they may be tried now. The keys such a message stood for wait
    // with it, so that they go out together again and not alone before it.
    let mut retry: HashMap<&str, (u32, bool)> = HashMap::new();
    for record in world.records {
        if record.is_settled() {
            settled.insert(&record.key);
            settled.extend(record.covers.iter().map(String::as_str));
        } else if record.state == NudgeState::Failed {
            let may = record.may_retry(now);
            retry.insert(&record.key, (record.attempts, may));
            for covered in &record.covers {
                retry.entry(covered.as_str()).or_insert((0, may));
            }
        }
    }
    let day_ago = now - TimeDelta::hours(24);
    let stale = TimeDelta::hours(NUDGE_STALE_HOURS);

    let mut chosen: Vec<(DateTime<Utc>, Planned)> = Vec::new();
    for settings in world.settings {
        let Some(slack_user) = settings.reachable() else {
            continue;
        };
        let Some(since) = settings.since else {
            continue;
        };
        if !world.people.contains(&settings.login) {
            continue;
        }
        let to = &settings.login;
        let local = now
            + options
                .zones
                .offset(&settings.time_zone, now)
                .map_or(TimeDelta::zero(), |offset| {
                    TimeDelta::seconds(i64::from(offset.local_minus_utc()))
                });
        if settings.quiet.is_quiet(local.naive_utc()) {
            continue;
        }

        let welcome = welcome_key(settings).unwrap_or_default();
        let welcomed = settled.contains(welcome.as_str());
        let mut candidates = vec![Candidate {
            kind: NudgeKind::Welcome,
            source: Source::Welcome(settings),
            key: welcome,
            moment: since,
        }];
        // Nothing else before the welcome is done with: the first message
        // a Slack account gets says where they come from.
        if welcomed {
            for expectation in world.expectations {
                expectation_candidates(expectation, to, &mut candidates);
            }
            for question in world.questions {
                question_candidates(question, to, &mut candidates);
            }
        }

        // Due now: its moment has come, after nudges were turned on, not
        // so long ago that it is stale (a welcome never is), and its key
        // not done with nor waiting to be tried again.
        let mut due: Vec<Candidate<'_>> = candidates
            .into_iter()
            .filter(|candidate| {
                candidate.moment <= now
                    && candidate.moment >= since
                    && (candidate.kind == NudgeKind::Welcome || now - candidate.moment <= stale)
                    && !settled.contains(candidate.key.as_str())
                    && retry
                        .get(candidate.key.as_str())
                        .is_none_or(|(_, may)| *may)
            })
            .collect();

        // One message per thing: the reason that says the most, standing
        // for the others due with it.
        due.sort_by(|a, b| {
            a.subject()
                .map(|subject| subject.id().to_owned())
                .cmp(&b.subject().map(|subject| subject.id().to_owned()))
                .then(a.rank().cmp(&b.rank()))
        });
        let mut messages: Vec<(Candidate<'_>, Vec<String>)> = Vec::new();
        for candidate in due {
            match messages.last_mut() {
                Some((main, covers))
                    if main.subject().is_some() && main.subject() == candidate.subject() =>
                {
                    covers.push(candidate.key);
                }
                _ => messages.push((candidate, Vec::new())),
            }
        }
        messages.sort_by_key(|(candidate, _)| candidate.moment);

        // The day's cap, the welcome included: turning nudges off and on
        // again cannot make the app message an account more often.
        let sent_today = world
            .records
            .iter()
            .filter(|record| &record.to == to && record.went_out() && record.claimed_at > day_ago)
            .count();
        let room = MAX_NUDGES_PER_DAY.saturating_sub(sent_today);
        for (candidate, covers) in messages.into_iter().take(room) {
            let attempts = retry
                .get(candidate.key.as_str())
                .map_or(0, |(attempts, _)| *attempts);
            let text = message::text(
                candidate.kind,
                candidate.source,
                to,
                options.detail,
                options.origin,
                now,
                local.date_naive(),
            );
            chosen.push((
                candidate.moment,
                Planned {
                    record: NudgeRecord {
                        key: candidate.key.clone(),
                        to: to.clone(),
                        kind: candidate.kind,
                        about: candidate.subject(),
                        state: NudgeState::Sending,
                        covers,
                        claimed_at: now,
                        finished_at: None,
                        attempts: attempts + 1,
                        reason: None,
                    },
                    slack_user: slack_user.clone(),
                    text,
                },
            ));
        }
    }
    chosen.sort_by_key(|(moment, _)| *moment);
    chosen
        .into_iter()
        .take(options.max)
        .map(|(_, planned)| planned)
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate, Utc};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::expectation::testing::{day, expectation};
    use crate::expectation::{Move, MoveContext};
    use crate::nudge::testing::{on, utc};
    use crate::nudge::{NudgeChange, Outcome, QuietHours};
    use crate::question::testing::question;
    use crate::question::{self, Question};
    use crate::testing::login;

    const NO_CONTEXT: MoveContext<'static> = MoveContext {
        cause: None,
        decision_exists: false,
    };

    struct Setup {
        settings: Vec<NudgeSettings>,
        people: Vec<Login>,
        expectations: Vec<Expectation>,
        questions: Vec<Question>,
        records: Vec<NudgeRecord>,
    }

    impl Setup {
        /// bruno has nudges on since 2026-12-16 09:00 UTC (a Wednesday);
        /// ana and bruno are on the list.
        fn new() -> Self {
            Self {
                settings: vec![on("bruno", "U0BRUNO", utc(2026, 12, 16, 9, 0))],
                people: vec![login("ana"), login("bruno")],
                expectations: Vec::new(),
                questions: Vec::new(),
                records: Vec::new(),
            }
        }

        fn plan(&self, now: DateTime<Utc>) -> Vec<Planned> {
            self.plan_with(now, Detail::Full, usize::MAX)
        }

        fn plan_with(&self, now: DateTime<Utc>, detail: Detail, max: usize) -> Vec<Planned> {
            plan(
                &World {
                    settings: &self.settings,
                    people: &self.people,
                    expectations: &self.expectations,
                    questions: &self.questions,
                    records: &self.records,
                },
                &PlanOptions {
                    detail,
                    origin: Some("https://decisions.example.org"),
                    zones: &UtcOnly,
                    max,
                },
                now,
            )
        }

        /// Plans at `now`, and keeps every planned nudge as sent.
        fn send(&mut self, now: DateTime<Utc>) -> Vec<(NudgeKind, String)> {
            let planned = self.plan(now);
            let mut out = Vec::new();
            for mut nudge in planned {
                nudge.record.finish(&Outcome::Sent, now);
                out.push((
                    nudge.record.kind,
                    nudge
                        .record
                        .about
                        .as_ref()
                        .map_or_else(String::new, |about| about.id().to_owned()),
                ));
                self.records.push(nudge.record);
            }
            out
        }
    }

    fn kinds(planned: &[Planned]) -> Vec<NudgeKind> {
        planned.iter().map(|nudge| nudge.record.kind).collect()
    }

    /// E-7, expected by ana of bruno, filed at noon on 2026-12-17 (a
    /// Thursday).
    fn e7(due: NaiveDate) -> Expectation {
        expectation(7, "ana", "bruno", due)
    }

    #[test]
    fn should_welcome_once_then_nudge_when_an_expectation_lands() {
        let mut setup = Setup::new();
        assert_eq!(
            setup.send(utc(2026, 12, 16, 10, 0)),
            vec![(NudgeKind::Welcome, String::new())]
        );
        assert_eq!(setup.send(utc(2026, 12, 16, 11, 0)), vec![]);

        setup.expectations.push(e7(day(2027, 1, 15)));
        // Filed at noon: not before.
        assert_eq!(setup.send(utc(2026, 12, 17, 11, 59)), vec![]);
        let planned = setup.plan(utc(2026, 12, 17, 12, 1));
        assert_eq!(kinds(&planned), vec![NudgeKind::Arrived]);
        assert_eq!(planned[0].slack_user.as_str(), "U0BRUNO");
        assert_eq!(
            planned[0].record.key,
            "E-7:arrived:bruno:2026-12-17T12:00:00.000Z"
        );
        assert_eq!(planned[0].record.attempts, 1);
        assert_eq!(planned[0].record.state, NudgeState::Sending);
        assert_eq!(
            setup.send(utc(2026, 12, 17, 12, 1)),
            vec![(NudgeKind::Arrived, "E-7".to_owned())]
        );
        // Never twice.
        assert_eq!(setup.send(utc(2026, 12, 17, 12, 2)), vec![]);
        // Two days on it still waits on them.
        assert_eq!(
            setup.send(utc(2026, 12, 19, 12, 1)),
            vec![],
            "Saturday is quiet"
        );
        assert_eq!(
            setup.send(utc(2026, 12, 21, 9, 0)),
            vec![(NudgeKind::AnswerOverdue, "E-7".to_owned())]
        );
        assert_eq!(setup.send(utc(2026, 12, 21, 10, 0)), vec![]);
    }

    #[test]
    fn should_nudge_nobody_else_and_nobody_off_the_list() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        // ana expects it; it waits on bruno. ana has no settings.
        setup.expectations.push(e7(day(2027, 1, 15)));
        // An expectation of someone else.
        setup
            .expectations
            .push(expectation(8, "bruno", "carla", day(2027, 1, 15)));
        let now = utc(2026, 12, 17, 13, 0);
        assert_eq!(kinds(&setup.plan(now)), vec![NudgeKind::Arrived]);
        setup.people.retain(|who| who != &login("bruno"));
        assert_eq!(setup.plan(now), vec![]);
    }

    #[test]
    fn should_not_nudge_about_what_happened_before_nudges_were_turned_on() {
        let mut setup = Setup::new();
        setup.expectations.push(e7(day(2027, 1, 15)));
        // On only from the 18th: the expectation landed the day before.
        setup.settings = vec![on("bruno", "U0BRUNO", utc(2026, 12, 18, 9, 0))];
        assert_eq!(
            kinds(&setup.plan(utc(2026, 12, 18, 10, 0))),
            vec![NudgeKind::Welcome]
        );
        setup.send(utc(2026, 12, 18, 10, 0));
        // Its answer is overdue from the 19th, after nudges were on.
        assert_eq!(
            setup.send(utc(2026, 12, 21, 9, 30)),
            vec![(NudgeKind::AnswerOverdue, "E-7".to_owned())]
        );
    }

    #[test]
    fn should_wait_out_quiet_hours_in_the_persons_own_zone() {
        /// Tokyo, nine hours ahead; every other zone unknown.
        struct Tokyo;
        impl Zones for Tokyo {
            fn offset(&self, zone: &str, _: DateTime<Utc>) -> Option<FixedOffset> {
                (zone == "Asia/Tokyo")
                    .then(|| FixedOffset::east_opt(9 * 3600))
                    .flatten()
            }
        }
        /// Knows no zone at all.
        struct Nowhere;
        impl Zones for Nowhere {
            fn offset(&self, _: &str, _: DateTime<Utc>) -> Option<FixedOffset> {
                None
            }
        }
        fn options(zones: &dyn Zones) -> PlanOptions<'_> {
            PlanOptions {
                detail: Detail::Full,
                origin: None,
                zones,
                max: 10,
            }
        }
        let mut setup = Setup::new();
        let member = setup.settings[0].slack_user.clone();
        setup.settings[0]
            .apply(
                NudgeChange {
                    slack_user: member,
                    on: true,
                    time_zone: "Asia/Tokyo".to_owned(),
                    quiet: QuietHours::default(),
                },
                1,
                utc(2026, 12, 16, 9, 0),
            )
            .unwrap();
        let world = World {
            settings: &setup.settings,
            people: &setup.people,
            expectations: &setup.expectations,
            questions: &setup.questions,
            records: &setup.records,
        };
        // 11:00 UTC on Wednesday is 20:00 in Tokyo: quiet there, not in
        // UTC.
        let now = utc(2026, 12, 16, 11, 0);
        assert_eq!(plan(&world, &options(&Tokyo), now), vec![]);
        assert_eq!(plan(&world, &options(&UtcOnly), now).len(), 1);
        // A zone the service does not know counts as UTC.
        assert_eq!(plan(&world, &options(&Nowhere), now).len(), 1);
        // 01:00 UTC on Thursday is 10:00 in Tokyo.
        assert_eq!(
            plan(&world, &options(&Tokyo), utc(2026, 12, 17, 1, 0)).len(),
            1
        );
    }

    #[test]
    fn should_remind_once_as_the_date_nears_and_once_when_it_passes() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.expectations.push(e7(day(2027, 1, 8)));
        setup.send(utc(2026, 12, 17, 13, 0));
        // They agree on the 18th, a Friday. It waits on their work now.
        setup.expectations[0]
            .apply(
                Move::Agree,
                &login("bruno"),
                1,
                &NO_CONTEXT,
                utc(2026, 12, 18, 10, 0),
            )
            .unwrap();
        assert_eq!(setup.send(utc(2026, 12, 18, 11, 0)), vec![]);
        // Due on Friday the 8th: three days before is Tuesday the 5th.
        assert_eq!(setup.send(utc(2027, 1, 4, 12, 0)), vec![]);
        assert_eq!(
            setup.send(utc(2027, 1, 5, 9, 0)),
            vec![(NudgeKind::DueSoon, "E-7".to_owned())]
        );
        assert_eq!(setup.send(utc(2027, 1, 8, 12, 0)), vec![]);
        // Late from Saturday the 9th; quiet until Monday the 11th.
        assert_eq!(setup.send(utc(2027, 1, 9, 12, 0)), vec![]);
        assert_eq!(
            setup.send(utc(2027, 1, 11, 9, 0)),
            vec![(NudgeKind::Overdue, "E-7".to_owned())]
        );
        assert_eq!(setup.send(utc(2027, 1, 12, 9, 0)), vec![]);
    }

    #[test]
    fn should_send_one_message_when_several_reasons_are_due_at_once() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        // Filed on the 17th for the 21st: from the 18th it is due soon.
        setup.expectations.push(e7(day(2026, 12, 21)));
        let planned = setup.plan(utc(2026, 12, 18, 9, 0));
        assert_eq!(kinds(&planned), vec![NudgeKind::Arrived]);
        // The due-soon reminder's moment (the 18th) came after it landed,
        // so it is covered by this message rather than sent later.
        assert_eq!(
            planned[0].record.covers,
            vec!["E-7:dueSoon:bruno:2026-12-21".to_owned()]
        );
        setup.send(utc(2026, 12, 18, 9, 0));
        assert_eq!(setup.send(utc(2026, 12, 18, 10, 0)), vec![]);
    }

    #[test]
    fn should_go_to_whoever_the_turn_passes_to() {
        let mut setup = Setup::new();
        setup
            .settings
            .push(on("ana", "U0ANA", utc(2026, 12, 16, 9, 0)));
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.expectations.push(e7(day(2027, 1, 15)));
        assert_eq!(
            setup.send(utc(2026, 12, 17, 13, 0)),
            vec![(NudgeKind::Arrived, "E-7".to_owned())]
        );
        assert_eq!(setup.records.last().unwrap().to, login("bruno"));
        // bruno offers another date: now it waits on ana.
        setup.expectations[0]
            .apply(
                Move::Counter {
                    due: day(2027, 1, 20),
                    reason: Some("The SDK release moved.".to_owned()),
                },
                &login("bruno"),
                1,
                &NO_CONTEXT,
                utc(2026, 12, 17, 14, 0),
            )
            .unwrap();
        let planned = setup.plan(utc(2026, 12, 17, 14, 1));
        assert_eq!(kinds(&planned), vec![NudgeKind::Arrived]);
        assert_eq!(planned[0].record.to, login("ana"));
        assert!(
            planned[0].text.contains("Wed 20 Jan 2027"),
            "{}",
            planned[0].text
        );
    }

    #[test]
    fn should_nudge_about_a_question_and_its_asking_back() {
        let mut setup = Setup::new();
        setup
            .settings
            .push(on("ana", "U0ANA", utc(2026, 12, 16, 9, 0)));
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.questions.push(question(3, "ana", "bruno"));
        assert_eq!(
            setup.send(utc(2026, 12, 17, 13, 0)),
            vec![(NudgeKind::Arrived, "Q-3".to_owned())]
        );
        // Context added by ana does not start the wait again.
        setup.questions[0]
            .apply(
                question::Move::AddContext {
                    text: "For the testnet only.".to_owned(),
                },
                &login("ana"),
                1,
                utc(2026, 12, 17, 14, 0),
            )
            .unwrap();
        assert_eq!(setup.send(utc(2026, 12, 17, 15, 0)), vec![]);
        setup.questions[0]
            .apply(
                question::Move::AskBack {
                    question: "Which network?".to_owned(),
                },
                &login("bruno"),
                2,
                utc(2026, 12, 17, 16, 0),
            )
            .unwrap();
        let planned = setup.plan(utc(2026, 12, 17, 16, 1));
        assert_eq!(kinds(&planned), vec![NudgeKind::Arrived]);
        assert_eq!(planned[0].record.to, login("ana"));
    }

    #[test]
    fn should_hold_to_the_days_cap_and_send_the_oldest_first() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        for number in 1..=7 {
            setup.questions.push(question(number, "ana", "bruno"));
        }
        let planned = setup.plan(utc(2026, 12, 17, 13, 0));
        assert_eq!(planned.len(), MAX_NUDGES_PER_DAY);
        let first: Vec<&str> = planned
            .iter()
            .map(|nudge| nudge.record.about.as_ref().unwrap().id())
            .collect();
        assert_eq!(first, vec!["Q-1", "Q-2", "Q-3", "Q-4", "Q-5"]);
        setup.send(utc(2026, 12, 17, 13, 0));
        assert_eq!(setup.send(utc(2026, 12, 17, 14, 0)), vec![]);
        // A day later the rest go.
        assert_eq!(setup.send(utc(2026, 12, 18, 13, 1)).len(), 2);
        // And the pass's own limit.
        setup
            .records
            .retain(|record| record.kind == NudgeKind::Welcome);
        assert_eq!(
            setup
                .plan_with(utc(2026, 12, 17, 13, 0), Detail::Full, 2)
                .len(),
            2
        );
    }

    #[test]
    fn should_drop_a_nudge_once_it_is_stale() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.questions.push(question(3, "ana", "bruno"));
        // Asked at noon on the 17th; four days later it is too late to
        // say it just landed, and the answer is overdue instead.
        let planned = setup.plan(utc(2026, 12, 21, 12, 1));
        assert_eq!(kinds(&planned), vec![NudgeKind::AnswerOverdue]);
        assert_eq!(planned[0].record.covers, Vec::<String>::new());
    }

    #[test]
    fn should_try_a_refused_nudge_again_but_never_one_that_may_have_gone() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.questions.push(question(3, "ana", "bruno"));
        let now = utc(2026, 12, 17, 13, 0);
        let mut nudge = setup.plan(now).remove(0);
        nudge.record.finish(
            &Outcome::Failed {
                reason: "internal_error".to_owned(),
            },
            now,
        );
        setup.records.push(nudge.record);
        assert_eq!(setup.plan(now + TimeDelta::minutes(5)), vec![]);
        let again = setup.plan(now + TimeDelta::minutes(10));
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].record.attempts, 2);

        let mut unknown = again.into_iter().next().unwrap().record;
        unknown.finish(
            &Outcome::Unknown {
                reason: "no answer".to_owned(),
            },
            now,
        );
        setup
            .records
            .retain(|record| record.kind == NudgeKind::Welcome);
        setup.records.push(unknown);
        assert_eq!(setup.plan(now + TimeDelta::hours(1)), vec![]);
    }

    #[test]
    fn should_hold_what_a_refused_message_stood_for_until_it_is_tried_again() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        // Filed on the 17th for the 21st: from the 18th it is due soon.
        setup.expectations.push(e7(day(2026, 12, 21)));
        let now = utc(2026, 12, 18, 9, 0);
        let mut nudge = setup.plan(now).remove(0);
        assert_eq!(nudge.record.covers.len(), 1);
        nudge.record.finish(
            &Outcome::Failed {
                reason: "Slack refused it (msg_too_long).".to_owned(),
            },
            now,
        );
        setup.records.push(nudge.record);
        // The due-soon reminder does not go alone in the meantime.
        assert_eq!(setup.plan(now + TimeDelta::minutes(1)), vec![]);
        // Both go again as one message, after the wait.
        let again = setup.plan(now + TimeDelta::minutes(10));
        assert_eq!(kinds(&again), vec![NudgeKind::Arrived]);
        assert_eq!(again[0].record.attempts, 2);
        assert_eq!(
            again[0].record.covers,
            vec!["E-7:dueSoon:bruno:2026-12-21".to_owned()]
        );
    }

    #[test]
    fn should_welcome_first_however_late_and_nothing_before_it() {
        let mut setup = Setup::new();
        // Nudges went on a week before anything could be sent, and an
        // expectation landed meanwhile.
        setup.expectations.push(e7(day(2027, 1, 15)));
        let now = utc(2026, 12, 23, 10, 0);
        assert_eq!(setup.send(now), vec![(NudgeKind::Welcome, String::new())]);
        // The rest only once the welcome is done with.
        assert_eq!(
            setup.send(now + TimeDelta::minutes(1)),
            vec![(NudgeKind::AnswerOverdue, "E-7".to_owned())]
        );
        // A welcome that failed holds everything else until it goes.
        let mut setup = Setup::new();
        setup.expectations.push(e7(day(2027, 1, 15)));
        let now = utc(2026, 12, 17, 13, 0);
        let mut welcome = setup.plan(now).remove(0);
        assert_eq!(welcome.record.kind, NudgeKind::Welcome);
        welcome.record.finish(
            &Outcome::Failed {
                reason: "Slack refused it (internal).".to_owned(),
            },
            now,
        );
        setup.records.push(welcome.record);
        assert_eq!(setup.plan(now + TimeDelta::minutes(5)), vec![]);
        assert_eq!(
            kinds(&setup.plan(now + TimeDelta::minutes(10))),
            vec![NudgeKind::Welcome]
        );
    }

    #[test]
    fn should_count_the_welcome_against_the_days_cap() {
        let mut setup = Setup::new();
        let member = setup.settings[0].slack_user.clone();
        let mut version = 1;
        let mut at = utc(2026, 12, 16, 10, 0);
        let mut welcomes = 0;
        // Turning nudges off and on again over and over.
        for _ in 0..8 {
            for on in [false, true] {
                setup.settings[0]
                    .apply(
                        NudgeChange {
                            slack_user: member.clone(),
                            on,
                            time_zone: "UTC".to_owned(),
                            quiet: QuietHours::default(),
                        },
                        version,
                        at,
                    )
                    .unwrap();
                version += 1;
            }
            welcomes += setup.send(at + TimeDelta::minutes(1)).len();
            at += TimeDelta::minutes(30);
        }
        assert_eq!(welcomes, MAX_NUDGES_PER_DAY);
    }

    #[test]
    fn should_not_take_an_explanation_for_a_new_turn() {
        let mut setup = Setup::new();
        setup
            .settings
            .push(on("ana", "U0ANA", utc(2026, 12, 16, 9, 0)));
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.expectations.push(e7(day(2027, 1, 15)));
        let mut at = utc(2026, 12, 17, 13, 0);
        for (number, movement) in [
            Move::Agree,
            Move::Deliver {
                note: Some("Shipped in the 7.1 build.".to_owned()),
            },
        ]
        .into_iter()
        .enumerate()
        {
            setup.expectations[0]
                .apply(
                    movement,
                    &login("bruno"),
                    number as u64 + 1,
                    &NO_CONTEXT,
                    at,
                )
                .unwrap();
            at += TimeDelta::minutes(5);
        }
        // It waits on ana to confirm.
        assert_eq!(setup.send(at), vec![(NudgeKind::Arrived, "E-7".to_owned())]);
        setup.expectations[0]
            .apply(
                Move::Explain {
                    note: "It waited on the SDK release.".to_owned(),
                    because: None,
                },
                &login("bruno"),
                3,
                &NO_CONTEXT,
                at + TimeDelta::minutes(5),
            )
            .unwrap();
        assert_eq!(setup.send(at + TimeDelta::minutes(10)), vec![]);
    }

    #[test]
    fn should_leave_out_the_text_when_the_detail_is_brief() {
        let mut setup = Setup::new();
        setup.send(utc(2026, 12, 16, 10, 0));
        setup.expectations.push(e7(day(2027, 1, 15)));
        let full = setup.plan_with(utc(2026, 12, 17, 13, 0), Detail::Full, 10);
        let brief = setup.plan_with(utc(2026, 12, 17, 13, 0), Detail::Brief, 10);
        assert!(full[0].text.contains("Post-quantum identity registration"));
        assert!(!brief[0].text.contains("Post-quantum"));
        assert!(brief[0].text.contains("E-7"));
    }
}
