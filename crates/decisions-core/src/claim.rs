//! Claims: how one computer takes a piece of work so that no other runs it,
//! and how the work comes free again if that computer goes away. Actions
//! and grading jobs share these rules.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::DeviceId;
use crate::limits::{MAX_LEASE_SECONDS, MIN_LEASE_SECONDS};

/// A computer's hold on a piece of work. It lasts until `expires_at`; after
/// that another computer may take the work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    /// The device that holds it.
    pub device: DeviceId,
    /// That computer's name, for people to read ("Sam's Mac Studio").
    pub computer: String,
    /// When it was taken, or last renewed.
    pub claimed_at: DateTime<Utc>,
    /// When the hold ends unless it is renewed.
    pub expires_at: DateTime<Utc>,
}

impl Claim {
    /// True once the lease has run out: at `expires_at` and after.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

/// Who is claiming, and for how long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimant<'a> {
    /// The device that asks.
    pub device: &'a DeviceId,
    /// That computer's name.
    pub computer: &'a str,
    /// How long it wants the work for.
    pub lease: TimeDelta,
}

impl Claimant<'_> {
    pub(crate) fn claim(&self, now: DateTime<Utc>) -> Claim {
        Claim {
            device: self.device.clone(),
            computer: self.computer.to_owned(),
            claimed_at: now,
            // A date that cannot be represented means "never expires in
            // practice"; fall back to the latest date there is.
            expires_at: now
                .checked_add_signed(self.lease)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
        }
    }
}

/// The lease for a claim: what the computer asked for, or `default_seconds`
/// when it did not say, held between the shortest and longest lease allowed.
pub fn lease(asked_seconds: Option<u32>, default_seconds: u32) -> TimeDelta {
    let seconds = asked_seconds
        .unwrap_or(default_seconds)
        .clamp(MIN_LEASE_SECONDS, MAX_LEASE_SECONDS);
    TimeDelta::try_seconds(i64::from(seconds)).unwrap_or(TimeDelta::zero())
}

/// Why a claim, a completion or a failure report was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimError {
    /// The person has not confirmed the plan yet.
    #[error("this has not been confirmed yet, so it cannot run")]
    NotConfirmed,
    /// The work is finished, or was cancelled. It never runs again.
    #[error("this is already finished")]
    Finished,
    /// Another computer holds it and its lease has not run out.
    #[error("{computer} holds this until {until}")]
    Held {
        /// The computer that holds it.
        computer: String,
        /// When its lease ends.
        until: DateTime<Utc>,
    },
    /// The work is not claimed, so there is nothing to complete or fail.
    #[error("this is not claimed; claim it first")]
    NotClaimed,
    /// The work is claimed, but by another computer.
    #[error("{computer} holds this, not the computer that is reporting")]
    NotTheHolder {
        /// The computer that holds it.
        computer: String,
    },
    /// The plan was already confirmed.
    #[error("this was already confirmed")]
    AlreadyConfirmed,
}

/// Where a piece of work stands, as far as claiming goes.
pub(crate) enum Slot<'a> {
    /// Waiting for the person's confirmation.
    Unconfirmed,
    /// Free to take: never run, or failed and due a retry.
    Free,
    /// Held by a computer.
    Held(&'a Claim),
    /// Done or cancelled.
    Finished,
}

/// What a successful claim is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taking {
    /// A new attempt: count it.
    Fresh,
    /// The holder extending its own lease: the same attempt.
    Renewal,
}

/// The one rule for claiming: free work can be taken; held work can be
/// taken once its lease has run out, or renewed by its holder at any time;
/// unconfirmed and finished work cannot.
pub(crate) fn check_claim(
    slot: &Slot<'_>,
    device: &DeviceId,
    now: DateTime<Utc>,
) -> Result<Taking, ClaimError> {
    match slot {
        Slot::Unconfirmed => Err(ClaimError::NotConfirmed),
        Slot::Finished => Err(ClaimError::Finished),
        Slot::Free => Ok(Taking::Fresh),
        Slot::Held(claim) if &claim.device == device => Ok(Taking::Renewal),
        Slot::Held(claim) if claim.is_expired(now) => Ok(Taking::Fresh),
        Slot::Held(claim) => Err(ClaimError::Held {
            computer: claim.computer.clone(),
            until: claim.expires_at,
        }),
    }
}

