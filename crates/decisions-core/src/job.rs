//! Grading jobs: the work of grading one decision, handed to a computer
//! that runs T3 Code. They follow the same claim rules as actions.

use std::cmp::Ordering;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::claim::{Claim, ClaimError, Claimant, Slot, Taking, check_claim, check_holder};
use crate::decision::Decision;
use crate::grading::{GraderTier, GradingEffort};
use crate::ids::{DecisionId, DeviceId, JobId, Login};
use crate::importance::{Register, compare_ranked};
use crate::limits::{MAX_FAILURE_CHARS, MAX_GRADINGS_AT_ONCE, MAX_SHORT_REASON_CHARS};

/// The job of grading one decision once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradingJob {
    /// Its id, given by the store.
    pub id: JobId,
    /// The decision to grade.
    pub decision: DecisionId,
    /// Which of the computer's grading models grades it. A job stored
    /// before there were two says nothing, and means the top one.
    #[serde(default)]
    pub grader: GraderTier,
    /// How hard the grading model should work.
    pub effort: GradingEffort,
    /// Whose computer grades it: the person who asked for the grading.
    /// Only a device of this person may claim it.
    pub run_by: Login,
    /// Where it stands.
    pub state: JobState,
    /// How many times a computer has taken it. Renewing a lease does not
    /// count.
    pub attempts: u32,
    /// When it was queued.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// Where a grading job stands. In JSON it is an object tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum JobState {
    /// Waiting for a computer to take it.
    Queued,
    /// A computer has taken it and is grading.
    Claimed {
        /// That computer's hold.
        claim: Claim,
    },
    /// The grading was received.
    Done {
        /// When.
        at: DateTime<Utc>,
    },
    /// It was tried and did not work. A computer may take it again.
    Failed {
        /// What went wrong, as the computer reported it.
        error: String,
        /// When the computer reported it.
        at: DateTime<Utc>,
    },
    /// No longer wanted: the decision was withdrawn, answered or replaced,
    /// or a newer job took its place. It never runs.
    Cancelled {
        /// Why.
        reason: String,
    },
}

impl GradingJob {
    /// A queued job to grade `decision`, for the computers of `run_by` (the
    /// person who asked for the grading), with the grader and at the effort
    /// the decision calls for.
    pub fn for_decision(
        id: JobId,
        decision: &Decision,
        run_by: &Login,
        now: DateTime<Utc>,
    ) -> Self {
        let plan = decision.grading_plan();
        Self {
            id,
            decision: decision.id.clone(),
            grader: plan.grader,
            effort: plan.effort,
            run_by: run_by.clone(),
            state: JobState::Queued,
            attempts: 0,
            created_at: now,
            updated_at: now,
        }
    }

