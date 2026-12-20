//! Following a thread the runner started for a report: how it is read once
//! it has finished, and the one request to hand the report in again.
//!
//! Every thread started for a report is followed this way, through the
//! code here: a grading thread (`grading.rs`), the thread that groups the
//! roadmap (`grouping.rs`), the thread that drafts a meeting
//! (`meetings.rs`) and the thread of a roadmap run such as "What's left?"
//! (`roadmap_runs.rs`). What differs between them is the report's
//! type, the check it has to pass and where it is handed in. Those stay
//! with each.
//!
//! How a report is got. The thread was started without waiting for it,
//! and is followed with `t3 thread show`, which never prints the data a
//! thread handed in. So, once the thread has finished:
//!
//! 1. Its last message is read, which costs nothing ([`Runner::look`]
//!    answers with the JSON object found there). Whoever follows the
//!    thread decides whether that is a usable report.
//! 2. Otherwise the thread is asked ONCE to hand its report in again,
//!    unchanged, with `t3 thread send --output-schema --wait`
//!    ([`Runner::ask_again`]). That it was asked is written to the state
//!    file before the request is made, so neither a restart nor a later
//!    pass asks a thread twice.
//!
//! This is the only place the runner sends such a request from.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::ids::ThreadId;
use serde_json::Value;

use super::projects::ProjectSource;
use super::state::RunnerState;
use super::{GRADING_GIVE_UP, Resubmission, Runner};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::t3::actions::{ActFailure, REQUEST_OUTPUT_TIMEOUT, T3Actions, ThreadState};

/// A thread that is followed for its report.
pub(super) struct Watch<'a> {
    /// What the request to hand the report in again is kept under: the id
    /// of the job or the run. No two things followed share one.
    pub key: &'a str,
    pub thread: &'a ThreadId,
    /// What the thread does, for a sentence: `grading` or `grouping`.
    pub noun: &'static str,
    /// What the thread is for, for the log: ids only.
    pub what: String,
    /// When the work was taken. It is given up `give_up` later.
    pub started_at: DateTime<Utc>,
    /// How long the thread is given: [`GRADING_GIVE_UP`] for a grading,
    /// a grouping, a draft and a "What's left?" run; eight hours for a QA
    /// run.
    pub give_up: TimeDelta,
    /// When the thread was asked to hand its report in again, if it was.
    pub resubmission_asked_at: Option<DateTime<Utc>>,
}

/// What one look at a followed thread found.
pub(super) enum Seen {
    /// It still runs, or could not be read just now.
    Running,
    /// A request to hand the report in again is out and has no answer yet.
    Waiting,
    /// What the thread handed in when asked again, or why there is
    /// nothing.
    HandedIn(Result<Value, ActFailure>),
    /// It finished. The JSON object in its last message, when there is
    /// one: only a candidate for the report.
    Finished(Option<Value>),
    /// It ended with no report to be had. One plain sentence saying why.
    Failed(String),
    /// Its time ran out while it still runs, or could not be read: the
    /// work is given up, with one plain sentence saying so, but the
    /// thread may still be at work. Whoever follows it fails the work;
    /// a QA run is also kept held until the thread is no longer at work.
    GaveUp(String),
}

impl Seen {
    /// True while the thread may still be at work: it runs, a request to
    /// hand the report in again is out, or its time ran out while it ran.
    pub(super) fn at_work(&self) -> bool {
        matches!(self, Self::Running | Self::Waiting | Self::GaveUp(_))
    }
}

/// Whether a thread was asked, in this run of the app, to hand its report
/// in again, and what came of it.
enum Asked {
    No,
    /// The request still waits for the thread.
    Waiting,
    /// What the thread handed in, or why there is nothing.
    Answered(Result<Value, ActFailure>),
}

