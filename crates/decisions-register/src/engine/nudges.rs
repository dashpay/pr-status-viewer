//! Slack nudges: each person's settings, and the nudges the team's service
//! sends.
//!
//! Every rule is core's: what a person may set ([`NudgeSettings::apply`]),
//! which nudges are due ([`plan`]) and how a try ends
//! ([`NudgeRecord::finish`]). The engine loads what those rules look at
//! (everyone's settings, who is on the list, the expectations and the
//! questions, the recent nudges), keeps what core planned before anything
//! is sent, and notes how each try ended.
//!
//! Nudges live only in the team's register: they are about expectations
//! and questions, which live only there, and a restricted store on one
//! computer refuses every call here. Nothing in this module sends
//! anything; the service does, and reports back.
//!
//! [`NudgeRecord::finish`]: decisions_core::nudge::NudgeRecord::finish

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::api::{ApiError, ErrorCode, NudgeSettingsView, PutNudgeSettingsRequest};
use decisions_core::ids::{Login, SlackUserId, StoreKind};
use decisions_core::limits::{MAX_NUDGES_SHOWN, NUDGE_STALE_HOURS};
use decisions_core::nudge::{
    NudgeSettings, Outcome, PlanOptions, Planned, UtcOnly, World, Zones, plan, welcome_key,
};
use decisions_core::port::{self, Endpoint};
use rusqlite::Connection;

use super::{Caller, Register};
use crate::fail::{Fail, Run};
use crate::rows;

/// The time zones a person's settings may name, as the service set them.
/// Until it does, any name of the right form is taken.
#[derive(Default)]
pub(crate) struct TimeZones(Mutex<Option<Arc<dyn Zones + Send + Sync>>>);

impl std::fmt::Debug for TimeZones {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TimeZones")
    }
}

/// A person's settings, or the defaults when they never set any.
fn settings_of(conn: &Connection, login: &Login) -> Run<NudgeSettings> {
    Ok(rows::nudge_settings(conn, login)?.unwrap_or_else(|| NudgeSettings::new(login.clone())))
}

/// The settings of someone on the list, for the operator: refused for
/// anyone else, so nobody off the list is ever linked.
fn listed_settings(conn: &Connection, login: &Login) -> Run<NudgeSettings> {
    let Some(person) = rows::person(conn, login)? else {
        return Err(Fail::not_found(format!("person {login} on the list")));
    };
    settings_of(conn, &person.login)
}