    fn slot(&self) -> Slot<'_> {
        match &self.state {
            JobState::Queued | JobState::Failed { .. } => Slot::Free,
            JobState::Claimed { claim } => Slot::Held(claim),
            JobState::Done { .. } | JobState::Cancelled { .. } => Slot::Finished,
        }
    }

    /// True while a computer holds the job and its lease has not run out:
    /// a grading is being made.
    pub fn is_running(&self, now: DateTime<Utc>) -> bool {
        matches!(&self.state, JobState::Claimed { claim } if !claim.is_expired(now))
    }

    /// True once the job is done or cancelled. It never runs again.
    pub fn is_finished(&self) -> bool {
        matches!(
            self.state,
            JobState::Done { .. } | JobState::Cancelled { .. }
        )
    }

    /// Whether `device` could take the job at `now`: when it is queued,
    /// when it failed (a retry), when the lease of whoever holds it has run
    /// out, or when `device` itself holds it (a renewal). Never once it is
    /// done or cancelled.
    pub fn can_claim(&self, device: &DeviceId, now: DateTime<Utc>) -> bool {
        check_claim(&self.slot(), device, now).is_ok()
    }

    /// Takes the job for a computer, or renews that computer's lease. A new
    /// taking counts as an attempt; a renewal does not.
    pub fn claim(&mut self, by: &Claimant<'_>, now: DateTime<Utc>) -> Result<(), ClaimError> {
        let taking = check_claim(&self.slot(), by.device, now)?;
        if taking == Taking::Fresh {
            self.attempts = self.attempts.saturating_add(1);
        }
        self.state = JobState::Claimed {
            claim: by.claim(now),
        };
        self.updated_at = now;
        Ok(())
    }

    /// Records that the grading was received. Only the computer that holds
    /// the job may say so.
    pub fn complete(&mut self, device: &DeviceId, now: DateTime<Utc>) -> Result<(), ClaimError> {
        check_holder(&self.slot(), device)?;
        self.state = JobState::Done { at: now };
        self.updated_at = now;
        Ok(())
    }

    /// Records that the grading was tried and did not work. Only the
    /// computer that holds the job may say so. It can then be taken again.
    pub fn fail(
        &mut self,
        device: &DeviceId,
        error: &str,
        now: DateTime<Utc>,
    ) -> Result<(), ClaimError> {
        check_holder(&self.slot(), device)?;
        self.state = JobState::Failed {
            error: error.chars().take(MAX_FAILURE_CHARS).collect(),
            at: now,
        };
        self.updated_at = now;
        Ok(())
    }

    /// True while it waits for a computer: not finished, and no computer
    /// is grading it now. A job that failed waits too, and so does one
    /// whose computer let its hold run out.
    pub fn is_waiting(&self, now: DateTime<Utc>) -> bool {
        !self.is_finished() && !self.is_running(now)
    }

    /// Cancels a job that is no longer wanted, whoever holds it. A job
    /// that is already done or cancelled is refused.
    pub fn cancel(&mut self, reason: &str, now: DateTime<Utc>) -> Result<(), ClaimError> {
        if self.is_finished() {
            return Err(ClaimError::Finished);
        }
        self.state = JobState::Cancelled {
            reason: reason.chars().take(MAX_SHORT_REASON_CHARS).collect(),
        };
        self.updated_at = now;
        Ok(())
    }
}

