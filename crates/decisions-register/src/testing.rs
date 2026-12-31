//! Fixtures shared by the unit tests: a fixed clock, a team, and the steps
//! most tests begin with.

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use decisions_core::api::{
    ClaimRequest, CompleteJobRequest, DecisionView, FileDecisionRequest, ListJobsQuery,
    RecordOutcomeRequest, RegradeRequest,
};
use decisions_core::decision::{
    Decision, DecisionOption, OptionEffort, OptionSource, Pick, Visibility,
};
use decisions_core::filing::NewDecision;
use decisions_core::grading::{
    Confidence, GradingReport, OptionGrade, Score, Scores, VerifiedFact,
};
use decisions_core::ids::{
    CommitSha, DecisionId, DeviceId, IdempotencyKey, Login, OptionId, Repo, StoreKind, ThreadId,
};
use decisions_core::outcome::Answer;
use decisions_core::{Action, Level};

use crate::{Caller, Register, SqliteStore};

/// Noon UTC on 2026-12-16, plus `minutes`.
pub(crate) fn at(minutes: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 16, 12, 0, 0).unwrap() + TimeDelta::minutes(minutes)
}

pub(crate) fn login(text: &str) -> Login {
    Login::parse(text).unwrap()
}

pub(crate) fn repo(text: &str) -> Repo {
    Repo::parse(text).unwrap()
}

/// A full commit id made of one hexadecimal digit repeated.
pub(crate) fn sha(digit: char) -> CommitSha {
    CommitSha::parse(&digit.to_string().repeat(40)).unwrap()
}

pub(crate) fn option_id(text: &str) -> OptionId {
    OptionId::parse(text).unwrap()
}

pub(crate) fn thread(text: &str) -> ThreadId {
    ThreadId::parse(text).unwrap()
}

pub(crate) fn key(text: &str) -> IdempotencyKey {
    IdempotencyKey::parse(text).unwrap()
}

pub(crate) fn did(text: &str) -> DecisionId {
    DecisionId::parse(text).unwrap()
}

/// A person signed in through a browser.
pub(crate) fn person(name: &str) -> Caller {
    Caller::person(login(name))
}

/// A person on their own computer, `mac-<name>`.
pub(crate) fn mac(name: &str) -> Caller {
    on(name, &format!("mac-{name}"))
}

/// A person on a named computer.
pub(crate) fn on(name: &str, device: &str) -> Caller {
    Caller::on_device(
        login(name),
        DeviceId::parse(device).unwrap(),
        format!("{name}'s {device}"),
    )
}

/// The team's register in memory, with `sam` (an admin), `ana` and `bob`
/// on the list.
pub(crate) fn team() -> Register {
    let register = Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Service).unwrap();
    for name in ["sam", "ana", "bob"] {
        register
            .operator_add_person(&login(name), false, crate::Marks::default(), at(-60))
            .unwrap();
    }
    register
}

/// A local register in memory.
pub(crate) fn local() -> Register {
    Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Local).unwrap()
}

/// A complete option with one pro and one con.
pub(crate) fn option(id: &str) -> DecisionOption {
    DecisionOption {
        id: option_id(id),
        title: format!("Option {id}"),
        what_it_means: format!("What {id} means."),
        pros: vec![format!("Pro of {id}.")],
        cons: vec![format!("Con of {id}.")],
        what_happens_next: format!("Next for {id}."),
        effort: OptionEffort::Small,
        can_be_undone: true,
        source: OptionSource::Filer,
    }
}

/// A complete team filing for `sam` to answer, with options A and B, where
/// the author picks A.
pub(crate) fn filing() -> NewDecision {
    NewDecision {
        question: "Which host should the service run on?".to_owned(),
        why_it_matters: "It sets who can reach the register and who keeps it running.".to_owned(),
        decider: Some(login("sam")),
        project: Some(repo("dashpay/platform")),
        area: None,
        cannot_be_undone: false,
        grading_depth: Default::default(),
        options: vec![option("A"), option("B")],
        author_pick: Some(Pick {
            option: option_id("A"),
            reason: "A is the least to operate.".to_owned(),
        }),
        links: Vec::new(),
        linked_decisions: Vec::new(),
        read_at: Vec::new(),
        due_at: None,
        visibility: Visibility::Team,
    }
}

/// The same filing as a local one.
pub(crate) fn local_filing() -> NewDecision {
    NewDecision {
        visibility: Visibility::Local,
        ..filing()
    }
}