impl Register {
    /// Refuses a call about nudges on a restricted local register.
    fn nudges_are_the_teams(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "Nudges are sent by the team's register, not from one computer.",
            )),
        }
    }

    /// Notes whether the service behind this register sends nudges: true
    /// once it is set up with a Slack token. A person's settings say so.
    pub fn set_nudge_delivery(&self, on: bool) {
        self.nudge_delivery.store(on, Ordering::Relaxed);
    }

    /// True when the service behind this register sends nudges.
    pub fn nudge_delivery(&self) -> bool {
        self.nudge_delivery.load(Ordering::Relaxed)
    }

    /// Sets the time zones a person's settings may name: a change that
    /// names one they do not know is refused, rather than its quiet hours
    /// quietly kept in UTC. The service sets the zone database it plans
    /// with.
    pub fn set_time_zones(&self, zones: Arc<dyn Zones + Send + Sync>) {
        *self
            .time_zones
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(zones);
    }

    fn time_zones(&self) -> Arc<dyn Zones + Send + Sync> {
        self.time_zones
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| Arc::new(UtcOnly))
    }

    fn nudge_view(&self, conn: &Connection, login: &Login) -> Run<NudgeSettingsView> {
        Ok(NudgeSettingsView {
            settings: settings_of(conn, login)?,
            delivery: self.nudge_delivery(),
            recent: rows::nudges_of(conn, login, MAX_NUDGES_SHOWN)?,
        })
    }

    /// The caller's own nudge settings, whether the service sends nudges,
    /// and what it last set out to send them.
    pub fn read_nudge_settings(&self, caller: &Caller) -> Result<NudgeSettingsView, ApiError> {
        caller.gate(port::ReadNudgeSettings::NAME)?;
        self.nudges_are_the_teams()?;
        self.plain_read(|conn| self.nudge_view(conn, &caller.login))
    }

    /// Changes the caller's own nudge settings, made against the version
    /// they read.
    pub fn put_nudge_settings(
        &self,
        caller: &Caller,
        request: PutNudgeSettingsRequest,
        now: DateTime<Utc>,
    ) -> Result<NudgeSettingsView, ApiError> {
        caller.gate(port::PutNudgeSettings::NAME)?;
        self.nudges_are_the_teams()?;
        let zones = self.time_zones();
        self.plain_write(|conn| {
            let mut settings = settings_of(conn, &caller.login)?;
            settings
                .apply_in(request.change, request.expected_version, &*zones, now)
                .map_err(ApiError::from)?;
            rows::put_nudge_settings(conn, &settings)?;
            self.nudge_view(conn, &caller.login)
        })
    }

    // ------------------------------------------------------------------
    // For the service's sender. These are not calls of the contract: no
    // caller makes them.

    /// The nudges due now, by core's rules, each kept as "sending" before
    /// it is returned: whatever happens to the service next, none of them
    /// is set out again. Hand each back with [`Register::finish_nudge`].
    pub fn claim_nudges(
        &self,
        options: &PlanOptions<'_>,
        now: DateTime<Utc>,
    ) -> Result<Vec<Planned>, ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_write(|conn| {
            let settings = rows::all_nudge_settings(conn)?;
            if !settings.iter().any(|one| one.reachable().is_some()) {
                return Ok(Vec::new());
            }
            let people: Vec<Login> = rows::people(conn)?
                .into_iter()
                .map(|person| person.login)
                .collect();
            let expectations = rows::load_expectations(conn)?;
            let questions = rows::load_questions(conn)?;
            let mut records =
                rows::nudges_since(conn, now - TimeDelta::hours(NUDGE_STALE_HOURS + 24))?;
            // A welcome never goes stale, so each one's record is read
            // however old it is: none is ever sent twice.
            for key in settings.iter().filter_map(welcome_key) {
                if !records.iter().any(|record| record.key == key)
                    && let Some(record) = rows::nudge(conn, &key)?
                {
                    records.push(record);
                }
            }
            let planned = plan(
                &World {
                    settings: &settings,
                    people: &people,
                    expectations: &expectations,
                    questions: &questions,
                    records: &records,
                },
                options,
                now,
            );
            for nudge in &planned {
                rows::put_nudge(conn, &nudge.record)?;
            }
            Ok(planned)
        })
    }

    /// Notes how the try to send the nudge `key` ended, by core's rules: a
    /// released first try is forgotten, a released retry waits again, and
    /// the person's settings show why Slack cannot reach them, or stop
    /// showing it once a nudge gets through.
    pub fn finish_nudge(
        &self,
        key: &str,
        outcome: &Outcome,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_write(|conn| {
            let Some(mut record) = rows::nudge(conn, key)? else {
                return Err(Fail::not_found(format!("nudge {key}")));
            };
            record.finish(outcome, now);
            if record.is_forgotten() {
                return rows::delete_nudge(conn, key);
            }
            rows::put_nudge(conn, &record)?;
            // What a machine observes does not raise the settings' version.
            if let Some(mut settings) = rows::nudge_settings(conn, &record.to)?
                && settings.note(&record, outcome)
            {
                rows::put_nudge_settings(conn, &settings)?;
            }
            Ok(())
        })
    }

    /// Notes every nudge still being sent as one that may have gone out:
    /// the service stopped before it heard how its sending ended. Called
    /// once when the sender starts, before its first pass, so none of them
    /// is in flight. Answers how many there were.
    pub fn settle_interrupted_nudges(&self, now: DateTime<Utc>) -> Result<usize, ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_write(|conn| {
            let mut count = 0;
            for mut record in rows::nudges_sending(conn)? {
                if record.interrupted(now) {
                    rows::put_nudge(conn, &record)?;
                    count += 1;
                }
            }
            Ok(count)
        })
    }

    // ------------------------------------------------------------------
    // For a program that works directly on the database file, such as the
    // service's own command line.

    /// Links someone's Slack account and turns their nudges on, as the
    /// operator. Only for someone on the list.
    pub fn operator_link_slack(
        &self,
        login: &Login,
        slack_user: SlackUserId,
        now: DateTime<Utc>,
    ) -> Result<NudgeSettings, ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_write(|conn| {
            let mut settings = listed_settings(conn, login)?;
            settings.link(slack_user, now);
            rows::put_nudge_settings(conn, &settings)?;
            Ok(settings)
        })
    }

    /// Unlinks someone's Slack account and turns their nudges off, as the
    /// operator.
    pub fn operator_unlink_slack(
        &self,
        login: &Login,
        now: DateTime<Utc>,
    ) -> Result<NudgeSettings, ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_write(|conn| {
            let mut settings = listed_settings(conn, login)?;
            settings.unlink(now);
            rows::put_nudge_settings(conn, &settings)?;
            Ok(settings)
        })
    }

    /// Everyone's nudge settings.
    pub fn operator_nudge_settings(&self) -> Result<Vec<NudgeSettings>, ApiError> {
        self.nudges_are_the_teams()?;
        self.plain_read(rows::all_nudge_settings)
    }
}
