//! The sender of Slack nudges: once a minute it asks the register which
//! nudges are due, sends each, and tells the register how each try ended.
//!
//! It holds no rule about who is nudged or when; core does, through the
//! register. What this adds is the sending, and its care: a nudge is kept
//! as "sending" by the register before anything goes out, a post with no
//! clear answer is never tried again, and trouble that is not one nudge's
//! (the token, Slack's rate limit, Slack out of reach) gives the nudges
//! back and waits before trying again.
//!
//! The log holds one line per nudge: its key, its kind and how it ended.
//! Never the message, never the token.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, FixedOffset, Offset, TimeZone, Utc};
use decisions_core::api::ApiError;
use decisions_core::limits::MAX_NUDGES_PER_PASS;
use decisions_core::nudge::{Detail, Outcome, PlanOptions, Planned, Zones};

use crate::app::AppState;
use crate::slack::{SlackApi, SlackError};

/// How often the sender looks for nudges that are due.
pub const EVERY: Duration = Duration::from_secs(60);

/// How long the sender waits after Slack refused the service's token. The
/// operator has to fix it; until then, trying every minute would only fill
/// the log.
pub const TOKEN_PAUSE: Duration = Duration::from_secs(60 * 60);

/// How long the sender waits after Slack could not be reached.
pub const UNREACHED_PAUSE: Duration = Duration::from_secs(5 * 60);

/// The time between two messages of one pass, well within Slack's limits.
const GAP: Duration = Duration::from_millis(250);

/// Time zones from the IANA database compiled into the service.
#[derive(Debug, Clone, Copy, Default)]
pub struct IanaZones;

impl Zones for IanaZones {
    fn offset(&self, zone: &str, at: DateTime<Utc>) -> Option<FixedOffset> {
        let zone: chrono_tz::Tz = zone.parse().ok()?;
        Some(zone.offset_from_utc_datetime(&at.naive_utc()).fix())
    }
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Nudges Slack took.
    pub sent: usize,
    /// Nudges Slack cannot deliver to their person.
    pub unreachable: usize,
    /// Nudges Slack refused; they are tried again later.
    pub failed: usize,
    /// Nudges that may have gone out; they are never tried again.
    pub unknown: usize,
    /// Nudges given back unsent, because of trouble that is not theirs.
    pub released: usize,
    /// How long to wait before the next pass, when the trouble asks for
    /// longer than usual.
    pub pause: Option<Duration>,
}

/// Sends the nudges the register says are due.
pub struct Nudger {
    slack: Arc<dyn SlackApi>,
    detail: Detail,
    origin: Option<String>,
    gap: Duration,
}

impl Nudger {
    /// A sender through `slack`. `origin` is the register's web page, for
    /// the link in each message; without one a message names the record
    /// to open in PR Status.
    pub fn new(slack: Arc<dyn SlackApi>, detail: Detail, origin: Option<String>) -> Self {
        Self {
            slack,
            detail,
            origin,
            gap: GAP,
        }
    }

    /// The same sender with another time between two messages. Tests use
    /// none.
    pub fn with_gap(mut self, gap: Duration) -> Self {
        self.gap = gap;
        self
    }

