//! Nudges: a direct message in the team's Slack when an expectation or a
//! question lands on someone, and again while it waits on them as its date
//! nears and when it passes.
//!
//! - This module: a person's settings ([`NudgeSettings`]), the record of
//!   each nudge the service sent or tried to send ([`NudgeRecord`]), and how
//!   a send ended ([`Outcome`]).
//! - [`plan`]: which nudges are due now. Never twice for one thing, never
//!   in someone's quiet hours, never more than
//!   [`MAX_NUDGES_PER_DAY`](crate::limits::MAX_NUDGES_PER_DAY) a day, and
//!   nothing about what happened before they turned nudges on.
//! - [`message`]: the wording of every message.
//!
//! Only the team's service sends nudges, and only about expectations and
//! questions, which live only there. Nothing of a restricted decision is
//! ever in one.

use chrono::{DateTime, Datelike, NaiveDateTime, Utc, Weekday};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{ExpectationId, Login, QuestionId, SlackUserId};
use crate::limits::{
    MAX_FAILURE_CHARS, MAX_NUDGE_ATTEMPTS, MAX_TIME_ZONE_CHARS, NUDGE_RETRY_MINUTES,
};
use crate::validate::{Problem, Problems};

pub mod message;
pub mod plan;
#[cfg(test)]
mod wire;

pub use message::Detail;
pub use plan::{PlanOptions, Planned, UtcOnly, World, Zones, plan, welcome_key};

/// The time zone a person has until they pick one.
pub const DEFAULT_TIME_ZONE: &str = "UTC";

/// How one person wants to be nudged. Each person sets their own; an admin
/// can link someone's Slack account on the service's own command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NudgeSettings {
    /// Whose settings these are.
    pub login: Login,
    /// Their Slack member ID. Nothing is sent without one.
    pub slack_user: Option<SlackUserId>,
    /// True while they want nudges. Turning it off stops every nudge at
    /// once.
    pub on: bool,
    /// Their time zone, as an IANA name such as `Europe/Berlin`. Quiet
    /// hours are in this zone. A name the service does not know counts as
    /// UTC.
    pub time_zone: String,
    /// When nothing is sent.
    pub quiet: QuietHours,
    /// Since when nudges have been on for this Slack account. Nothing that
    /// happened before is nudged about. `None` while they are off.
    pub since: Option<DateTime<Utc>>,
    /// Why the last nudge could not reach them, in one sentence, until
    /// the settings change or a nudge gets through.
    pub problem: Option<String>,
    /// Goes up by one with every change a person makes. A change names
    /// the version it was made against.
    pub version: u64,
    /// When a person last changed them. `None` until then.
    pub updated_at: Option<DateTime<Utc>>,
}

/// The hours of the day, in a person's own time zone, when no nudge is
/// sent to them. What falls due then waits until they are over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuietHours {
    /// The hour quiet starts, 0 to 23: 19 is from 19:00.
    pub from: u8,
    /// The hour quiet ends, 0 to 23: 9 is until 09:00. The same as `from`
    /// means no quiet hours.
    pub to: u8,
    /// True when Saturdays and Sundays are quiet all day.
    pub weekends: bool,
}

impl Default for QuietHours {
    fn default() -> Self {
        Self {
            from: 19,
            to: 9,
            weekends: true,
        }
    }
}

impl QuietHours {
    /// True when `local`, a time in the person's own zone, is quiet.
    pub fn is_quiet(&self, local: NaiveDateTime) -> bool {
        if self.weekends && matches!(local.weekday(), Weekday::Sat | Weekday::Sun) {
            return true;
        }
        let hour = u8::try_from(chrono::Timelike::hour(&local)).unwrap_or(0);
        match self.from.cmp(&self.to) {
            std::cmp::Ordering::Equal => false,
            // Within one day, as from 12 to 14.
            std::cmp::Ordering::Less => hour >= self.from && hour < self.to,
            // Across midnight, as from 19 to 9.
            std::cmp::Ordering::Greater => hour >= self.from || hour < self.to,
        }
    }