/// How long a thread that was asked to hand its report in again is given,
/// as the runner's clock counts.
fn resubmission_wait() -> TimeDelta {
    TimeDelta::from_std(REQUEST_OUTPUT_TIMEOUT).unwrap_or(GRADING_GIVE_UP)
}

/// A whole number of hours, as a sentence says it: "two hours".
pub(super) fn hours_in_words(span: TimeDelta) -> String {
    match span.num_hours() {
        1 => "an hour".to_owned(),
        2 => "two hours".to_owned(),
        3 => "three hours".to_owned(),
        8 => "eight hours".to_owned(),
        hours => format!("{hours} hours"),
    }
}

/// How the failure begins when a thread finished and no report could be
/// got from it. What was tried follows it.
pub(super) fn no_usable_report(noun: &str) -> String {
    format!("The {noun} thread finished without a usable report.")
}

/// The failure when what a thread handed in, asked again, is no report.
pub(super) fn not_a_report(noun: &str, error: &impl std::fmt::Display) -> String {
    format!(
        "{} What it handed in when asked again is not a {noun} report: {error}.",
        no_usable_report(noun)
    )
}

/// The same failure, saying nothing of what was handed in. For a thread
/// whose report may hold text other people wrote.
pub(super) fn not_a_report_plain(noun: &str) -> String {
    format!(
        "{} What it handed in when asked again is not a {noun} report.",
        no_usable_report(noun)
    )
}

/// The failure when a thread, asked again, handed in nothing.
pub(super) fn gave_none(noun: &str, failure: &ActFailure) -> String {
    format!(
        "{} It was asked once to hand the report in again: {}",
        no_usable_report(noun),
        failure.message
    )
}

/// The failure when a thread was asked again in an earlier run of the app,
/// and the answer went with that run.
pub(super) fn asked_before_a_restart(noun: &str) -> String {
    format!(
        "{} It was asked once to hand the report in again, and PR Status was restarted before the answer came.",
        no_usable_report(noun)
    )
}

