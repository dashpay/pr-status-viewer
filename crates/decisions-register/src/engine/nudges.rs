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

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::api::{ApiError, ErrorCode, NudgeSettingsView, PutNudgeSettingsRequest};
use decisions_core::ids::{Login, SlackUserId, StoreKind};
use decisions_core::limits::{MAX_NUDGES_SHOWN, NUDGE_STALE_HOURS};
use decisions_core::nudge::{
    NudgeSettings, Outcome, PlanOptions, Planned, World, plan, unreachable_problem,
};
use decisions_core::port::{self, Endpoint};
use rusqlite::Connection;

use super::{Caller, Register};
use crate::fail::{Fail, Run};
use crate::rows;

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
        self.plain_write(|conn| {
            let mut settings = settings_of(conn, &caller.login)?;
            settings
                .apply(request.change, request.expected_version, now)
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
            let records = rows::nudges_since(conn, now - TimeDelta::hours(NUDGE_STALE_HOURS + 24))?;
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

    /// Notes how the try to send the nudge `key` ended. A nudge Slack
    /// cannot deliver shows why in its person's settings; one that got
    /// through clears that. A released one is removed, as if it had never
    /// been set out.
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
            if *outcome == Outcome::Released {
                return rows::delete_nudge(conn, key);
            }
            let unreachable = record.finish(outcome, now);
            rows::put_nudge(conn, &record)?;
            // What a machine observes does not raise the settings' version.
            if let Some(mut settings) = rows::nudge_settings(conn, &record.to)? {
                let problem = match outcome {
                    Outcome::Unreachable { reason } if unreachable => {
                        Some(unreachable_problem(settings.slack_user.as_ref(), reason))
                    }
                    Outcome::Sent => None,
                    _ => settings.problem.clone(),
                };
                if problem != settings.problem {
                    settings.problem = problem;
                    rows::put_nudge_settings(conn, &settings)?;
                }
            }
            Ok(())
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