    /// One pass at `now`: claims what is due, sends it, and reports back.
    pub async fn pass(&self, state: &AppState, now: DateTime<Utc>) -> Result<PassReport, ApiError> {
        let detail = self.detail;
        let origin = self.origin.clone();
        let planned = state
            .run(move |register| {
                register.claim_nudges(
                    &PlanOptions {
                        detail,
                        origin: origin.as_deref(),
                        zones: &IanaZones,
                        max: MAX_NUDGES_PER_PASS,
                    },
                    now,
                )
            })
            .await??;
        let mut report = PassReport::default();
        let mut rest = planned.into_iter();
        while let Some(nudge) = rest.next() {
            let outcome = match self.slack.send(&nudge.slack_user, &nudge.text).await {
                Ok(()) => Outcome::Sent,
                Err(SlackError::Unreachable(code)) => Outcome::Unreachable { reason: code },
                Err(SlackError::Refused(code)) => Outcome::Failed {
                    reason: format!("Slack refused it ({code})."),
                },
                Err(SlackError::Unknown(reason)) => Outcome::Unknown { reason },
                Err(SlackError::Token(code)) => {
                    tracing::error!(
                        slack_error = %code,
                        "Slack refused the service's token: nudges wait an hour. Check DECISIONS_SLACK_TOKEN_FILE and the app's scopes (chat:write, im:write)"
                    );
                    report.pause = Some(TOKEN_PAUSE);
                    Outcome::Released
                }
                Err(SlackError::RateLimited(wait)) => {
                    tracing::warn!(seconds = wait.as_secs(), "Slack asks to wait: nudges wait");
                    report.pause = Some(wait);
                    Outcome::Released
                }
                Err(SlackError::NotReached(reason)) => {
                    tracing::warn!(%reason, "Slack could not be reached: nudges wait");
                    report.pause = Some(UNREACHED_PAUSE);
                    Outcome::Released
                }
            };
            self.finish(state, &nudge, outcome, now, &mut report).await;
            if report.pause.is_some() {
                // Trouble that is not this nudge's: the rest go back too.
                for nudge in rest.by_ref() {
                    self.finish(state, &nudge, Outcome::Released, now, &mut report)
                        .await;
                }
                break;
            }
            if !self.gap.is_zero() {
                tokio::time::sleep(self.gap).await;
            }
        }
        Ok(report)
    }

    async fn finish(
        &self,
        state: &AppState,
        nudge: &Planned,
        outcome: Outcome,
        now: DateTime<Utc>,
        report: &mut PassReport,
    ) {
        let result = match &outcome {
            Outcome::Sent => {
                report.sent += 1;
                "sent"
            }
            Outcome::Unreachable { .. } => {
                report.unreachable += 1;
                "unreachable"
            }
            Outcome::Failed { .. } => {
                report.failed += 1;
                "failed"
            }
            Outcome::Unknown { .. } => {
                report.unknown += 1;
                "unknown"
            }
            Outcome::Released => {
                report.released += 1;
                "released"
            }
        };
        let key = nudge.record.key.clone();
        let kind = nudge.record.kind.key();
        tracing::info!(key = %key, kind, result, "nudge");
        let finished = state
            .run(move |register| register.finish_nudge(&key, &outcome, now))
            .await;
        if let Err(error) | Ok(Err(error)) = finished {
            // The nudge stays as "sending", so it is never sent again.
            tracing::error!(key = %nudge.record.key, reason = %error.message, "a nudge's end could not be noted");
        }
    }
}

/// Sends nudges for as long as the service runs. First it notes what was
/// still being sent when the service last stopped as possibly sent: it is
/// never sent again.
pub async fn run(state: Arc<AppState>, nudger: Nudger) {
    let now = Utc::now();
    match state
        .run(move |register| register.settle_interrupted_nudges(now))
        .await
    {
        Ok(Ok(0)) => {}
        Ok(Ok(count)) => {
            tracing::warn!(
                count,
                "nudges cut off by the last stop are noted as possibly sent"
            )
        }
        Err(error) | Ok(Err(error)) => {
            tracing::error!(reason = %error.message, "nudges cut off by the last stop could not be noted")
        }
    }
    loop {
        let wait = match nudger.pass(&state, Utc::now()).await {
            Ok(report) => {
                if report.sent + report.unreachable + report.failed + report.unknown > 0 {
                    tracing::info!(
                        sent = report.sent,
                        unreachable = report.unreachable,
                        failed = report.failed,
                        unknown = report.unknown,
                        "nudges sent"
                    );
                }
                report.pause.unwrap_or(EVERY).max(EVERY)
            }
            Err(error) => {
                tracing::error!(reason = %error.message, "nudges could not be read from the register");
                EVERY
            }
        };
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn should_know_iana_zones_with_their_summer_time_and_no_others() {
        let winter = Utc.with_ymd_and_hms(2026, 12, 16, 12, 0, 0).unwrap();
        let summer = Utc.with_ymd_and_hms(2027, 7, 16, 12, 0, 0).unwrap();
        let berlin = |at| {
            IanaZones
                .offset("Europe/Berlin", at)
                .unwrap()
                .local_minus_utc()
        };
        assert_eq!(berlin(winter), 3600);
        assert_eq!(berlin(summer), 7200);
        assert_eq!(
            IanaZones.offset("UTC", winter).unwrap().local_minus_utc(),
            0
        );
        assert_eq!(IanaZones.offset("Mars/Olympus", winter), None);
    }
}