/// The failure when a thread could not be asked again at all.
pub(super) fn could_not_ask(noun: &str, why: &str) -> String {
    format!(
        "{} It could not be asked to hand the report in again. {why}",
        no_usable_report(noun)
    )
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// One look at a followed thread: the answer of a request to hand the
    /// report in again when one is out, else how the thread is doing.
    pub(super) async fn look(&self, watch: &Watch<'_>, now: DateTime<Utc>) -> Seen {
        match self.resubmission(watch.key).await {
            Asked::No => {}
            // The request ends by itself, at its own time limit. Until
            // then the thread is not read.
            Asked::Waiting => return Seen::Waiting,
            Asked::Answered(answer) => {
                if answer.is_err() {
                    log::info!(
                        "decisions runner: thread {} ({}) was asked to hand its report in again and gave none",
                        watch.thread,
                        watch.what
                    );
                }
                return Seen::HandedIn(answer);
            }
        }
        let noun = watch.noun;
        match self.t3.thread_state(watch.thread.as_str()).await {
            Ok(ThreadState::Finished { output }) => Seen::Finished(output),
            Ok(ThreadState::Failed { reason }) => Seen::Failed(match reason {
                Some(reason) => format!("The {noun} thread failed: {reason}"),
                None => format!("The {noun} thread failed or was stopped."),
            }),
            Ok(ThreadState::WaitingForUser) => Seen::Failed(format!(
                "The {noun} thread stopped to ask a question, and a {noun} has to run without one. Its thread is left as it is in T3 Code."
            )),
            running_or_unknown => {
                if let Err(why) = running_or_unknown {
                    log::debug!(
                        "decisions runner: thread {} ({}) could not be read: {why}",
                        watch.thread,
                        watch.what
                    );
                }
                // Asked in an earlier run of the app, which did not live to
                // hear the answer: the thread is followed for as long as
                // the request would have waited, and not asked again.
                if watch
                    .resubmission_asked_at
                    .is_some_and(|asked| now - asked >= resubmission_wait())
                {
                    return Seen::Failed(format!(
                        "{} It was asked once to hand the report in again, and gave none in time.",
                        no_usable_report(noun)
                    ));
                }
                if now - watch.started_at >= watch.give_up {
                    return Seen::GaveUp(format!(
                        "The {noun} did not finish within {}. Its thread is left as it is in T3 Code.",
                        hours_in_words(watch.give_up)
                    ));
                }
                Seen::Running
            }
        }
    }

    /// Asks a finished thread, once, to hand its report in again, held to
    /// the schema in `schema`. `text` is the fixed request: nothing of
    /// what the thread was given or wrote goes into it. Answers false when
    /// "This computer carries out decisions" was turned off meanwhile:
    /// then nothing is asked and nothing is noted.
    ///
    /// The request waits for the run it starts, for up to
    /// [`REQUEST_OUTPUT_TIMEOUT`]. Every other T3 Code call of a pass is
    /// made in line, one after the other, and nothing else of the runner
    /// moves while one is out: fine for a read (20 s at most) or a start
    /// (three minutes), but a quarter of an hour in line would hold up
    /// every action and every other thread. So this one call runs as a
    /// task of its own. The task holds no lock, the pass goes on at once,
    /// and a later pass picks the answer up ([`Self::look`]); the task
    /// wakes the runner when the answer is there.
    ///
    /// `note` writes to the state that the thread was asked. It runs, and
    /// the state file is written, BEFORE the request is made. Should the
    /// app stop in between, the thread was never asked and its work fails;
    /// it is not asked twice.
    pub(super) fn ask_again(
        self: &Arc<Self>,
        watch: &Watch<'_>,
        schema: PathBuf,
        text: &'static str,
        note: impl FnOnce(&mut RunnerState),
    ) -> bool {
        // Made here from the settings as they are now, and used by the
        // task at once.
        let Some(permit) = self.permit() else {
            return false;
        };
        self.change(note);
        log::info!(
            "decisions runner: thread {} ({}) finished without a usable report in its last message; asked it once to hand the report in again",
            watch.thread,
            watch.what
        );
        let runner = Arc::clone(self);
        let thread = watch.thread.clone();
        let task = tokio::spawn(async move {
            let answer = runner
                .t3
                .request_output(
                    &permit,
                    thread.as_str(),
                    &schema,
                    text,
                    REQUEST_OUTPUT_TIMEOUT,
                )
                .await;
            runner.wake.notify_one();
            answer
        });
        self.resubmissions()
            .insert(watch.key.to_owned(), Resubmission::Waiting(task));
        true
    }

    /// Forgets the request to hand a report in again that is kept under
    /// `key`. A request that is still out ends by itself, and its answer
    /// is then no longer wanted.
    pub(super) fn forget_resubmission(&self, key: &str) {
        self.resubmissions().remove(key);
    }

    /// What came of asking the thread kept under `key` to hand its report
    /// in again, when it was asked in this run of the app. An answer is
    /// kept until the work has ended ([`Self::forget_resubmission`]), so
    /// that a report the register could not take just now is handed in on
    /// a later pass.
    async fn resubmission(&self, key: &str) -> Asked {
        let held = self.resubmissions().remove(key);
        let answer = match held {
            None => return Asked::No,
            Some(Resubmission::Waiting(task)) if !task.is_finished() => {
                self.resubmissions()
                    .insert(key.to_owned(), Resubmission::Waiting(task));
                return Asked::Waiting;
            }
            Some(Resubmission::Waiting(task)) => task.await.unwrap_or_else(|_| {
                Err(ActFailure::unclear(
                    "The request stopped before T3 Code answered.",
                ))
            }),
            Some(Resubmission::Answered(answer)) => answer,
        };
        self.resubmissions()
            .insert(key.to_owned(), Resubmission::Answered(answer.clone()));
        Asked::Answered(answer)
    }
}