    /// The quiet hours in words: "19:00 to 09:00, and at weekends".
    pub fn describe(&self) -> String {
        let hours = if self.from == self.to {
            "none at night".to_owned()
        } else {
            format!("{:02}:00 to {:02}:00", self.from, self.to)
        };
        if self.weekends {
            format!("{hours}, and at weekends")
        } else {
            hours
        }
    }
}

/// What a person sends to change their settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NudgeChange {
    /// Their Slack member ID, or `None` to unlink it.
    pub slack_user: Option<SlackUserId>,
    /// True to get nudges. Needs a Slack member ID.
    pub on: bool,
    /// Their time zone, as an IANA name such as `Europe/Berlin`.
    pub time_zone: String,
    /// When nothing is sent.
    pub quiet: QuietHours,
}

/// Why a change to someone's settings was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NudgeError {
    /// The settings changed since they were read.
    #[error(
        "the settings have changed since they were read: they are at version {actual}, not {expected}"
    )]
    VersionConflict {
        /// The version the change was made against.
        expected: u64,
        /// The version they are at now.
        actual: u64,
    },
    /// What was sent is not usable.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
}

impl NudgeSettings {
    /// The settings of someone who never set any: no Slack account, off,
    /// UTC, quiet from 19:00 to 09:00 and at weekends.
    pub fn new(login: Login) -> Self {
        Self {
            login,
            slack_user: None,
            on: false,
            time_zone: DEFAULT_TIME_ZONE.to_owned(),
            quiet: QuietHours::default(),
            since: None,
            problem: None,
            version: 0,
            updated_at: None,
        }
    }

    /// True when nudges can go to them: on, with a Slack account.
    pub fn reachable(&self) -> Option<&SlackUserId> {
        self.slack_user.as_ref().filter(|_| self.on)
    }

    /// Applies a person's change, made against `expected_version`. Turning
    /// nudges on, or linking another Slack account while they are on,
    /// starts them afresh: nothing before `now` is nudged about, and a
    /// welcome goes to the account. A change clears the problem noted.
    /// Any time zone that reads as a name is taken: see
    /// [`NudgeSettings::apply_in`].
    pub fn apply(
        &mut self,
        change: NudgeChange,
        expected_version: u64,
        now: DateTime<Utc>,
    ) -> Result<(), NudgeError> {
        self.apply_in(change, expected_version, &UtcOnly, now)
    }

    /// [`NudgeSettings::apply`], refusing a time zone that `zones` does not
    /// know, so that quiet hours are never quietly kept in UTC instead.
    pub fn apply_in(
        &mut self,
        change: NudgeChange,
        expected_version: u64,
        zones: &dyn Zones,
        now: DateTime<Utc>,
    ) -> Result<(), NudgeError> {
        if expected_version != self.version {
            return Err(NudgeError::VersionConflict {
                expected: expected_version,
                actual: self.version,
            });
        }
        let problems = change.problems_in(zones, now);
        if !problems.is_empty() {
            return Err(NudgeError::Invalid(problems));
        }
        let fresh = change.on && (!self.on || change.slack_user != self.slack_user);
        self.since = match (change.on, fresh) {
            (false, _) => None,
            (true, true) => Some(now),
            (true, false) => self.since.or(Some(now)),
        };
        self.slack_user = change.slack_user;
        self.on = change.on;
        self.time_zone = change.time_zone.trim().to_owned();
        self.quiet = change.quiet;
        self.problem = None;
        self.version += 1;
        self.updated_at = Some(now);
        Ok(())
    }

