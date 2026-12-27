//! Values the tests of this crate, and of the crates that build on it,
//! start from: a fixed clock and a complete filing.

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use decisions_core::decision::{DecisionOption, OptionEffort, OptionSource, Pick, Visibility};
use decisions_core::filing::NewDecision;
use decisions_core::grading::{
    Confidence, GradingReport, OptionGrade, Score, Scores, VerifiedFact,
};
use decisions_core::ids::{IdempotencyKey, Login, OptionId, Repo, ThreadId};
use decisions_core::{Decision, Level};

/// Noon UTC on 2026-12-16, plus `minutes`.
pub fn at(minutes: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 16, 12, 0, 0)
        .single()
        .unwrap_or_default()
        + TimeDelta::minutes(minutes)
}

/// A login. Panics on text that is not one: a test's own mistake.
pub fn login(text: &str) -> Login {
    Login::parse(text).unwrap_or_else(|error| panic!("{error}"))
}

/// A thread id.
pub fn thread(text: &str) -> ThreadId {
    ThreadId::parse(text).unwrap_or_else(|error| panic!("{error}"))
}

/// An option id.
pub fn option_id(text: &str) -> OptionId {
    OptionId::parse(text).unwrap_or_else(|error| panic!("{error}"))
}

/// An idempotency key made from a short name.
pub fn key(name: &str) -> IdempotencyKey {
    IdempotencyKey::parse(&format!("key-{name}-0000")).unwrap_or_else(|error| panic!("{error}"))
}

/// A complete option with one pro and one con.
pub fn option(id: &str) -> DecisionOption {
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

/// A complete team filing for `decider` to answer, with options A and B,
/// where the author picks A.
pub fn filing_for(decider: &str) -> NewDecision {
    NewDecision {
        question: "Which host should the service run on?".to_owned(),
        why_it_matters: "It sets who can reach the register and who keeps it running.".to_owned(),
        decider: Some(login(decider)),
        project: Some(Repo::parse("dashpay/platform").unwrap_or_else(|error| panic!("{error}"))),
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

/// The same filing as a restricted one.
pub fn restricted(filing: NewDecision) -> NewDecision {
    NewDecision {
        visibility: Visibility::Restricted,
        ..filing
    }
}

/// The same filing with another question.
pub fn asking(filing: NewDecision, question: &str) -> NewDecision {
    NewDecision {
        question: question.to_owned(),
        ..filing
    }
}

fn score(value: u8) -> Score {
    Score::new(value).unwrap_or_else(|error| panic!("{error}"))
}

/// A valid grading report for `decision`: one grade per option, and a pick
/// of the second option.
pub fn report_for(decision: &Decision) -> GradingReport {
    GradingReport {
        grades: decision
            .options
            .iter()
            .map(|option| OptionGrade {
                option: option.id.clone(),
                scores: Scores {
                    fit: score(8),
                    long_term: Some(score(8)),
                    safety: score(8),
                    undo: score(7),
                    effort: score(6),
                    speed: score(7),
                    rules: score(8),
                },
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
