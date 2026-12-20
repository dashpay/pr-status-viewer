//! Runs of roadmap jobs: work a person asks a computer of theirs to do
//! about one epic or one category of the roadmap, such as "What's left?".
//!
//! A run is asked for by a person ([`RoadmapRun::ask`]) and waits in the
//! team's register until a computer of that person's takes it
//! ([`RoadmapRun::claim`]). That computer starts ONE agent thread for it,
//! gives it data only (the run's [`RunInput`], built here) and hands in
//! what it returns ([`RunReport`]), which is checked here against that
//! input and kept as the run's [`RunAnswer`]. Nobody else acts on it: an
//! answer changes no record of the roadmap.
//!
//! Every kind of run has its own input, report and answer, each a variant
//! tagged by `kind` in JSON. What is common to all of them is here: who
//! may ask, take, hand in, fail and stop a run, when a run that waits or
//! runs is given up, and what a screen shows of one ([`RunStateKind`]).
//! [`whats_left`] and [`qa`] are the kinds so far.
//!
//! A run is never restricted: it lives in the team's register only, as
//! the roadmap does.

use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::claim::{Claim, Claimant};
use crate::ids::{CategoryName, DeviceId, EpicId, Login, Repo, RoadmapRunId, ThreadId};
use crate::limits::{
    MAX_BRIEF_FIELD_CHARS, MAX_FAILURE_CHARS, QA_RUN_LEASE_SECONDS, ROADMAP_RUN_LEASE_SECONDS,
    ROADMAP_RUN_WAIT_HOURS, chars,
};
use crate::roadmap::Area;
use crate::validate::Problem;

pub mod qa;
pub mod whats_left;
#[cfg(test)]
mod wire;

pub use qa::{
    CheckSource, CoveringCheck, EpicQaRecord, QaAnswer, QaAsk, QaCheck, QaCoverage, QaCoverageKind,
    QaInput, QaNetwork, QaNetworkKind, QaPart, QaReport, QaRollup, Verdict, VerdictCounts,
};
pub use whats_left::{
    AnswerLine, AnswerRef, LeftLine, NextAction, ReadCommit, RunWorld, WhatsLeftAnswer,
    WhatsLeftInput, WhatsLeftReport,
};

/// What a run is asked to do. Each kind has its own input, report and
/// answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunKind {
    /// "What's left?": what is done and what is left of the epic or the
    /// category, and the work that belongs to it but is not listed.
    WhatsLeft,
    /// QA: the checks asked for, run on a local network of
    /// dashpay/platform, each mapped to the epics it covers.
    Qa,
}

impl RunKind {
    /// Every kind.
    pub const ALL: [RunKind; 2] = [RunKind::WhatsLeft, RunKind::Qa];

    /// The words shown to people, as the heading of its section.
    pub fn label(self) -> &'static str {
        match self {
            RunKind::WhatsLeft => "What's left",
            RunKind::Qa => "QA",
        }
    }
}

/// What a run is about: one epic, one category with its open epics, or
/// everything (every open epic; a QA run only). In JSON it is an object
/// tagged by `kind`, for example `{"kind":"epic","epic":"R-3"}`,
/// `{"kind":"category","category":"pqai"}` or `{"kind":"everything"}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunScope {
    /// One epic.
    Epic {
        /// That epic.
        epic: EpicId,
    },
    /// One category, with its open epics.
    Category {
        /// That category.
        category: CategoryName,
    },
    /// Every open epic of the roadmap, or, when `area` names one, every
    /// open epic in that area (`Epic::effective_areas`). Only a QA run
    /// is asked of it.
    Everything {
        /// Only the open epics in this area. Left out of the JSON when
        /// none is named.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<Area>,
    },
}

impl RunScope {
    /// Every open epic of the roadmap, in every area.
    pub fn everything() -> Self {
        RunScope::Everything { area: None }
    }
}

impl fmt::Display for RunScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunScope::Epic { epic } => write!(f, "epic {epic}"),
            RunScope::Category { category } => write!(f, "category {category}"),
            RunScope::Everything { area: None } => f.write_str("everything"),
            RunScope::Everything { area: Some(area) } => {
                write!(f, "everything in {}", area.label())
            }
        }
    }
}

/// Where a run stands. In JSON it is an object tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunState {
    /// Asked for, and waiting for a computer of the person it is for.
    Asked,
    /// A computer holds it and its thread is at work.
    Running,
    /// Its thread answered, and the answer passed the checks.
    Done {
        /// The answer, as it is kept and shown.
        answer: RunAnswer,
    },
    /// It was tried and did not work, or nobody took it in time.
    Failed {
        /// What went wrong, as one plain sentence.
        error: String,
    },
    /// The person who asked for it stopped it. Nothing its computer hands
    /// in afterwards is taken.
    Stopped {
        /// Who stopped it.
        by: Login,
    },
}