    /// Links a Slack account and turns nudges on, as an admin does on the
    /// service's command line. The rest of the settings stay. The person
    /// can turn them off.
    pub fn link(&mut self, slack_user: SlackUserId, now: DateTime<Utc>) {
        if !(self.on && self.slack_user.as_ref() == Some(&slack_user)) {
            self.since = Some(now);
        }
        self.slack_user = Some(slack_user);
        self.on = true;
        self.problem = None;
        self.version += 1;
        self.updated_at = Some(now);
    }

    /// Unlinks the Slack account and turns nudges off.
    pub fn unlink(&mut self, now: DateTime<Utc>) {
        self.slack_user = None;
        self.on = false;
        self.since = None;
        self.problem = None;
        self.version += 1;
        self.updated_at = Some(now);
    }
}

impl NudgeChange {
    /// Everything wrong with the change: a time zone that is not an IANA
    /// name, an hour that is not one of the day's, or nudges on without a
    /// Slack account.
    pub fn problems(&self) -> Vec<Problem> {
        self.problems_in(&UtcOnly, DateTime::UNIX_EPOCH)
    }

    /// [`NudgeChange::problems`], and a time zone that `zones` does not
    /// know at `now`.
    pub fn problems_in(&self, zones: &dyn Zones, now: DateTime<Utc>) -> Vec<Problem> {
        let mut problems = Problems::default();
        let zone = self.time_zone.trim();
        if !is_time_zone(zone) {
            problems.add(
                "timeZone",
                "The time zone must be a name such as Europe/Berlin or UTC.",
            );
        } else if zones.offset(zone, now).is_none() {
            problems.add(
                "timeZone",
                format!("There is no time zone named {zone}. Use a name such as Europe/Berlin, with its capitals."),
            );
        }
        if self.quiet.from > 23 {
            problems.add("quiet.from", "Quiet hours start at an hour from 0 to 23.");
        }
        if self.quiet.to > 23 {
            problems.add("quiet.to", "Quiet hours end at an hour from 0 to 23.");
        }
        if self.on && self.slack_user.is_none() {
            problems.add(
                "slackUser",
                "Give your Slack member ID to get nudges in Slack.",
            );
        }
        problems.into_vec()
    }
}

/// True when `text` reads as an IANA time zone name: `UTC`, or parts such
/// as `America/Argentina/Buenos_Aires` and `Etc/GMT+3`. Whether the zone
/// exists is the service's to know.
pub fn is_time_zone(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= MAX_TIME_ZONE_CHARS
        && text.split('/').all(|part| {
            part.chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
        })
}

/// What a nudge is about. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Subject {
    /// An expectation.
    Expectation {
        /// That expectation.
        expectation: ExpectationId,
    },
    /// A question.
    Question {
        /// That question.
        question: QuestionId,
    },
}

impl Subject {
    /// The id it names, such as `E-7`.
    pub fn id(&self) -> &str {
        match self {
            Subject::Expectation { expectation } => expectation.as_str(),
            Subject::Question { question } => question.as_str(),
        }
    }
}

/// Why a nudge was sent.
// No doc comments on the variants: see `Level`. The meaning of each is in
// `NudgeKind::label` and in `plan`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NudgeKind {
    Welcome,
    Arrived,
    AnswerOverdue,
    DueSoon,
    Overdue,
}

impl NudgeKind {
    /// The words shown to people, beside a nudge in their settings.
    pub fn label(self) -> &'static str {
        match self {
            NudgeKind::Welcome => "Welcome",
            NudgeKind::Arrived => "Waits on you",
            NudgeKind::AnswerOverdue => "Answer overdue",
            NudgeKind::DueSoon => "Due soon",
            NudgeKind::Overdue => "Late",
        }
    }

    /// The short name used in a nudge's key and in the log.
    pub fn key(self) -> &'static str {
        match self {
            NudgeKind::Welcome => "welcome",
            NudgeKind::Arrived => "arrived",
            NudgeKind::AnswerOverdue => "answerOverdue",
            NudgeKind::DueSoon => "dueSoon",
            NudgeKind::Overdue => "overdue",
        }
    }
}