/// The jobs `device` should take now, most important decision first.
///
/// A computer grades at most [`MAX_GRADINGS_AT_ONCE`] decisions at a time,
/// so this returns only as many as it has room for after the jobs it
/// already holds. Jobs for another person's computers are left out. The
/// order is the order "Needs me" gives their decisions (see
/// [`compare_ranked`]); jobs whose decision the register does not hold go
/// last, oldest first.
pub fn next_jobs<'j>(
    jobs: &'j [GradingJob],
    owner: &Login,
    device: &DeviceId,
    register: &Register<'_>,
    now: DateTime<Utc>,
) -> Vec<&'j GradingJob> {
    let holding = jobs
        .iter()
        .filter(|job| {
            matches!(&job.state, JobState::Claimed { claim }
                if &claim.device == device && !claim.is_expired(now))
        })
        .count();
    let room = MAX_GRADINGS_AT_ONCE.saturating_sub(holding);
    let mut free: Vec<&GradingJob> = jobs
        .iter()
        .filter(|job| &job.run_by == owner)
        .filter(|job| match &job.state {
            // Its own unexpired claims are already counted as held.
            JobState::Claimed { claim } => claim.is_expired(now),
            _ => job.can_claim(device, now),
        })
        .collect();
    free.sort_by(|a, b| {
        let by_importance = match (
            register.rank(&a.decision, now),
            register.rank(&b.decision, now),
        ) {
            (Some(a), Some(b)) => compare_ranked(&a, &b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        by_importance
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    free.truncate(room);
    free
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::Level;
    use crate::grading::GradingDepth;
    use crate::link::{LinkTarget, NewLink};
    use crate::testing::{at, decision, device, login, repo};

    fn job(id: &str, decision_number: u64) -> GradingJob {
        GradingJob::for_decision(
            JobId::parse(id).unwrap(),
            &decision(decision_number),
            &login("ana"),
            at(0),
        )
    }

    fn claimant(device: &DeviceId, minutes: i64) -> Claimant<'_> {
        Claimant {
            device,
            computer: "Mac",
            lease: TimeDelta::minutes(minutes),
        }
    }

    #[test]
    fn should_queue_a_job_for_the_askers_computer_with_the_needed_grader_and_effort() {
        // A Low decision: the standard model, at xhigh.
        let plain = job("j1", 1);
        assert_eq!(plain.state, JobState::Queued);
        assert_eq!(plain.run_by, login("ana"));
        assert_eq!(plain.grader, GraderTier::Standard);
        assert_eq!(plain.effort, GradingEffort::Xhigh);
        assert_eq!(plain.decision, DecisionId::service(1));
        // Whoever asks gets the job, whoever filed the decision.
        let asked_by_bob = GradingJob::for_decision(
            JobId::parse("j9").unwrap(),
            &decision(1),
            &login("bob"),
            at(0),
        );
        assert_eq!(asked_by_bob.run_by, login("bob"));

        let mut high = decision(2);
        high.importance.level = Level::High;
        let job =
            GradingJob::for_decision(JobId::parse("j2").unwrap(), &high, &login("ana"), at(0));
        assert_eq!(job.grader, GraderTier::Top);
        assert_eq!(job.effort, GradingEffort::High);

        high.cannot_be_undone = true;
        let job =
            GradingJob::for_decision(JobId::parse("j3").unwrap(), &high, &login("ana"), at(0));
        assert_eq!(job.grader, GraderTier::Top);
        assert_eq!(job.effort, GradingEffort::Xhigh);

        let mut critical = decision(3);
        critical.importance.level = Level::Critical;
        let job =
            GradingJob::for_decision(JobId::parse("j4").unwrap(), &critical, &login("ana"), at(0));
        assert_eq!(job.grader, GraderTier::Top);
        assert_eq!(job.effort, GradingEffort::Xhigh);

        critical.grading_depth = GradingDepth::Trivial;
        let job =
            GradingJob::for_decision(JobId::parse("j5").unwrap(), &critical, &login("ana"), at(0));
        assert_eq!(job.grader, GraderTier::Standard);
        assert_eq!(job.effort, GradingEffort::Medium);
    }

    #[test]
    fn should_read_a_job_stored_before_there_were_two_graders_as_the_top_one() {
        let mut json = serde_json::to_value(job("j1", 1)).unwrap();
        assert_eq!(json["grader"], "standard");
        json.as_object_mut().unwrap().remove("grader");
        json["effort"] = serde_json::json!("high");
        let read: GradingJob = serde_json::from_value(json).unwrap();
        assert_eq!(read.grader, GraderTier::Top);
        assert_eq!(read.effort, GradingEffort::High);
    }

    #[test]
    fn should_follow_the_claim_rules_of_actions() {
        let mut job = job("j1", 1);
        let (mac, laptop) = (device("mac"), device("laptop"));
        assert!(job.can_claim(&mac, at(0)));
        job.claim(&claimant(&mac, 60), at(0)).unwrap();
        assert_eq!(job.attempts, 1);
        assert!(!job.can_claim(&laptop, at(59)));
        assert!(job.can_claim(&laptop, at(60)));
        // The holder renews, so the other computer has to wait again.
        job.claim(&claimant(&mac, 60), at(30)).unwrap();
        assert_eq!(job.attempts, 1);
        assert!(!job.can_claim(&laptop, at(60)));
        assert_eq!(
            job.complete(&laptop, at(61)),
            Err(ClaimError::NotTheHolder {
                computer: "Mac".to_owned()
            })
        );
        job.complete(&mac, at(61)).unwrap();
        assert!(job.is_finished());
        assert!(!job.can_claim(&mac, at(62)));
        assert_eq!(
            job.claim(&claimant(&laptop, 60), at(500)),
            Err(ClaimError::Finished)
        );
    }

    #[test]
    fn should_retry_a_failed_job() {
        let mut job = job("j1", 1);
        let mac = device("mac");
        job.claim(&claimant(&mac, 60), at(0)).unwrap();
        job.fail(&mac, "The thread ended without an answer.", at(5))
            .unwrap();
        assert!(matches!(job.state, JobState::Failed { .. }));
        assert!(job.can_claim(&mac, at(6)));
        job.claim(&claimant(&mac, 60), at(6)).unwrap();
        assert_eq!(job.attempts, 2);
    }

    #[test]
    fn should_wait_while_no_computer_is_grading_it_and_it_is_not_finished() {
        let mut job = job("j1", 1);
        let mac = device("mac");
        assert!(job.is_waiting(at(0)));
        // A computer is grading it.
        job.claim(&claimant(&mac, 60), at(0)).unwrap();
        assert!(!job.is_waiting(at(1)));
        // Its hold ran out with nothing handed in.
        assert!(job.is_waiting(at(61)));
        // It failed: a computer may take it again, so it waits.
        job.claim(&claimant(&mac, 60), at(62)).unwrap();
        job.fail(&mac, "The thread stopped.", at(63)).unwrap();
        assert!(job.is_waiting(at(64)));
        // Cancelled, it waits for nothing.
        job.cancel("No longer wanted.", at(65)).unwrap();
        assert!(!job.is_waiting(at(66)));
    }

    #[test]
    fn should_never_run_a_cancelled_job() {
        let mut job = job("j1", 1);
        let mac = device("mac");
        job.claim(&claimant(&mac, 60), at(0)).unwrap();
        job.cancel("The decision was withdrawn.", at(1)).unwrap();
        assert!(job.is_finished());
        assert!(!job.can_claim(&mac, at(2)));
        assert_eq!(job.complete(&mac, at(2)), Err(ClaimError::Finished));
        assert_eq!(job.cancel("Again.", at(3)), Err(ClaimError::Finished));
    }

    #[test]
    fn should_hand_out_at_most_two_jobs_most_important_first() {
        // Decision 3 holds up two pull requests, so it is High; the others
        // are Low.
        let mut busy = decision(3);
        for number in [1, 2] {
            let id = busy.next_link_id();
            busy.links.push(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), number))
                    .into_link(id, login("ana")),
            );
        }
        let all = [decision(1), decision(2), busy];
        let register = Register::new(&all);
        let jobs = [job("j9", 99), job("j2", 2), job("j1", 1), job("j3", 3)];
        let mac = device("mac");
        let picked: Vec<&str> = next_jobs(&jobs, &login("ana"), &mac, &register, at(1))
            .iter()
            .map(|job| job.id.as_str())
            .collect();
        // High first; then the two Low ones in the order of their decisions.
        assert_eq!(picked, vec!["j3", "j1"]);
    }

    #[test]
    fn should_leave_room_for_the_jobs_the_computer_already_holds() {
        let all = [decision(1), decision(2), decision(3)];
        let register = Register::new(&all);
        let mac = device("mac");
        let mut jobs = [job("j1", 1), job("j2", 2), job("j3", 3)];
        jobs[0].claim(&claimant(&mac, 60), at(0)).unwrap();
        let picked = |jobs: &[GradingJob], now| -> Vec<String> {
            next_jobs(jobs, &login("ana"), &mac, &register, now)
                .iter()
                .map(|job| job.id.to_string())
                .collect()
        };
        assert_eq!(picked(&jobs, at(1)), vec!["j2"]);
        jobs[1].claim(&claimant(&mac, 60), at(1)).unwrap();
        assert_eq!(picked(&jobs, at(2)), Vec::<String>::new());
        // Once its own leases have run out it has room again, and takes
        // the lapsed jobs back.
        assert_eq!(picked(&jobs, at(200)), vec!["j1", "j2"]);
    }

    #[test]
    fn should_leave_out_other_peoples_jobs_and_jobs_another_computer_holds() {
        let all = [decision(1), decision(2), decision(3)];
        let register = Register::new(&all);
        let (mac, laptop) = (device("mac"), device("laptop"));
        let mut jobs = [job("j1", 1), job("j2", 2), job("j3", 3)];
        jobs[0].run_by = login("bob");
        jobs[1].claim(&claimant(&laptop, 60), at(0)).unwrap();
        let picked: Vec<&str> = next_jobs(&jobs, &login("ana"), &mac, &register, at(1))
            .iter()
            .map(|job| job.id.as_str())
            .collect();
        assert_eq!(picked, vec!["j3"]);
    }

    #[test]
    fn should_write_job_states_tagged_by_state() {
        assert_eq!(
            serde_json::to_value(job("j1", 1)).unwrap()["state"],
            serde_json::json!({"state": "queued"})
        );
        let cancelled = JobState::Cancelled {
            reason: "Withdrawn.".to_owned(),
        };
        assert_eq!(
            serde_json::to_string(&cancelled).unwrap(),
            r#"{"state":"cancelled","reason":"Withdrawn."}"#
        );
    }
}