/// Which of the five a run's state is, without what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStateKind {
    /// Waiting for a computer.
    Asked,
    /// A computer runs it.
    Running,
    /// Answered.
    Done,
    /// Did not work.
    Failed,
    /// Stopped by the person who asked.
    Stopped,
}

impl RunStateKind {
    /// Every state.
    pub const ALL: [RunStateKind; 5] = [
        RunStateKind::Asked,
        RunStateKind::Running,
        RunStateKind::Done,
        RunStateKind::Failed,
        RunStateKind::Stopped,
    ];

    /// The words shown to people, on the pill beside a run.
    pub fn label(self) -> &'static str {
        match self {
            RunStateKind::Asked => "Waiting",
            RunStateKind::Running => "Running",
            RunStateKind::Done => "Answered",
            RunStateKind::Failed => "Failed",
            RunStateKind::Stopped => "Stopped",
        }
    }

    /// True while the run waits or runs.
    pub fn is_open(self) -> bool {
        matches!(self, RunStateKind::Asked | RunStateKind::Running)
    }
}

impl RunState {
    /// Which of the five it is.
    pub fn kind(&self) -> RunStateKind {
        match self {
            RunState::Asked => RunStateKind::Asked,
            RunState::Running => RunStateKind::Running,
            RunState::Done { .. } => RunStateKind::Done,
            RunState::Failed { .. } => RunStateKind::Failed,
            RunState::Stopped { .. } => RunStateKind::Stopped,
        }
    }
}

/// What a run's thread is given: data, never instructions. In JSON it is
/// an object tagged by `kind`, the run's kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunInput {
    /// The input of a "What's left?" run.
    WhatsLeft(WhatsLeftInput),
    /// The input of a QA run.
    Qa(QaInput),
}

impl RunInput {
    /// The kind of run this input is for.
    pub fn kind(&self) -> RunKind {
        match self {
            RunInput::WhatsLeft(_) => RunKind::WhatsLeft,
            RunInput::Qa(_) => RunKind::Qa,
        }
    }
}

/// What a computer hands in for a run: its thread's report, exactly as
/// the thread returned it, tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunReport {
    /// The report of a "What's left?" run.
    WhatsLeft(WhatsLeftReport),
    /// The report of a QA run.
    Qa(QaReport),
}

impl RunReport {
    /// The kind of run this report is for.
    pub fn kind(&self) -> RunKind {
        match self {
            RunReport::WhatsLeft(_) => RunKind::WhatsLeft,
            RunReport::Qa(_) => RunKind::Qa,
        }
    }

    /// What the report answers, checked against the input its run was
    /// given. Refused with every problem when it cannot be used: a report
    /// of another kind than its input, or one core's check of that kind
    /// refuses.
    pub fn answer(&self, input: &RunInput) -> Result<RunAnswer, Vec<Problem>> {
        match (self, input) {
            (RunReport::WhatsLeft(report), RunInput::WhatsLeft(input)) => {
                report.answer(input).map(RunAnswer::WhatsLeft)
            }
            (RunReport::Qa(report), RunInput::Qa(input)) => report.answer(input).map(RunAnswer::Qa),
            (RunReport::WhatsLeft(_) | RunReport::Qa(_), _) => Err(vec![Problem::new(
                "report.kind",
                "The report is not of the run's kind.",
            )]),
        }
    }
}

/// What a finished run answered, as it is kept and shown. Tagged by
/// `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunAnswer {
    /// The answer of a "What's left?" run.
    WhatsLeft(WhatsLeftAnswer),
    /// The answer of a QA run.
    Qa(QaAnswer),
}

impl RunAnswer {
    /// The kind of run this answers.
    pub fn kind(&self) -> RunKind {
        match self {
            RunAnswer::WhatsLeft(_) => RunKind::WhatsLeft,
            RunAnswer::Qa(_) => RunKind::Qa,
        }
    }
}

/// One run of a roadmap job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapRun {
    /// Its id, given by the store.
    pub id: RoadmapRunId,
    /// What it is asked to do.
    pub kind: RunKind,
    /// What it is about.
    pub scope: RunScope,
    /// The title of the epic or the category when it was asked about, as
    /// one cleaned line.
    pub title: String,
    /// The repository its thread runs in: the epic's project, or the one
    /// most of the category's open epics are about.
    pub repo: Repo,
    /// Who asked for it.
    pub asked_by: Login,
    /// When.
    pub asked_at: DateTime<Utc>,
    /// Whose computers may run it: the person who asked.
    pub run_by: Login,
    /// Where it stands.
    pub state: RunState,
    /// The hold of the computer that took it, once one did: which device,
    /// its name, and until when. It is not renewed, and it is kept once
    /// the run is over, to say which computer ran it.
    pub claim: Option<Claim>,
    /// The T3 Code thread that ran it, once it is known.
    pub thread: Option<ThreadId>,
    /// The model that thread ran, once it is known.
    pub model: Option<String>,
    /// When it ended: answered, failed or stopped.
    pub ended_at: Option<DateTime<Utc>>,
    /// What its thread was given, once a computer took it. Its report is
    /// checked against this.
    pub input: Option<RunInput>,
    /// What a QA run was asked to test: the branch and the parts. Left out
    /// of the JSON for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qa: Option<QaAsk>,
}