/// Where one nudge stands.
// No doc comments on the variants: see `Level`. The meaning of each is in
// `NudgeState::label` and `NudgeRecord::finish`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NudgeState {
    Sending,
    Sent,
    Failed,
    Unreachable,
    Unknown,
}

impl NudgeState {
    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            NudgeState::Sending => "Sending",
            NudgeState::Sent => "Sent",
            NudgeState::Failed => "Not sent",
            NudgeState::Unreachable => "Slack could not reach you",
            NudgeState::Unknown => "May have been sent",
        }
    }
}

/// One nudge the service sent, or set out to send. Kept so that nothing
/// is ever sent twice: a nudge is noted as sending before it goes, and
/// one whose fate is unknown is never tried again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NudgeRecord {
    /// What makes it this nudge and no other, such as
    /// `E-7:arrived:bruno:2027-01-04T09:12:00Z`.
    pub key: String,
    /// Who it is for.
    pub to: Login,
    /// Why it is sent.
    pub kind: NudgeKind,
    /// What it is about. `None` for a welcome.
    pub about: Option<Subject>,
    /// Where it stands.
    pub state: NudgeState,
    /// The keys of other nudges this one stood for: due at the same time,
    /// about the same thing, so sent as one message.
    #[serde(default)]
    pub covers: Vec<String>,
    /// When it was last set out to be sent.
    pub claimed_at: DateTime<Utc>,
    /// When the last try ended.
    pub finished_at: Option<DateTime<Utc>>,
    /// How many times it was set out to be sent.
    pub attempts: u32,
    /// Why the last try failed, in one sentence.
    pub reason: Option<String>,
}

/// How a try to send a nudge ended, as the service tells the register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Slack took the message.
    Sent,
    /// Slack cannot reach this person: the member ID is wrong, the account
    /// is gone, or the app may not message them. Not tried again; their
    /// settings show why.
    Unreachable {
        /// Why, as Slack said it.
        reason: String,
    },
    /// Slack clearly did not take it. Tried again later, up to
    /// [`MAX_NUDGE_ATTEMPTS`] times in all.
    Failed {
        /// Why, as Slack said it.
        reason: String,
    },
    /// It may have gone through: no clear answer came back. Never tried
    /// again, so it is never sent twice.
    Unknown {
        /// What happened.
        reason: String,
    },
    /// Nothing was sent, and it is not this nudge's fault: the service's
    /// token, Slack's rate limit, Slack out of reach. The try is given back
    /// as if it had never been made, and the nudge comes again on a later
    /// pass while it is still due.
    Released,
}

impl NudgeRecord {
    /// True once nothing more will happen to it, so its key and the keys
    /// it covers are never sent again: sent, unreachable, of unknown fate,
    /// failed too often, or still being sent.
    pub fn is_settled(&self) -> bool {
        match self.state {
            NudgeState::Sending
            | NudgeState::Sent
            | NudgeState::Unreachable
            | NudgeState::Unknown => true,
            NudgeState::Failed => self.attempts >= MAX_NUDGE_ATTEMPTS,
        }
    }

    /// True when it failed, may be tried again, and has waited long enough
    /// since the last try.
    pub fn may_retry(&self, now: DateTime<Utc>) -> bool {
        self.state == NudgeState::Failed
            && self.attempts < MAX_NUDGE_ATTEMPTS
            && self
                .finished_at
                .is_none_or(|at| now - at >= chrono::TimeDelta::minutes(NUDGE_RETRY_MINUTES))
    }

    /// True when it went out, or may have: it counts against the day's
    /// cap.
    pub fn went_out(&self) -> bool {
        matches!(
            self.state,
            NudgeState::Sending | NudgeState::Sent | NudgeState::Unknown
        )
    }