/// Files `filing` as `who`, with a key made from `name`.
pub(crate) fn file(
    register: &Register,
    who: &Caller,
    name: &str,
    filing: NewDecision,
    minute: i64,
) -> DecisionView {
    register
        .file_decision(
            who,
            FileDecisionRequest {
                key: key(&format!("key-{name}-0000")),
                filing,
                thread: Some(thread("t-filer")),
                moved: None,
            },
            at(minute),
        )
        .unwrap()
        .decision
}

/// Seven scores in the order fit, long term, safety, undo, effort, speed,
/// rules.
fn scores(values: [u8; 7]) -> Scores {
    let [fit, long_term, safety, undo, effort, speed, rules] =
        values.map(|value| Score::new(value).unwrap());
    Scores {
        fit,
        long_term: Some(long_term),
        safety,
        undo,
        effort,
        speed,
        rules,
    }
}

/// A valid report for `decision`: one grade per option, and a pick of the
/// second option.
pub(crate) fn report_for(decision: &Decision) -> GradingReport {
    GradingReport {
        grades: decision
            .options
            .iter()
            .map(|option| OptionGrade {
                option: option.id.clone(),
                scores: scores([8, 8, 8, 7, 6, 7, 8]),
                pros: vec![format!("Checked pro of {}.", option.id)],
                cons: vec![format!("Checked con of {}.", option.id)],
            })
            .collect(),
        added_options: Vec::new(),
        pick: Pick {
            option: decision.options[1].id.clone(),
            reason: "It frees the blocked work sooner.".to_owned(),
        },
        confidence: Confidence::Medium,
        verified: vec![VerifiedFact {
            fact: "The limit is checked in validation.".to_owned(),
            links: vec![
                "https://github.com/dashpay/platform/blob/aaaaaaa/src/lib.rs#L10".to_owned(),
            ],
        }],
        unverified: Vec::new(),
        would_change_mind: vec!["A measured cost above one day of work.".to_owned()],
        conflicts: Vec::new(),
        proposed_level: Level::Medium,
        proposed_cannot_be_undone: false,
    }
}

/// Runs a grading of the decision on `grader`'s computer: asks for one
/// when no job is waiting (nothing else ever does), takes the job, and
/// hands in a valid report that read what the job said to read.
pub(crate) fn grade(
    register: &Register,
    grader: &Caller,
    decision: &DecisionId,
    minute: i64,
) -> DecisionView {
    register
        .request_regrade(grader, decision, RegradeRequest::default(), at(minute))
        .unwrap();
    let jobs = register
        .list_jobs(
            grader,
            ListJobsQuery {
                claimable: Some(false),
            },
            at(minute),
        )
        .unwrap()
        .jobs;
    let job = jobs
        .iter()
        .find(|job| &job.decision == decision && !job.is_finished())
        .expect("the decision has a grading job waiting");
    let claimed = register
        .claim_job(grader, &job.id, ClaimRequest::default(), at(minute))
        .unwrap();
    let held = register
        .read_decision(grader, decision, at(minute))
        .unwrap()
        .decision
        .decision;
    register
        .complete_job(
            grader,
            &job.id,
            CompleteJobRequest {
                report: report_for(&held),
                model: "claude-fable-5-2".to_owned(),
                read_at: claimed.input.read_at,
                thread: thread("t-grader"),
            },
            at(minute),
        )
        .unwrap()
        .decision
}

/// Files a decision as `ana` on her computer and has it graded there. It
/// waits for `sam`, as every decision does from its filing.
pub(crate) fn filed_and_graded(
    register: &Register,
    name: &str,
    filing: NewDecision,
) -> DecisionView {
    let filed = file(register, &mac("ana"), name, filing, 0);
    grade(register, &mac("ana"), &filed.decision.id, 10)
}

/// Records `sam`'s answer, option `option`, and returns the actions it
/// planned.
pub(crate) fn decide(
    register: &Register,
    decision: &DecisionView,
    option: &str,
    minute: i64,
) -> Vec<Action> {
    register
        .record_outcome(
            &person("sam"),
            &decision.decision.id,
            RecordOutcomeRequest {
                expected_version: decision.decision.version,
                answer: Answer::option(option_id(option)),
                note: Some("Go ahead.".to_owned()),
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
            at(minute),
        )
        .unwrap()
        .actions
}