/// Why a run may not be asked for, taken, handed in, failed or stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    /// There is no epic with this id.
    #[error("there is no epic {0}")]
    NoSuchEpic(EpicId),
    /// There is no category with this name.
    #[error("there is no category {0}")]
    NoSuchCategory(CategoryName),
    /// The epic is done or dropped: nothing is left of it to ask about.
    #[error("{0} is closed, so there is nothing left in it to ask about")]
    ClosedEpic(EpicId),
    /// The category holds no open epic.
    #[error("the category {0} has no open epic to ask about")]
    NoOpenEpic(CategoryName),
    /// The roadmap holds no open epic.
    #[error("the roadmap has no open epic to test")]
    NoOpenEpics,
    /// The roadmap holds no open epic in the area.
    #[error("the roadmap has no open epic in the {} area to test", .0.label())]
    NoOpenEpicsIn(Area),
    /// The epic has no project: no repository can be named for the
    /// thread to read.
    #[error(
        "{0} is about no repository, so there is nothing for the thread to read. Set the project of the epic first"
    )]
    NoProject(String),
    /// None of the category's open epics has a project: no repository can
    /// be named for the thread to read.
    #[error("none of the open epics of {0} has a project. Set the project of an epic first")]
    NoProjectInCategory(CategoryName),
    /// The run is for another person's computers.
    #[error("this run is for a computer of {run_by}'s, not of {caller}'s")]
    NotYours {
        /// Whose computers may run it.
        run_by: Login,
        /// Who asked to take it.
        caller: Login,
    },
    /// A computer runs it now, and its hold has not run out.
    #[error("{computer} runs this now, and holds it until {until}")]
    Running {
        /// The computer that runs it.
        computer: String,
        /// When its hold ends.
        until: DateTime<Utc>,
    },
    /// The run is held by another computer.
    #[error("{computer} holds this run, not the computer that is reporting")]
    NotTheHolder {
        /// The computer that holds it.
        computer: String,
    },
    /// Only the person who asked for a run may stop it.
    #[error("only {asked_by}, who asked for it, may stop this run")]
    NotTheAsker {
        /// Who asked for it.
        asked_by: Login,
    },
    /// The run is over: answered, failed, stopped, or given up.
    #[error("this run is already over")]
    Finished,
    /// There is no run with this id.
    #[error("there is no roadmap run {0}")]
    NoSuchRun(RoadmapRunId),
    /// The report, or what came with it, cannot be used.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
}

/// How long a computer holds a run of `kind`: three hours for "What's
/// left?", nine for a QA run, which takes hours.
pub fn run_lease(kind: RunKind) -> TimeDelta {
    let seconds = match kind {
        RunKind::WhatsLeft => ROADMAP_RUN_LEASE_SECONDS,
        RunKind::Qa => QA_RUN_LEASE_SECONDS,
    };
    TimeDelta::try_seconds(seconds).unwrap_or(TimeDelta::zero())
}

/// The title of the epic, the category or everything `scope` names, and
/// the repository a run of `kind` about it runs in, by that kind's rule.
/// Refused with a plain reason when it may not be asked for.
pub fn scope_target(
    kind: RunKind,
    world: &RunWorld<'_>,
    scope: &RunScope,
) -> Result<(String, Repo), RunError> {
    match kind {
        RunKind::WhatsLeft => whats_left::scope_target(world, scope),
        RunKind::Qa => qa::scope_target(world, scope),
    }
}

/// What the thread of `run` is given, built from `world` as it is now:
/// for "What's left?" with `previous`, the run that answered last about
/// the same scope; for QA with what the person asked to test. Refused
/// with a plain reason when the scope is gone.
pub fn build_input(
    world: &RunWorld<'_>,
    run: &RoadmapRun,
    previous: Option<&RoadmapRun>,
) -> Result<RunInput, RunError> {
    match run.kind {
        RunKind::WhatsLeft => {
            whats_left::build_input(world, &run.scope, &run.repo, previous).map(RunInput::WhatsLeft)
        }
        RunKind::Qa => {
            let ask = run.qa.clone().unwrap_or_default();
            qa::build_input(world, &run.scope, &run.repo, &ask).map(RunInput::Qa)
        }
    }
}

/// How long a run waits for a computer before it is given up.
pub fn run_wait() -> TimeDelta {
    TimeDelta::try_hours(ROADMAP_RUN_WAIT_HOURS).unwrap_or(TimeDelta::zero())
}