    /// Notes how the try ended. A released try is taken back: the record
    /// is as it was after the try before, a failure that waits the usual
    /// time from now, or, when this was the first try, nothing at all
    /// ([`NudgeRecord::is_forgotten`]), and the store removes it.
    pub fn finish(&mut self, outcome: &Outcome, now: DateTime<Utc>) {
        self.finished_at = Some(now);
        let (state, reason) = match outcome {
            Outcome::Sent => (NudgeState::Sent, None),
            Outcome::Unreachable { reason } => (NudgeState::Unreachable, Some(reason.as_str())),
            Outcome::Failed { reason } => (NudgeState::Failed, Some(reason.as_str())),
            Outcome::Unknown { reason } => (NudgeState::Unknown, Some(reason.as_str())),
            Outcome::Released => {
                self.attempts = self.attempts.saturating_sub(1);
                (NudgeState::Failed, Some(RELEASED_REASON))
            }
        };
        self.state = state;
        self.reason = reason.map(|reason| reason.chars().take(MAX_FAILURE_CHARS).collect());
    }

    /// True when a released first try left nothing to keep: the store
    /// forgets the nudge, and it comes again while it is due.
    pub fn is_forgotten(&self) -> bool {
        self.attempts == 0
    }

    /// Notes that the service stopped while this nudge was being sent. It
    /// may have gone out, so it stays done with, and says so. Answers true
    /// when it was being sent.
    pub fn interrupted(&mut self, now: DateTime<Utc>) -> bool {
        if self.state != NudgeState::Sending {
            return false;
        }
        self.state = NudgeState::Unknown;
        self.finished_at = Some(now);
        self.reason = Some(INTERRUPTED_REASON.to_owned());
        true
    }
}

/// Why a retry waits again after its try was given back.
pub const RELEASED_REASON: &str = "Slack could not be asked; it is tried again later.";

/// Why a nudge that was being sent when the service stopped is not sent
/// again.
pub const INTERRUPTED_REASON: &str =
    "The service stopped while sending it, so it may have gone out.";

impl NudgeSettings {
    /// Notes what a finished try says about reaching this person: why Slack
    /// cannot, or that it can again. A try set out before the person last
    /// changed their settings says nothing about the settings they have
    /// now, and changes nothing. Answers true when the settings changed;
    /// that is a machine's observation and does not raise the version.
    pub fn note(&mut self, record: &NudgeRecord, outcome: &Outcome) -> bool {
        if self.updated_at.is_some_and(|at| at > record.claimed_at) {
            return false;
        }
        let problem = match outcome {
            Outcome::Unreachable { reason } => {
                Some(unreachable_problem(self.slack_user.as_ref(), reason))
            }
            Outcome::Sent => None,
            Outcome::Failed { .. } | Outcome::Unknown { .. } | Outcome::Released => {
                return false;
            }
        };
        if problem == self.problem {
            return false;
        }
        self.problem = problem;
        true
    }
}

