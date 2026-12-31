//! Fixtures shared by the unit tests.

use chrono::{DateTime, TimeDelta, TimeZone, Utc};

use crate::decision::{
    Actor, Decision, DecisionOption, Importance, Level, OptionEffort, OptionSource, Pick,
    Visibility,
};
use crate::filing::NewDecision;
use crate::grading::{
    Confidence, GradedBy, Grading, GradingDepth, GradingEffort, GradingReport, OptionGrade, Score,
    Scores, VerifiedFact,
};
use crate::ids::{
    CardId, CommitSha, DecisionId, DeviceId, LinkId, Login, OptionId, Repo, ThreadId,
};
use crate::link::{ThreadEffort, WorkBrief};
use crate::status::Status;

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

pub(crate) fn link_id(text: &str) -> LinkId {
    LinkId::parse(text).unwrap()
}

pub(crate) fn thread(text: &str) -> ThreadId {
    ThreadId::parse(text).unwrap()
}

pub(crate) fn card(text: &str) -> CardId {
    CardId::parse(text).unwrap()
}

pub(crate) fn device(text: &str) -> DeviceId {
    DeviceId::parse(text).unwrap()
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

pub(crate) fn brief(title: &str) -> WorkBrief {
    WorkBrief {
        title: title.to_owned(),
        t3_project: "/Users/sam/src/platform".to_owned(),
        base_branch: "v5.2-dev".to_owned(),
        provider: "claudeAgent_cliproxy".to_owned(),
        model: "claude-fable-5-2".to_owned(),
        effort: ThreadEffort::High,
        prompt: format!("{title}, then open a pull request."),
    }
}

/// A complete team filing with options A and B, where the author picks A.
pub(crate) fn filing() -> NewDecision {
    NewDecision {
        question: "Which host should the service run on?".to_owned(),
        why_it_matters: "It sets who can reach the register and who keeps it running.".to_owned(),
        decider: Some(login("sam")),
        project: Some(repo("dashpay/pr-status-viewer")),
        area: None,
        cannot_be_undone: false,
        grading_depth: GradingDepth::Full,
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

/// A team decision `D-<number>`: a draft at version 1, decided by `sam`,
/// filed by a thread for `ana`, with options A and B, where the author
/// picks A. Not graded.
pub(crate) fn decision(number: u64) -> Decision {
    Decision {
        id: DecisionId::service(number),
        question: format!("Which way should number {number} go?"),
        why_it_matters: format!("It settles how number {number} is built."),
        decider: login("sam"),
        filed_by: Actor::thread(login("ana"), thread("t-filer")),
        project: Some(repo("dashpay/platform")),
        area: None,
        importance: Importance::computed(Level::Low),
        cannot_be_undone: false,
        grading_depth: GradingDepth::Full,
        options: vec![option("A"), option("B")],
        author_pick: Some(Pick {
            option: option_id("A"),
            reason: "A is the least work.".to_owned(),
        }),
        links: Vec::new(),
        linked_decisions: Vec::new(),
        read_at: Vec::new(),
        due_at: None,
        visibility: Visibility::Team,
        status: Status::Draft,
        closed_by_agent: None,
        moved_by_agent: None,
        together: None,
        outcome: None,
        grading: None,
        version: 1,
        created_at: at(0),
        updated_at: at(0),
    }
}

/// Seven scores in the order fit, long term, safety, undo, effort, speed,
/// rules.
pub(crate) fn scores(values: [u8; 7]) -> Scores {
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

/// The six scores of a grading made before the long term value existed,
/// in the order fit, safety, undo, effort, speed, rules.
pub(crate) fn older_scores(values: [u8; 6]) -> Scores {
    let [fit, safety, undo, effort, speed, rules] = values.map(|value| Score::new(value).unwrap());
    Scores {
        fit,
        long_term: None,
        safety,
        undo,
        effort,
        speed,
        rules,
    }
}

/// A valid report for `decision`: one grade per option, in order, and a
/// pick of the second option (B for the fixtures above).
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

/// A stored grading of `decision`, received ten minutes in, that read the
/// decision's current "read at" list.
pub(crate) fn grading_for(decision: &Decision) -> Grading {
    Grading {
        report: report_for(decision),
        model: "claude-fable-5-2".to_owned(),
        effort: GradingEffort::High,
        read_at: decision.read_at.clone(),
        thread: thread("t-grader"),
        graded_at: at(10),
        graded_by: Some(GradedBy {
            login: login("ana"),
            computer: Some("Ana's Mac".to_owned()),
        }),
        asked_at: None,
    }
}

/// The decision with a grading attached. The status and version are left
/// as they were.
pub(crate) fn graded(mut decision: Decision) -> Decision {
    decision.grading = Some(grading_for(&decision));
    decision
}