/// What a run whose computer went away is said to have failed with.
pub const RUN_HOLD_RAN_OUT: &str =
    "The computer that ran it stopped reporting, and its hold ran out.";

/// What a run that no computer took in time is said to have failed with.
pub fn nobody_took_it(run_by: &Login) -> String {
    format!(
        "No computer of {run_by}'s took it within {ROADMAP_RUN_WAIT_HOURS} hours. That computer needs \"This computer carries out decisions\" and the switch for this job on, and T3 Code with a project of the repository."
    )
}

impl RoadmapRun {
    /// A run that `by` asks for now, of `kind` about `scope`, whose thread
    /// would run in `repo`. It waits for a computer of theirs.
    pub fn ask(
        id: RoadmapRunId,
        kind: RunKind,
        scope: RunScope,
        title: String,
        repo: Repo,
        by: &Login,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            kind,
            scope,
            title,
            repo,
            asked_by: by.clone(),
            asked_at: now,
            run_by: by.clone(),
            state: RunState::Asked,
            claim: None,
            thread: None,
            model: None,
            ended_at: None,
            input: None,
            qa: None,
        }
    }

    /// When a run that waits is given up: [`run_wait`] after it was asked.
    pub fn wait_ends_at(&self) -> DateTime<Utc> {
        self.asked_at
            .checked_add_signed(run_wait())
            .unwrap_or(DateTime::<Utc>::MAX_UTC)
    }

    /// Where the run stands at `now`, as a screen shows it: one that
    /// waited too long, or whose computer's hold ran out, shows as failed
    /// before a store has written it so. Its end time with it.
    pub fn state_at(&self, now: DateTime<Utc>) -> (RunState, Option<DateTime<Utc>>) {
        match &self.state {
            RunState::Asked if now >= self.wait_ends_at() => (
                RunState::Failed {
                    error: nobody_took_it(&self.run_by),
                },
                Some(self.wait_ends_at()),
            ),
            RunState::Running => match &self.claim {
                Some(claim) if claim.is_expired(now) => (
                    RunState::Failed {
                        error: RUN_HOLD_RAN_OUT.to_owned(),
                    },
                    Some(claim.expires_at),
                ),
                _ => (self.state.clone(), self.ended_at),
            },
            _ => (self.state.clone(), self.ended_at),
        }
    }

    /// True while the run waits for a computer, or a computer holds it,
    /// at `now`. The person who asked it does not get a second run of the
    /// same kind about the same scope while it is open; another person
    /// does.
    pub fn is_open_at(&self, now: DateTime<Utc>) -> bool {
        self.state_at(now).0.kind().is_open()
    }

    /// Gives up a run that waited too long, or whose computer's hold ran
    /// out: it failed. Answers true when the run is different now. A store
    /// calls it before it writes anything about the run (asking, a claim,
    /// a report, a failure, a stop), and stores the run given up instead:
    /// so a report that comes after the hold ran out is refused, and a run
    /// shown as failed stays failed.
    pub fn give_up_if_expired(&mut self, now: DateTime<Utc>) -> bool {
        if !self.state.kind().is_open() {
            return false;
        }
        let (state, ended_at) = self.state_at(now);
        if state.kind().is_open() {
            return false;
        }
        self.state = state;
        self.ended_at = ended_at;
        true
    }

    /// Checks that a computer of `caller` may take this run at `now`: it
    /// is theirs, and it waits.
    pub fn check_claim(&self, caller: &Login, now: DateTime<Utc>) -> Result<(), RunError> {
        if caller != &self.run_by {
            return Err(RunError::NotYours {
                run_by: self.run_by.clone(),
                caller: caller.clone(),
            });
        }
        match self.state_at(now).0 {
            RunState::Asked => Ok(()),
            RunState::Running => match &self.claim {
                Some(claim) => Err(RunError::Running {
                    computer: claim.computer.clone(),
                    until: claim.expires_at,
                }),
                None => Err(RunError::Finished),
            },
            RunState::Done { .. } | RunState::Failed { .. } | RunState::Stopped { .. } => {
                Err(RunError::Finished)
            }
        }
    }

    /// The computer `device` (named `computer`) of `caller` takes the run
    /// at `now`, for the [`run_lease`] of its kind, and its thread is to be
    /// given `input`.
    pub fn claim(
        &mut self,
        caller: &Login,
        device: &DeviceId,
        computer: &str,
        input: RunInput,
        now: DateTime<Utc>,
    ) -> Result<(), RunError> {
        self.check_claim(caller, now)?;
        if input.kind() != self.kind {
            return Err(RunError::Invalid(vec![Problem::new(
                "input",
                "The input is not of the run's kind.",
            )]));
        }
        self.claim = Some(
            Claimant {
                device,
                computer,
                lease: run_lease(self.kind),
            }
            .claim(now),
        );
        self.state = RunState::Running;
        self.input = Some(input);
        Ok(())
    }

    /// The register could not build what the thread is given when a
    /// computer came to take the run: the epic or the category changed
    /// since it was asked about. The run fails with `why`, and nothing is
    /// started for it.
    pub fn fail_unclaimable(&mut self, why: &str, now: DateTime<Utc>) {
        self.state = RunState::Failed {
            error: why.trim().chars().take(MAX_FAILURE_CHARS).collect(),
        };
        self.ended_at = Some(now);
    }

    /// Only the computer that holds a run in flight reports on it. This
    /// looks at the run as stored: a store gives up a run whose hold ran
    /// out first ([`RoadmapRun::give_up_if_expired`]), so a report that
    /// comes after that is refused, as the run shows as failed by then.
    pub fn check_holder(&self, device: &DeviceId) -> Result<(), RunError> {
        if !matches!(self.state, RunState::Running) {
            return Err(RunError::Finished);
        }
        match &self.claim {
            Some(claim) if &claim.device == device => Ok(()),
            Some(claim) => Err(RunError::NotTheHolder {
                computer: claim.computer.clone(),
            }),
            None => Err(RunError::Finished),
        }
    }

    /// Checks a claim made a second time with the key this run was taken
    /// with, by the computer `device`: the first answer was lost on the
    /// way. The computer that holds the run gets it again, for as long as
    /// its hold lasts. Refused when the run is over or another computer's,
    /// and once the hold has run out.
    pub fn check_claimed_again(
        &self,
        device: &DeviceId,
        now: DateTime<Utc>,
    ) -> Result<(), RunError> {
        self.check_holder(device)?;
        if self
            .claim
            .as_ref()
            .is_none_or(|claim| claim.is_expired(now))
        {
            return Err(RunError::Finished);
        }
        Ok(())
    }

    /// The answer `report` gives, for the computer `device` to hand in
    /// with the model's name. Refused when the run is over or another
    /// computer's, and when the report does not fit the input the run's
    /// thread was given: every problem is named. Nothing has changed then,
    /// and the run stays held, for its computer to fail.
    pub fn accept(
        &self,
        device: &DeviceId,
        report: &RunReport,
        model: &str,
    ) -> Result<RunAnswer, RunError> {
        self.check_holder(device)?;
        let mut problems: Vec<Problem> = model_problem(model).into_iter().collect();
        let Some(input) = &self.input else {
            return Err(RunError::Finished);
        };
        if report.kind() != self.kind {
            problems.push(Problem::new(
                "report.kind",
                "The report is not of the run's kind.",
            ));
            return Err(RunError::Invalid(problems));
        }
        match report.answer(input) {
            Ok(answer) if problems.is_empty() => Ok(answer),
            Ok(_) => Err(RunError::Invalid(problems)),
            Err(mut found) => {
                problems.append(&mut found);
                Err(RunError::Invalid(problems))
            }
        }
    }

    /// Records the answer [`RoadmapRun::accept`] gave.
    pub fn finish(
        &mut self,
        device: &DeviceId,
        answer: RunAnswer,
        thread: ThreadId,
        model: &str,
        now: DateTime<Utc>,
    ) -> Result<(), RunError> {
        self.check_holder(device)?;
        self.state = RunState::Done { answer };
        self.thread = Some(thread);
        self.model = Some(model.trim().to_owned());
        self.ended_at = Some(now);
        Ok(())
    }

    /// Records that the run was tried and did not work. Only the computer
    /// that holds it may say so.
    pub fn fail(
        &mut self,
        device: &DeviceId,
        error: &str,
        thread: Option<ThreadId>,
        now: DateTime<Utc>,
    ) -> Result<(), RunError> {
        self.check_holder(device)?;
        self.state = RunState::Failed {
            error: error.trim().chars().take(MAX_FAILURE_CHARS).collect(),
        };
        if thread.is_some() {
            self.thread = thread;
        }
        self.ended_at = Some(now);
        Ok(())
    }

    /// `by` stops the run at `now`, while it waits or runs. Only the person
    /// who asked for it may. Its computer then starts and sends nothing
    /// more for it, and whatever it hands in is refused.
    pub fn stop(&mut self, by: &Login, now: DateTime<Utc>) -> Result<(), RunError> {
        if by != &self.asked_by {
            return Err(RunError::NotTheAsker {
                asked_by: self.asked_by.clone(),
            });
        }
        if !self.state.kind().is_open() {
            return Err(RunError::Finished);
        }
        self.state = RunState::Stopped { by: by.clone() };
        self.ended_at = Some(now);
        Ok(())
    }

    /// The answer, once the run has one.
    pub fn answer(&self) -> Option<&RunAnswer> {
        match &self.state {
            RunState::Done { answer } => Some(answer),
            _ => None,
        }
    }
}