/// The sentence a person's settings show when Slack cannot reach them.
pub fn unreachable_problem(slack_user: Option<&SlackUserId>, reason: &str) -> String {
    let who = slack_user.map_or_else(|| "your account".to_owned(), ToString::to_string);
    let reason: String = reason.chars().take(200).collect();
    format!(
        "Slack could not deliver a nudge to {who} ({reason}). Check the member ID, and that the app may send you messages."
    )
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;
    use crate::testing::login;

    /// That time, in UTC.
    pub(crate) fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
            .unwrap()
    }

    pub(crate) fn slack(text: &str) -> SlackUserId {
        SlackUserId::parse(text).unwrap()
    }

    /// Settings with nudges on since `since`, quiet from 19:00 to 09:00
    /// and at weekends, in UTC.
    pub(crate) fn on(who: &str, member: &str, since: DateTime<Utc>) -> NudgeSettings {
        let mut settings = NudgeSettings::new(login(who));
        settings
            .apply(
                NudgeChange {
                    slack_user: Some(slack(member)),
                    on: true,
                    time_zone: "UTC".to_owned(),
                    quiet: QuietHours::default(),
                },
                0,
                since,
            )
            .unwrap();
        settings
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use pretty_assertions::assert_eq;

    use super::testing::*;
    use super::*;
    use crate::testing::login;

    fn local(day: u32, hour: u32) -> NaiveDateTime {
        // December 2026: the 14th is a Monday, the 19th a Saturday.
        NaiveDate::from_ymd_opt(2026, 12, day)
            .unwrap()
            .and_hms_opt(hour, 30, 0)
            .unwrap()
    }

    #[test]
    fn should_keep_quiet_at_night_across_midnight_and_at_weekends() {
        let quiet = QuietHours::default();
        assert!(!quiet.is_quiet(local(14, 9)));
        assert!(!quiet.is_quiet(local(14, 18)));
        assert!(quiet.is_quiet(local(14, 19)));
        assert!(quiet.is_quiet(local(14, 23)));
        assert!(quiet.is_quiet(local(15, 0)));
        assert!(quiet.is_quiet(local(15, 8)));
        assert!(quiet.is_quiet(local(19, 12)));
        assert!(quiet.is_quiet(local(20, 12)));
        assert!(!quiet.is_quiet(local(21, 12)));

        let lunch = QuietHours {
            from: 12,
            to: 14,
            weekends: false,
        };
        assert!(!lunch.is_quiet(local(14, 11)));
        assert!(lunch.is_quiet(local(14, 12)));
        assert!(lunch.is_quiet(local(14, 13)));
        assert!(!lunch.is_quiet(local(14, 14)));
        assert!(!lunch.is_quiet(local(19, 10)));

        let never = QuietHours {
            from: 0,
            to: 0,
            weekends: false,
        };
        for hour in 0..24 {
            assert!(!never.is_quiet(local(19, hour)), "{hour}");
        }
        assert_eq!(
            QuietHours::default().describe(),
            "19:00 to 09:00, and at weekends"
        );
        assert_eq!(never.describe(), "none at night");
    }

    #[test]
    fn should_start_afresh_when_nudges_are_turned_on_or_another_account_is_linked() {
        let start = utc(2026, 12, 14, 10, 0);
        let mut settings = on("bruno", "U012AB3CD", start);
        assert_eq!(settings.since, Some(start));
        assert_eq!(settings.version, 1);
        assert_eq!(settings.reachable(), Some(&slack("U012AB3CD")));

        // Changing only the hours keeps the start.
        let later = utc(2026, 12, 15, 10, 0);
        let mut change = NudgeChange {
            slack_user: Some(slack("U012AB3CD")),
            on: true,
            time_zone: " Europe/Berlin ".to_owned(),
            quiet: QuietHours {
                from: 20,
                to: 8,
                weekends: false,
            },
        };
        settings.apply(change.clone(), 1, later).unwrap();
        assert_eq!(settings.since, Some(start));
        assert_eq!(settings.time_zone, "Europe/Berlin");
        assert_eq!(settings.version, 2);

        // Another account starts again.
        change.slack_user = Some(slack("U099ZZ"));
        settings.apply(change.clone(), 2, later).unwrap();
        assert_eq!(settings.since, Some(later));

        // Off forgets the start; on again starts afresh.
        change.on = false;
        settings.apply(change.clone(), 3, later).unwrap();
        assert_eq!(settings.since, None);
        assert_eq!(settings.reachable(), None);
        let again = utc(2026, 12, 16, 10, 0);
        change.on = true;
        settings.apply(change, 4, again).unwrap();
        assert_eq!(settings.since, Some(again));
    }

    #[test]
    fn should_refuse_a_stale_change_and_a_change_that_is_not_usable() {
        let now = utc(2026, 12, 14, 10, 0);
        let mut settings = on("bruno", "U012AB3CD", now);
        let change = NudgeChange {
            slack_user: None,
            on: true,
            time_zone: "Mars/Olympus Mons".to_owned(),
            quiet: QuietHours {
                from: 24,
                to: 25,
                weekends: true,
            },
        };
        assert_eq!(
            settings.apply(change.clone(), 0, now),
            Err(NudgeError::VersionConflict {
                expected: 0,
                actual: 1
            })
        );
        let Err(NudgeError::Invalid(problems)) = settings.apply(change, 1, now) else {
            panic!("an unusable change was taken");
        };
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(
            fields,
            vec!["timeZone", "quiet.from", "quiet.to", "slackUser"]
        );
        assert_eq!(settings.version, 1);
    }

    #[test]
    fn should_read_only_iana_names_as_time_zones() {
        for good in [
            "UTC",
            "Europe/Berlin",
            "America/Argentina/Buenos_Aires",
            "Etc/GMT+3",
            "America/Port-au-Prince",
        ] {
            assert!(is_time_zone(good), "{good}");
        }
        for bad in [
            "",
            "/Europe",
            "Europe/",
            "Europe//Berlin",
            "+02:00",
            "Europe/Berlin Mitte",
            "../etc",
        ] {
            assert!(!is_time_zone(bad), "{bad}");
        }
    }

    #[test]
    fn should_link_and_unlink_as_an_admin_would() {
        let now = utc(2026, 12, 14, 10, 0);
        let mut settings = NudgeSettings::new(login("carla"));
        settings.link(slack("U0CARLA"), now);
        assert_eq!(settings.reachable(), Some(&slack("U0CARLA")));
        assert_eq!(settings.since, Some(now));
        settings.problem = Some("x".to_owned());
        settings.unlink(now);
        assert_eq!(settings.slack_user, None);
        assert!(!settings.on);
        assert_eq!(settings.problem, None);
        assert_eq!(settings.version, 2);
    }

    #[test]
    fn should_never_send_again_what_went_out_or_may_have() {
        let now = utc(2026, 12, 14, 10, 0);
        let mut record = NudgeRecord {
            key: "E-7:arrived:bruno:x".to_owned(),
            to: login("bruno"),
            kind: NudgeKind::Arrived,
            about: None,
            state: NudgeState::Sending,
            covers: Vec::new(),
            claimed_at: now,
            finished_at: None,
            attempts: 1,
            reason: None,
        };
        assert!(record.is_settled());
        assert!(record.went_out());

        record.finish(
            &Outcome::Failed {
                reason: "msg_blocks_too_long".to_owned(),
            },
            now,
        );
        assert_eq!(record.state, NudgeState::Failed);
        assert!(!record.is_settled());
        assert!(!record.went_out());
        assert!(!record.may_retry(now));
        assert!(record.may_retry(now + chrono::TimeDelta::minutes(NUDGE_RETRY_MINUTES)));
        record.attempts = MAX_NUDGE_ATTEMPTS;
        assert!(record.is_settled());
        assert!(!record.may_retry(now + chrono::TimeDelta::hours(1)));

        record.finish(
            &Outcome::Unreachable {
                reason: "user_not_found".to_owned(),
            },
            now,
        );
        assert_eq!(record.state, NudgeState::Unreachable);
        assert!(record.is_settled());
        record.finish(
            &Outcome::Unknown {
                reason: "no answer".to_owned(),
            },
            now,
        );
        assert_eq!(record.state, NudgeState::Unknown);
        assert!(record.is_settled());
        assert!(record.went_out());
        record.finish(&Outcome::Sent, now);
        assert_eq!(record.state, NudgeState::Sent);
        assert_eq!(record.reason, None);
    }

    fn sending(attempts: u32, at: DateTime<Utc>) -> NudgeRecord {
        NudgeRecord {
            key: "Q-3:arrived:bruno:x".to_owned(),
            to: login("bruno"),
            kind: NudgeKind::Arrived,
            about: None,
            state: NudgeState::Sending,
            covers: Vec::new(),
            claimed_at: at,
            finished_at: None,
            attempts,
            reason: None,
        }
    }

    #[test]
    fn should_take_back_a_released_try_and_keep_the_ones_before() {
        let now = utc(2026, 12, 14, 10, 0);
        // A first try given back leaves nothing to keep.
        let mut first = sending(1, now);
        first.finish(&Outcome::Released, now);
        assert!(first.is_forgotten());
        // A retry given back is a failure again, with its earlier tries,
        // and waits the usual time from now.
        let mut retry = sending(2, now);
        retry.finish(&Outcome::Released, now);
        assert!(!retry.is_forgotten());
        assert_eq!((retry.state, retry.attempts), (NudgeState::Failed, 1));
        assert!(!retry.may_retry(now + chrono::TimeDelta::minutes(5)));
        assert!(retry.may_retry(now + chrono::TimeDelta::minutes(NUDGE_RETRY_MINUTES)));
    }

    #[test]
    fn should_show_a_nudge_cut_off_by_a_stop_as_one_that_may_have_gone() {
        let now = utc(2026, 12, 14, 10, 0);
        let mut cut = sending(1, now);
        assert!(cut.interrupted(now));
        assert_eq!(cut.state, NudgeState::Unknown);
        assert!(cut.is_settled());
        assert_eq!(cut.reason.as_deref(), Some(INTERRUPTED_REASON));
        let mut sent = sending(1, now);
        sent.finish(&Outcome::Sent, now);
        assert!(!sent.interrupted(now));
        assert_eq!(sent.state, NudgeState::Sent);
    }

    #[test]
    fn should_note_why_slack_cannot_reach_someone_only_for_the_settings_they_have() {
        let start = utc(2026, 12, 14, 10, 0);
        let mut settings = on("bruno", "U012AB3CD", start);
        let claimed = sending(1, start + chrono::TimeDelta::hours(1));
        let refused = Outcome::Unreachable {
            reason: "user_not_found".to_owned(),
        };
        assert!(settings.note(&claimed, &refused));
        assert!(settings.problem.as_deref().unwrap().contains("U012AB3CD"));
        assert_eq!(settings.version, 1);
        assert!(!settings.note(&claimed, &refused));
        assert!(settings.note(&claimed, &Outcome::Sent));
        assert_eq!(settings.problem, None);
        // A try set out before the person changed their settings says
        // nothing about the account they have now.
        let mut change = NudgeChange {
            slack_user: Some(slack("U099ZZ")),
            on: true,
            time_zone: "UTC".to_owned(),
            quiet: QuietHours::default(),
        };
        settings
            .apply(change.clone(), 1, start + chrono::TimeDelta::hours(2))
            .unwrap();
        assert!(!settings.note(&claimed, &refused));
        assert_eq!(settings.problem, None);
        // A zone the service does not know is refused, not kept as UTC.
        struct OnlyBerlin;
        impl Zones for OnlyBerlin {
            fn offset(&self, zone: &str, _: DateTime<Utc>) -> Option<chrono::FixedOffset> {
                (zone == "Europe/Berlin")
                    .then(|| chrono::FixedOffset::east_opt(3600))
                    .flatten()
            }
        }
        change.time_zone = "europe/berlin".to_owned();
        let Err(NudgeError::Invalid(problems)) = settings.apply_in(change, 2, &OnlyBerlin, start)
        else {
            panic!("an unknown zone was taken");
        };
        assert_eq!(problems[0].field, "timeZone");
        assert!(
            problems[0]
                .message
                .contains("no time zone named europe/berlin")
        );
    }

    #[test]
    fn should_say_why_slack_could_not_reach_someone() {
        assert_eq!(
            unreachable_problem(Some(&slack("U012AB3CD")), "user_not_found"),
            "Slack could not deliver a nudge to U012AB3CD (user_not_found). Check the member ID, and that the app may send you messages."
        );
    }
}