/// The rule for reporting a result: only the computer that holds the work
/// may report. It may do so after its lease ran out, as long as no other
/// computer has taken the work since: the work was done, and refusing the
/// report would only make it run twice.
pub(crate) fn check_holder(slot: &Slot<'_>, device: &DeviceId) -> Result<(), ClaimError> {
    match slot {
        Slot::Unconfirmed => Err(ClaimError::NotConfirmed),
        Slot::Finished => Err(ClaimError::Finished),
        Slot::Free => Err(ClaimError::NotClaimed),
        Slot::Held(claim) if &claim.device == device => Ok(()),
        Slot::Held(claim) => Err(ClaimError::NotTheHolder {
            computer: claim.computer.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::DEFAULT_ACTION_LEASE_SECONDS;
    use crate::testing::{at, device};

    fn held(by: &str, until: DateTime<Utc>) -> Claim {
        Claim {
            device: device(by),
            computer: format!("{by}'s Mac"),
            claimed_at: at(0),
            expires_at: until,
        }
    }

    #[test]
    fn should_take_free_work() {
        assert_eq!(
            check_claim(&Slot::Free, &device("mac"), at(0)),
            Ok(Taking::Fresh)
        );
    }

    #[test]
    fn should_refuse_unconfirmed_and_finished_work() {
        assert_eq!(
            check_claim(&Slot::Unconfirmed, &device("mac"), at(0)),
            Err(ClaimError::NotConfirmed)
        );
        assert_eq!(
            check_claim(&Slot::Finished, &device("mac"), at(0)),
            Err(ClaimError::Finished)
        );
    }

    #[test]
    fn should_refuse_held_work_until_the_lease_runs_out() {
        let claim = held("mac", at(10));
        assert_eq!(
            check_claim(&Slot::Held(&claim), &device("laptop"), at(9)),
            Err(ClaimError::Held {
                computer: "mac's Mac".to_owned(),
                until: at(10)
            })
        );
        assert_eq!(
            check_claim(&Slot::Held(&claim), &device("laptop"), at(10)),
            Ok(Taking::Fresh)
        );
        assert_eq!(
            check_claim(&Slot::Held(&claim), &device("laptop"), at(11)),
            Ok(Taking::Fresh)
        );
    }

    #[test]
    fn should_let_the_holder_renew_before_and_after_the_lease_ends() {
        let claim = held("mac", at(10));
        assert_eq!(
            check_claim(&Slot::Held(&claim), &device("mac"), at(5)),
            Ok(Taking::Renewal)
        );
        assert_eq!(
            check_claim(&Slot::Held(&claim), &device("mac"), at(50)),
            Ok(Taking::Renewal)
        );
    }

    #[test]
    fn should_take_reports_only_from_the_holder() {
        let claim = held("mac", at(10));
        assert_eq!(check_holder(&Slot::Held(&claim), &device("mac")), Ok(()));
        assert_eq!(
            check_holder(&Slot::Held(&claim), &device("laptop")),
            Err(ClaimError::NotTheHolder {
                computer: "mac's Mac".to_owned()
            })
        );
        assert_eq!(
            check_holder(&Slot::Free, &device("mac")),
            Err(ClaimError::NotClaimed)
        );
        assert_eq!(
            check_holder(&Slot::Finished, &device("mac")),
            Err(ClaimError::Finished)
        );
        assert_eq!(
            check_holder(&Slot::Unconfirmed, &device("mac")),
            Err(ClaimError::NotConfirmed)
        );
    }

    #[test]
    fn should_hold_a_lease_between_the_shortest_and_the_longest() {
        assert_eq!(
            lease(None, DEFAULT_ACTION_LEASE_SECONDS),
            TimeDelta::seconds(600)
        );
        assert_eq!(lease(Some(120), 600), TimeDelta::seconds(120));
        assert_eq!(
            lease(Some(1), 600),
            TimeDelta::seconds(i64::from(MIN_LEASE_SECONDS))
        );
        assert_eq!(
            lease(Some(u32::MAX), 600),
            TimeDelta::seconds(i64::from(MAX_LEASE_SECONDS))
        );
    }

    #[test]
    fn should_expire_exactly_at_the_end_of_the_lease() {
        let mac = device("mac");
        let claim = Claimant {
            device: &mac,
            computer: "Mac",
            lease: TimeDelta::minutes(10),
        }
        .claim(at(0));
        assert_eq!(claim.expires_at, at(10));
        assert!(!claim.is_expired(at(9)));
        assert!(claim.is_expired(at(10)));
    }
}