/// Checks what comes with a report: the model's name.
fn model_problem(model: &str) -> Option<Problem> {
    let model = model.trim();
    if model.is_empty() {
        Some(Problem::new("model", "The model's name is empty."))
    } else if chars(model) > MAX_BRIEF_FIELD_CHARS {
        Some(Problem::new(
            "model",
            format!(
                "The model's name is {} characters long; the most is {MAX_BRIEF_FIELD_CHARS}.",
                chars(model)
            ),
        ))
    } else {
        None
    }
}

/// The open run of `kind` about `scope` that `by` asked for, among `runs`
/// at `now`, when there is one: they do not get a second one while it
/// waits or runs. Another person's open run is not theirs, and does not
/// stop them from asking: each run is answered by its asker's computers.
pub fn open_run<'a>(
    runs: &'a [RoadmapRun],
    kind: RunKind,
    scope: &RunScope,
    by: &Login,
    now: DateTime<Utc>,
) -> Option<&'a RoadmapRun> {
    runs.iter().rev().find(|run| {
        run.kind == kind && &run.scope == scope && &run.asked_by == by && run.is_open_at(now)
    })
}

/// The run that answered last of `kind` about `scope` among `runs`, which
/// are in the order they were asked for, whoever asked it.
pub fn last_answer<'a>(
    runs: &'a [RoadmapRun],
    kind: RunKind,
    scope: &RunScope,
) -> Option<&'a RoadmapRun> {
    runs.iter()
        .filter(|run| run.kind == kind && &run.scope == scope && run.answer().is_some())
        .max_by_key(|run| run.ended_at)
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, Utc};

    use super::*;
    use crate::roadmap::testing::noon;
    use crate::testing::{login, repo};

    /// Noon UTC on that day of December 2026.
    pub(crate) fn december(day: u32) -> DateTime<Utc> {
        noon(2026, 12, day)
    }

    /// `run_<number>`: Sam asks "What's left?" of `scope` at noon on
    /// 2026-12-20, to run in dashpay/platform.
    pub(crate) fn asked(number: u64, scope: RunScope) -> RoadmapRun {
        RoadmapRun::ask(
            RoadmapRunId::parse(&format!("run_{number}")).unwrap(),
            RunKind::WhatsLeft,
            scope,
            "Post-quantum identity keys".to_owned(),
            repo("dashpay/platform"),
            &login("sam"),
            december(20),
        )
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::testing::{asked, december};
    use super::*;
    use crate::roadmap::testing::{category, id};
    use crate::testing::{device, login, thread};

    fn epic_scope() -> RunScope {
        RunScope::Epic { epic: id(3) }
    }

    fn input() -> RunInput {
        RunInput::WhatsLeft(whats_left::testing::input())
    }

    fn report() -> RunReport {
        RunReport::WhatsLeft(whats_left::testing::report())
    }

    #[test]
    fn should_write_kinds_scopes_and_states_as_the_ui_reads_them() {
        assert_eq!(
            serde_json::to_value(RunKind::WhatsLeft).unwrap(),
            "whatsLeft"
        );
        assert_eq!(
            serde_json::to_value(epic_scope()).unwrap(),
            serde_json::json!({"kind": "epic", "epic": "R-3"})
        );
        assert_eq!(
            serde_json::to_value(RunScope::Category {
                category: category("pqai")
            })
            .unwrap(),
            serde_json::json!({"kind": "category", "category": "pqai"})
        );
        assert_eq!(
            serde_json::to_value(RunState::Stopped { by: login("sam") }).unwrap(),
            serde_json::json!({"state": "stopped", "by": "sam"})
        );
        assert_eq!(
            RunStateKind::ALL.map(RunStateKind::label),
            ["Waiting", "Running", "Answered", "Failed", "Stopped"]
        );
        assert_eq!(RunKind::WhatsLeft.label(), "What's left");
        assert_eq!(epic_scope().to_string(), "epic R-3");
    }

    #[test]
    fn should_wait_for_a_computer_of_the_asker_and_give_up_after_a_day() {
        let run = asked(1, epic_scope());
        assert_eq!(run.run_by, login("sam"));
        assert!(run.is_open_at(december(20)));
        assert_eq!(run.check_claim(&login("sam"), december(20)), Ok(()));
        assert!(matches!(
            run.check_claim(&login("ana"), december(20)),
            Err(RunError::NotYours { .. })
        ));
        let late = december(21);
        assert!(!run.is_open_at(late));
        let (state, ended) = run.state_at(late);
        assert_eq!(
            state,
            RunState::Failed {
                error: nobody_took_it(&login("sam"))
            }
        );
        assert_eq!(ended, Some(december(21)));
        assert_eq!(
            run.check_claim(&login("sam"), late),
            Err(RunError::Finished)
        );
        let mut gone = run.clone();
        assert!(gone.give_up_if_expired(late));
        assert_eq!(gone.state, state);
        assert!(!gone.give_up_if_expired(late));
        assert!(nobody_took_it(&login("sam")).starts_with("No computer of sam's took it"));
    }

    #[test]
    fn should_be_taken_by_one_computer_which_alone_reports() {
        let mut run = asked(1, epic_scope());
        let now = december(20) + TimeDelta::minutes(1);
        run.claim(
            &login("sam"),
            &device("mac"),
            "Sam's Mac Studio",
            input(),
            now,
        )
        .unwrap();
        assert_eq!(run.state, RunState::Running);
        let claim = run.claim.clone().unwrap();
        assert_eq!(claim.computer, "Sam's Mac Studio");
        assert_eq!(claim.expires_at, now + TimeDelta::hours(3));
        // A second computer cannot take it while the hold lasts.
        assert_eq!(
            run.check_claim(&login("sam"), now),
            Err(RunError::Running {
                computer: "Sam's Mac Studio".to_owned(),
                until: claim.expires_at,
            })
        );
        assert_eq!(run.check_claimed_again(&device("mac"), now), Ok(()));
        assert!(matches!(
            run.check_claimed_again(&device("laptop"), now),
            Err(RunError::NotTheHolder { .. })
        ));
        assert_eq!(
            run.check_claimed_again(&device("mac"), claim.expires_at),
            Err(RunError::Finished)
        );
        assert!(matches!(
            run.accept(&device("laptop"), &report(), "claude-opus-5-5"),
            Err(RunError::NotTheHolder { .. })
        ));
        assert!(matches!(
            run.accept(&device("mac"), &report(), " "),
            Err(RunError::Invalid(problems)) if problems[0].field == "model"
        ));
        let answer = run
            .accept(&device("mac"), &report(), "claude-opus-5-5")
            .unwrap();
        assert_eq!(answer.kind(), RunKind::WhatsLeft);
        let done = now + TimeDelta::minutes(40);
        run.finish(
            &device("mac"),
            answer,
            thread("thr_left"),
            " claude-opus-5-5 ",
            done,
        )
        .unwrap();
        assert_eq!(run.state.kind(), RunStateKind::Done);
        assert_eq!(run.ended_at, Some(done));
        assert_eq!(run.model.as_deref(), Some("claude-opus-5-5"));
        assert!(run.answer().is_some());
        // Over: nothing more is taken.
        assert_eq!(
            run.fail(&device("mac"), "late", None, done),
            Err(RunError::Finished)
        );
        assert_eq!(run.stop(&login("sam"), done), Err(RunError::Finished));
    }

    #[test]
    fn should_give_up_a_run_whose_computer_went_away() {
        let mut run = asked(1, epic_scope());
        run.claim(&login("sam"), &device("mac"), "Mac", input(), december(20))
            .unwrap();
        let later = december(20) + TimeDelta::hours(4);
        assert!(!run.is_open_at(later));
        // A store gives it up before it takes a report, which is then
        // refused.
        assert!(run.give_up_if_expired(later));
        assert_eq!(
            run.state,
            RunState::Failed {
                error: RUN_HOLD_RAN_OUT.to_owned()
            }
        );
        assert_eq!(run.ended_at, Some(december(20) + TimeDelta::hours(3)));
        assert_eq!(run.check_holder(&device("mac")), Err(RunError::Finished));
    }

    #[test]
    fn should_let_only_the_asker_stop_a_run_that_waits_or_runs() {
        let mut run = asked(1, epic_scope());
        assert_eq!(
            run.stop(&login("ana"), december(20)),
            Err(RunError::NotTheAsker {
                asked_by: login("sam")
            })
        );
        run.claim(&login("sam"), &device("mac"), "Mac", input(), december(20))
            .unwrap();
        run.stop(&login("SAM"), december(20) + TimeDelta::minutes(5))
            .unwrap();
        assert_eq!(run.state, RunState::Stopped { by: login("SAM") });
        // What its computer hands in afterwards is refused.
        assert_eq!(
            run.accept(&device("mac"), &report(), "m"),
            Err(RunError::Finished)
        );
        assert_eq!(
            run.fail(&device("mac"), "x", None, december(20)),
            Err(RunError::Finished)
        );
        let mut waiting = asked(2, epic_scope());
        waiting.stop(&login("sam"), december(20)).unwrap();
        assert_eq!(waiting.state.kind(), RunStateKind::Stopped);
    }

    #[test]
    fn should_fail_with_the_computers_sentence_cut_to_its_limit() {
        let mut run = asked(1, epic_scope());
        run.claim(&login("sam"), &device("mac"), "Mac", input(), december(20))
            .unwrap();
        let long = "x".repeat(MAX_FAILURE_CHARS + 10);
        run.fail(&device("mac"), &long, Some(thread("thr_1")), december(20))
            .unwrap();
        match &run.state {
            RunState::Failed { error } => assert_eq!(error.chars().count(), MAX_FAILURE_CHARS),
            other => panic!("{other:?}"),
        }
        assert_eq!(run.thread, Some(thread("thr_1")));
        let mut gone = asked(2, epic_scope());
        gone.fail_unclaimable(" The category pqai was removed. ", december(20));
        assert_eq!(
            gone.state,
            RunState::Failed {
                error: "The category pqai was removed.".to_owned()
            }
        );
    }

    #[test]
    fn should_find_the_open_run_and_the_last_answer_of_a_scope() {
        let mut first = asked(1, epic_scope());
        first
            .claim(&login("sam"), &device("mac"), "Mac", input(), december(20))
            .unwrap();
        let answer = first.accept(&device("mac"), &report(), "m").unwrap();
        first
            .finish(&device("mac"), answer, thread("t"), "m", december(20))
            .unwrap();
        let second = asked(2, epic_scope());
        let other = asked(
            3,
            RunScope::Category {
                category: category("pqai"),
            },
        );
        let runs = vec![first.clone(), second.clone(), other];
        let now = december(20) + TimeDelta::hours(1);
        let sam = login("sam");
        assert_eq!(
            open_run(&runs, RunKind::WhatsLeft, &epic_scope(), &sam, now).map(|run| &run.id),
            Some(&second.id)
        );
        // Sam's open run is Sam's: Ana has none, and may ask her own.
        assert!(open_run(&runs, RunKind::WhatsLeft, &epic_scope(), &login("ana"), now).is_none());
        assert_eq!(
            last_answer(&runs, RunKind::WhatsLeft, &epic_scope()).map(|run| &run.id),
            Some(&first.id)
        );
        // A day later the second has waited too long and is not open.
        assert!(open_run(&runs, RunKind::WhatsLeft, &epic_scope(), &sam, december(22)).is_none());
    }

    #[test]
    fn should_refuse_a_report_of_another_kind_than_its_input() {
        // The tag is what keeps two kinds apart.
        let json = serde_json::to_value(report()).unwrap();
        assert_eq!(json["kind"], "whatsLeft");
        let read: RunReport = serde_json::from_value(json).unwrap();
        assert_eq!(read, report());
        let mut unknown = serde_json::to_value(report()).unwrap();
        unknown["kind"] = "qa".into();
        assert!(serde_json::from_value::<RunReport>(unknown).is_err());
        // A QA report for a "What's left?" input, and the other way round.
        let qa_report = RunReport::Qa(qa::testing::report());
        assert!(matches!(
            qa_report.answer(&input()),
            Err(problems) if problems[0].field == "report.kind"
        ));
        assert!(
            report()
                .answer(&RunInput::Qa(qa::testing::input()))
                .is_err()
        );
        let mut run = asked(1, epic_scope());
        run.claim(&login("sam"), &device("mac"), "Mac", input(), december(20))
            .unwrap();
        assert!(matches!(
            run.accept(&device("mac"), &qa_report, "m"),
            Err(RunError::Invalid(problems)) if problems[0].field == "report.kind"
        ));
    }

    #[test]
    fn should_hold_a_qa_run_for_nine_hours_and_ask_it_of_everything() {
        assert_eq!(RunKind::Qa.label(), "QA");
        assert_eq!(serde_json::to_value(RunKind::Qa).unwrap(), "qa");
        assert_eq!(
            serde_json::to_value(RunScope::everything()).unwrap(),
            serde_json::json!({"kind": "everything"})
        );
        assert_eq!(RunScope::everything().to_string(), "everything");
        assert_eq!(run_lease(RunKind::WhatsLeft), TimeDelta::hours(3));
        assert_eq!(run_lease(RunKind::Qa), TimeDelta::hours(9));
        let mut run = RoadmapRun::ask(
            RoadmapRunId::parse("run_9").unwrap(),
            RunKind::Qa,
            RunScope::everything(),
            "Everything".to_owned(),
            crate::testing::repo("dashpay/platform"),
            &login("sam"),
            december(20),
        );
        run.qa = Some(QaAsk::default());
        run.claim(
            &login("sam"),
            &device("mac"),
            "Mac",
            RunInput::Qa(qa::testing::input()),
            december(20),
        )
        .unwrap();
        assert_eq!(
            run.claim.as_ref().unwrap().expires_at,
            december(20) + TimeDelta::hours(9)
        );
        let json = serde_json::to_value(&run).unwrap();
        assert_eq!(json["qa"]["parts"][0], "testSuite");
        // A "What's left?" run has no `qa` in its JSON at all.
        let plain = serde_json::to_value(asked(1, epic_scope())).unwrap();
        assert!(plain.get("qa").is_none());
    }
}
