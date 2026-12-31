//! Decisions, and the expectations, questions and epics beside them, as
//! plain text. The exchange and trace say when an agent spoke.

use chrono::{DateTime, Utc};
use decisions_client::Unavailable;
use decisions_core::api::{DecisionView, EpicView, ExpectationView, QuestionView, RoadmapRunView};
use decisions_core::decision::{
    ClosedByAgent, DecisionOption, MovedByAgent, OptionEffort, Visibility,
};
use decisions_core::expectation::{
    About, Cause, Expectation, SetByAgent, Step as ExpectationStep,
    StepKind as ExpectationStepKind, Team, Trace,
};
use decisions_core::ids::{Login, ThreadId};
use decisions_core::job::{GradingJob, JobState};
use decisions_core::link::{Direction, Effect, Link};
use decisions_core::outcome::RecordedByAgent;
use decisions_core::question::{Step as QuestionStep, StepKind as QuestionStepKind};
use decisions_core::roadmap::runs::{
    AnswerLine, AnswerRef, LeftLine, QaAnswer, QaCheck, QaCoverage, RunAnswer, RunScope, RunState,
    RunStateKind, VerdictCounts,
};
use decisions_core::roadmap::{Area, Category, Epic, Item, ItemState, Rollup, Tally};
use decisions_core::status::{DeferUntil, Status};
use decisions_core::together::names;

use crate::links::describe;

/// The line an agent puts in its last message: `Decision D-12: <question>`.
pub fn link_line(view: &DecisionView) -> String {
    format!(
        "Decision {}: {}",
        view.decision.id,
        view.decision.question.trim()
    )
}

/// The line an agent puts in its last message after closing a decision:
/// `Decision D-12, withdrawn: <question> (why: <reason>)`.
pub fn closed_link(view: &DecisionView) -> String {
    let decision = &view.decision;
    let why = decision
        .closed_by_agent
        .as_ref()
        .map_or_else(String::new, |agent| {
            format!(" (why: {})", flat(&agent.reason))
        });
    let status = status_words(&decision.status);
    let mut letters = status.chars();
    let status: String = letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    });
    format!(
        "Decision {}, {status}: {}{why}",
        decision.id,
        decision.question.trim()
    )
}

/// The line an agent puts in its last message after recording its person's
/// answer: `Decision L-3, answered for sam: option B, "Title" (they wrote:
/// <words>)`.
pub fn answered_link(view: &DecisionView) -> String {
    let decision = &view.decision;
    let (answer, said) = match &decision.outcome {
        Some(outcome) => (
            outcome.answer.describe(decision),
            outcome
                .recorded_by_agent
                .as_ref()
                .map_or_else(String::new, |agent| {
                    format!(" (they wrote: {})", flat(&agent.person_said))
                }),
        ),
        None => ("no answer was kept".to_owned(), String::new()),
    };
    format!(
        "Decision {}, answered for {}: {answer}{said}",
        decision.id, decision.decider
    )
}

/// Who recorded the answer, when an agent did: whose name it was in, where,
/// and on which words of theirs.
fn recorded_by_line(decider: &Login, agent: &RecordedByAgent) -> String {
    format!(
        "{}{}. They wrote: {}",
        RecordedByAgent::label(decider),
        source(agent.computer.as_deref(), agent.thread.as_ref()),
        flat(&agent.person_said)
    )
}

/// Who closed it, when an agent did: whose name it was in, where, and why.
fn closed_by_line(decider: &Login, agent: &ClosedByAgent) -> String {
    format!(
        "{}{}. Why: {}",
        ClosedByAgent::label(decider),
        source(agent.computer.as_deref(), agent.thread.as_ref()),
        flat(&agent.reason)
    )
}

/// Who moved it here, when an agent did: whose name it was in, from where,
/// and on which device.
fn moved_by_line(person: &Login, agent: &MovedByAgent) -> String {
    format!(
        "{}{}. It was {} on {person}'s computer.",
        MovedByAgent::label(person),
        source(agent.computer.as_deref(), agent.thread.as_ref()),
        agent.from
    )
}

/// The status in words, with what a deferred or replaced decision waits
/// for or was replaced by.
pub fn status_words(status: &Status) -> String {
    match status {
        Status::Deferred { until, .. } => match until {
            DeferUntil::Date { at } => format!("Deferred until {}", at.format("%Y-%m-%d")),
            DeferUntil::Event { name } => format!("Deferred until {name}"),
        },
        Status::Replaced { by } => format!("Replaced by {by}"),
        other => other.kind().label().to_owned(),
    }
}

/// One decision as one line of a list.
pub fn row(view: &DecisionView) -> String {
    let decision = &view.decision;
    let place = match decision.visibility {
        Visibility::Team => "",
        Visibility::Restricted => "  [restricted]",
        Visibility::Local => "  [only on this computer]",
    };
    let closed = if decision.closed_by_agent.is_some() {
        "  [closed by an agent]"
    } else {
        ""
    };
    format!(
        "{}  {}  {}  {}  (decider {}){place}{closed}",
        decision.id,
        status_words(&decision.status),
        view.level.label(),
        decision.question.trim(),
        decision.decider
    )
}

pub(crate) fn effort(effort: OptionEffort) -> &'static str {
    match effort {
        OptionEffort::None => "no work",
        OptionEffort::Small => "small effort",
        OptionEffort::Medium => "medium effort",
        OptionEffort::Large => "large effort",
    }
}

fn option(option: &DecisionOption, letter: Option<&str>) -> String {
    let undone = if option.can_be_undone {
        "can be undone"
    } else {
        "cannot be undone"
    };
    let grade = letter.map_or_else(String::new, |letter| format!(", grade {letter}"));
    let mut text = format!(
        "  {}. {} ({}, {undone}{grade})\n     {}",
        option.id,
        option.title.trim(),
        effort(option.effort),
        option.what_it_means.trim()
    );
    text.push_str(&format!("\n     Next: {}", option.what_happens_next.trim()));
    for pro in &option.pros {
        text.push_str(&format!("\n     For: {}", pro.trim()));
    }
    for con in &option.cons {
        text.push_str(&format!("\n     Against: {}", con.trim()));
    }
    text
}

fn link(link: &Link) -> String {
    let way = match link.direction {
        Direction::Blocks => "blocks",
        Direction::BlockedBy => "is blocked by",
    };
    let mut text = format!("  {}. {way} {}", link.id, describe(&link.target));
    for entry in &link.on_choice {
        let effect = match &entry.effect {
            Effect::Skip => "leave it alone".to_owned(),
            Effect::Run { text: None } => "run".to_owned(),
            Effect::Run { text: Some(text) } => format!("run, with \"{}\"", text.trim()),
        };
        text.push_str(&format!("\n     If {} is chosen: {effect}", entry.option));
    }
    text
}

/// One decision in full.
pub fn decision(view: &DecisionView) -> String {
    let decision = &view.decision;
    let mut lines = vec![link_line(view)];
    let filer = match &decision.filed_by.thread {
        Some(thread) => format!("{} (thread {thread})", decision.filed_by.login),
        None => decision.filed_by.login.to_string(),
    };
    lines.push(format!(
        "Status: {}. Importance: {}. Decider: {}. Filed by {filer}.",
        status_words(&decision.status),
        view.level.label(),
        decision.decider
    ));
    if let Some(agent) = &decision.closed_by_agent {
        lines.push(closed_by_line(&decision.decider, agent));
    }
    if let Some(agent) = &decision.moved_by_agent {
        lines.push(moved_by_line(&decision.filed_by.login, agent));
    }
    lines.push(match decision.visibility {
        Visibility::Team => "Kept in the team's register.".to_owned(),
        Visibility::Restricted => "Kept in the team's register, restricted: only DCG team members, its decider, whoever filed it and the colleagues involved can read it.".to_owned(),
        Visibility::Local => "Kept on this computer only (local).".to_owned(),
    });
    if let Some(project) = &decision.project {
        lines.push(match &decision.area {
            Some(area) => format!("About: {project}, {area}."),
            None => format!("About: {project}."),
        });
    }
    lines.push(format!(
        "Why it matters: {}",
        decision.why_it_matters.trim()
    ));
    if !view.frees.is_nothing() {
        lines.push(view.frees_text.clone());
    }
    if decision.cannot_be_undone {
        lines.push("Marked \"cannot be undone\".".to_owned());
    }
    if !decision.grading_depth.is_full() {
        lines.push(format!("Grading: {}.", decision.grading_depth.as_str()));
    }
    if let Some(due) = decision.due_at {
        lines.push(format!("Needed by {}.", due.format("%Y-%m-%d")));
    }
    lines.push(format!("Version {}.", decision.version));
    lines.push("Options:".to_owned());
    for held in &decision.options {
        let letter = view
            .letters
            .iter()
            .find(|letter| letter.option == held.id)
            .map(|letter| letter.letter.as_str());
        lines.push(option(held, letter));
    }
    if let Some(pick) = &decision.author_pick {
        lines.push(format!(
            "The author's pick: {}. {}",
            pick.option,
            pick.reason.trim()
        ));
    }
    if let Some(grading) = &decision.grading {
        lines.push(format!(
            "The grader's pick: {}. {}",
            grading.report.pick.option,
            grading.report.pick.reason.trim()
        ));
        lines.push(format!(
            "Graded by {} at {} effort{}.",
            grading.model,
            grading.effort.as_str(),
            grading
                .graded_by
                .as_ref()
                .map_or_else(String::new, |by| by.suffix())
        ));
    }
    for reason in &view.stale {
        lines.push(format!(
            "The grading may be out of date: {}",
            reason.describe()
        ));
    }
    if !decision.links.is_empty() {
        lines.push("Links:".to_owned());
        lines.extend(decision.links.iter().map(link));
    }
    if !decision.linked_decisions.is_empty() {
        let ids: Vec<String> = decision
            .linked_decisions
            .iter()
            .map(ToString::to_string)
            .collect();
        lines.push(format!("Must agree with: {}.", ids.join(", ")));
    }
    if let Some(together) = &decision.together {
        lines.push(format!(
            "Decided together by {}.",
            names(decision.parties())
        ));
        for choice in &together.choices {
            lines.push(format!(
                "  {} chose {}",
                choice.by,
                flat(&choice.answer.describe(decision))
            ));
        }
        if let Some(view) = &view.together {
            lines.push(format!("Where it stands: {}.", view.state.label()));
            if !view.waiting_for.is_empty() {
                lines.push(format!("Not chosen yet: {}.", names(&view.waiting_for)));
            }
        }
        if let Some(asked) = &together.override_asked {
            lines.push(format!(
                "{} asked to override it with option {}: {} of {} needed agreed.",
                asked.by,
                asked.option,
                asked.agreed().count(),
                asked.needs
            ));
        }
        lines.push("Only the people can choose or make it final, in PR Status.".to_owned());
    }
    if let Some(outcome) = &decision.outcome {
        lines.push(format!(
            "Answered by {} on {}: {}",
            decision.answered_by(),
            outcome.decided_at.format("%Y-%m-%d"),
            outcome.describe(decision)
        ));
        if let Some(note) = &outcome.note {
            lines.push(format!("Their note: {}", note.trim()));
        }
        if let Some(agent) = &outcome.recorded_by_agent {
            lines.push(recorded_by_line(&decision.decider, agent));
        }
    }
    lines.join("\n")
}

/// The note under a list that holds this computer's decisions alone.
pub fn team_missing(missing: &Unavailable) -> String {
    format!(
        "Note: only decisions on this computer are shown. {}",
        missing.message
    )
}

/// One line for a grading job that has not finished: the decision, where
/// the job stands, and which grader would make it at what effort.
pub fn grading_job(job: &GradingJob, now: DateTime<Utc>) -> String {
    let stands = match &job.state {
        JobState::Claimed { claim } if !claim.is_expired(now) => {
            format!("being graded now on {}", flat(&claim.computer))
        }
        JobState::Claimed { claim } => format!(
            "waiting again since {} let its hold run out",
            flat(&claim.computer)
        ),
        JobState::Failed { error, .. } => {
            format!("failed after {}: {}", tries(job.attempts), flat(error))
        }
        _ => format!("waiting since {}", day(&job.created_at)),
    };
    format!(
        "{}  {stands} ({} grader, {} effort)",
        job.decision,
        job.grader.as_str(),
        job.effort.as_str()
    )
}

fn tries(count: u32) -> String {
    if count == 1 {
        "1 try".to_owned()
    } else {
        format!("{count} tries")
    }
}

// ----------------------------------------------------------------------
// Expectations, questions and the roadmap.

fn day(at: &DateTime<Utc>) -> String {
    at.format("%Y-%m-%d").to_string()
}

fn days(count: i64) -> String {
    if count == 1 {
        "1 day".to_owned()
    } else {
        format!("{count} days")
    }
}

/// What a person typed, on one line: every run of white space, line
/// breaks included, becomes one space. Only a title is held to one line
/// by core; a note, a context or a summary can hold line breaks, and
/// printed as they are, a line of one could pass for a line of the tool's
/// own. The JSON keeps the text whole.
pub fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ids<T: std::fmt::Display>(list: &[T]) -> String {
    list.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// "Waits on ana." with ", and the answer is overdue" when it is.
fn waits_line(who: Option<&Login>, overdue: bool) -> Option<String> {
    let who = who?;
    Some(if overdue {
        format!("Waits on {who}, and the answer is overdue.")
    } else {
        format!("Waits on {who}.")
    })
}

/// The moves the person can make now, said so that an agent knows they
/// are not its own.
fn moves_line(labels: &[&str], login: &Login) -> String {
    if labels.is_empty() {
        format!("Nothing waits on {login} here.")
    } else {
        format!(
            "{login} can now: {}. Only {login} can, in PR Status or on the web page.",
            labels.join(", ")
        )
    }
}

fn quoted(by: &impl std::fmt::Display, what: &str, text: Option<&str>) -> String {
    match text.map(flat).filter(|text| !text.is_empty()) {
        Some(text) => format!("{by} {what}: \"{text}\""),
        None => format!("{by} {what}."),
    }
}

/// One step of an expectation's exchange, as the app words it.
fn expectation_step(step: &ExpectationStep, first: bool, agent: Option<&SetByAgent>) -> String {
    let date = step.due.map(|due| due.to_string());
    let with = |prefix: &str| {
        date.as_ref()
            .map_or_else(String::new, |date| format!("{prefix}{date}"))
    };
    let what = match step.kind {
        ExpectationStepKind::Proposed if first => format!("expected this{}", with(" by ")),
        ExpectationStepKind::Proposed => format!("asked again{}", with(", for ")),
        ExpectationStepKind::Agreed => format!("agreed{}", with(" to ")),
        ExpectationStepKind::Declined => "declined".to_owned(),
        ExpectationStepKind::Countered => format!("offered another date{}", with(", ")),
        ExpectationStepKind::Asked => "asked a follow-up".to_owned(),
        ExpectationStepKind::Answered => "replied".to_owned(),
        ExpectationStepKind::Accepted => format!("accepted the date{}", with(", ")),
        ExpectationStepKind::Held => format!("kept the date{}", with(", ")),
        ExpectationStepKind::Delivered => "reported it as done".to_owned(),
        ExpectationStepKind::Confirmed => "confirmed it was met".to_owned(),
        ExpectationStepKind::NotYet => "said it is not done yet".to_owned(),
        ExpectationStepKind::Missed => "closed it as not met".to_owned(),
        ExpectationStepKind::Explained => match &step.because {
            Some(cause) => format!("said why, naming {}", cause_words(cause)),
            None => "said why".to_owned(),
        },
        ExpectationStepKind::Withdrawn => "withdrew it".to_owned(),
    };
    format!(
        "  {}  {}",
        day(&step.at),
        quoted(&speaker(&step.by, agent), &what, step.note.as_deref())
    )
}

fn cause_words(cause: &Cause) -> String {
    match cause {
        Cause::Expectation { expectation } => format!("sub-expectation {expectation}"),
        Cause::Decision { decision } => format!("decision {decision}"),
    }
}

/// One expectation as one line of a list.
pub fn expectation_row(view: &ExpectationView) -> String {
    let held = &view.expectation;
    let mut text = format!(
        "{}  {}  due {}  {} expects of {}: {}",
        held.id,
        view.standing.label(),
        held.due,
        held.expected_by,
        held.expected_of.describe(),
        flat(&held.what)
    );
    if let Some(late) = view.days_late.filter(|late| *late > 0) {
        text.push_str(&format!("  ({} late)", days(late)));
    }
    if let Some(who) = &view.waits_on {
        let overdue = if view.response_overdue {
            ", answer overdue"
        } else {
            ""
        };
        text.push_str(&format!("  [waits on {who}{overdue}]"));
    }
    if held.set_by_agent.is_some() {
        text.push_str("  [set by an agent]");
    }
    text
}

/// The line an agent puts in its last message after it set an
/// expectation: `Expectation E-7: <what> (of ana, by 2027-01-15)`.
pub fn expectation_link_line(view: &ExpectationView) -> String {
    let held = &view.expectation;
    format!(
        "Expectation {}: {} (of {}, by {})",
        held.id,
        flat(&held.what),
        held.expected_of.describe(),
        held.due
    )
}

/// Where an agent acted: " on decide on Sam's Mac (thread thr_1)".
fn source(computer: Option<&str>, thread: Option<&ThreadId>) -> String {
    let computer = computer.map_or_else(String::new, |name| format!(" on {}", flat(name)));
    match thread {
        Some(thread) => format!("{computer} (thread {thread})"),
        None => computer,
    }
}

fn speaker(by: &Login, agent: Option<&SetByAgent>) -> String {
    match agent {
        Some(agent) => format!(
            "{}{},",
            SetByAgent::through(by),
            source(agent.computer.as_deref(), agent.thread.as_ref())
        ),
        None => by.to_string(),
    }
}

fn set_by_line(held: &Expectation) -> Option<String> {
    let agent = held.set_by_agent.as_ref()?;
    Some(format!(
        "{}{}.",
        SetByAgent::label(&held.expected_by),
        source(agent.computer.as_deref(), agent.thread.as_ref())
    ))
}

/// One expectation in full, as `login`, the person the tool works for,
/// sees it.
pub fn expectation(view: &ExpectationView, login: &Login) -> String {
    let held = &view.expectation;
    let mut lines = vec![format!("Expectation {}: {}", held.id, flat(&held.what))];
    let first = if held.first_due == held.due {
        String::new()
    } else {
        format!(" (first asked for {})", held.first_due)
    };
    lines.push(format!(
        "{} expects it of {}, by {}{first}.",
        held.expected_by,
        held.expected_of.describe(),
        held.due
    ));
    lines.extend(set_by_line(held));
    let mut standing = format!(
        "Standing: {}. State: {}.",
        view.standing.label(),
        held.state.label()
    );
    if let Some(late) = view.days_late.filter(|late| *late > 0) {
        standing.push_str(&format!(" {} late.", days(late)));
    }
    lines.push(standing);
    lines.extend(waits_line(view.waits_on.as_ref(), view.response_overdue));
    if !held.why.trim().is_empty() {
        lines.push(format!("Why: {}", flat(&held.why)));
    }
    if let Some(project) = &held.project {
        lines.push(format!("Project: {project}."));
    }
    if !held.about.is_empty() {
        let about: Vec<String> = held.about.iter().map(About::describe).collect();
        lines.push(format!("It is about: {}.", about.join(", ")));
    }
    if let Some(parent) = &held.parent {
        lines.push(format!("It serves {parent}."));
    }
    if !view.sub_expectations.is_empty() {
        lines.push(format!(
            "Sub-expectations: {}.",
            ids(&view.sub_expectations)
        ));
    }
    if view.moves.is_empty() {
        lines.push(format!("Nothing waits on {login} here."));
    } else {
        let moves = view
            .moves
            .iter()
            .map(|kind| {
                let name = serde_json::json!(kind);
                format!("{} ({})", kind.label(), name.as_str().unwrap_or_default())
            })
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("{login} can now: {moves}."));
        lines.push(format!(
            "When {login} told you to make one: decide expectation move {} <move> --version {}",
            held.id, held.version
        ));
    }
    lines.push("Exchange:".to_owned());
    lines.extend(
        held.exchange
            .iter()
            .enumerate()
            .map(|(at, step)| expectation_step(step, at == 0, held.agent_at(at))),
    );
    lines.push(format!("Version {}.", held.version));
    lines.join("\n")
}

/// Why an expectation is late or was not met, down to where it slipped
/// first.
pub fn trace(trace: &Trace) -> String {
    let mut lines = vec![format!("Trace of {}:", trace.of)];
    for step in &trace.steps {
        let indent = "  ".repeat(usize::try_from(step.depth).unwrap_or(0) + 1);
        let mut line = format!(
            "{indent}{}  {}  due {}  {} expects of {}: {}",
            step.expectation,
            step.standing.label(),
            step.due,
            step.expected_by,
            step.expected_of.describe(),
            flat(&step.what)
        );
        if let Some(late) = step.days_late.filter(|late| *late > 0) {
            line.push_str(&format!("  ({} late)", days(late)));
        }
        if step.named {
            line.push_str("  [named as the cause]");
        }
        lines.push(line);
        for trouble in &step.troubles {
            lines.push(format!("{indent}   {}", trouble.label()));
        }
        for said in &step.explanations {
            let what = match &said.because {
                Some(cause) => format!("said why, naming {}", cause_words(cause)),
                None => "said why".to_owned(),
            };
            lines.push(format!(
                "{indent}   {}  {}",
                day(&said.at),
                quoted(
                    &speaker(&said.by, said.set_by_agent.as_ref()),
                    &what,
                    Some(&said.note)
                )
            ));
        }
    }
    if trace.causes.is_empty() {
        lines.push("Nothing beneath it slipped.".to_owned());
    } else {
        lines.push(format!("Where it slipped first: {}.", ids(&trace.causes)));
    }
    if !trace.decisions.is_empty() {
        lines.push(format!(
            "Decisions named as a cause: {}.",
            ids(&trace.decisions)
        ));
    }
    if trace.truncated {
        lines.push("The chain goes deeper than the trace follows.".to_owned());
    }
    lines.join("\n")
}

/// One team as one line.
pub fn team(team: &Team) -> String {
    let mut text = format!("{}  {}  lead {}", team.name, flat(&team.title), team.lead);
    if !team.members.is_empty() {
        text.push_str(&format!("  members: {}", ids(&team.members)));
    }
    text
}

/// One step of a question's exchange, as the app words it. `changed` is
/// true for an answer that replaced an earlier one.
fn question_step(step: &QuestionStep, choices: &[String], changed: bool) -> String {
    let line = match step.kind {
        QuestionStepKind::Answered => {
            let choice = step
                .choice
                .and_then(|at| usize::try_from(at).ok())
                .and_then(|at| choices.get(at));
            let verb = if changed {
                "changed the answer"
            } else {
                "answered"
            };
            match (choice, step.text.as_deref()) {
                (Some(choice), Some(note)) => format!(
                    "{} {verb}: \"{}\", with a note: \"{}\"",
                    step.by,
                    flat(choice),
                    flat(note)
                ),
                (Some(choice), None) => format!("{} {verb}: \"{}\"", step.by, flat(choice)),
                (None, text) => quoted(&step.by, verb, text),
            }
        }
        QuestionStepKind::Asked => quoted(&step.by, "asked this", step.text.as_deref()),
        QuestionStepKind::AskedBack => quoted(&step.by, "asked back", step.text.as_deref()),
        QuestionStepKind::Clarified => quoted(&step.by, "replied", step.text.as_deref()),
        QuestionStepKind::Context => quoted(&step.by, "added context", step.text.as_deref()),
        QuestionStepKind::Withdrawn => quoted(&step.by, "withdrew it", step.text.as_deref()),
    };
    format!("  {}  {line}", day(&step.at))
}

/// One question as one line of a list.
pub fn question_row(view: &QuestionView) -> String {
    let held = &view.question;
    let mut text = format!(
        "{}  {}  {} asked {}: {}",
        held.id,
        held.state.label(),
        held.asked_by,
        held.asked_of.describe(),
        flat(&held.question)
    );
    if let Some(answer) = held.answer() {
        text.push_str(&format!(
            "  Answer: {}",
            flat(&answer.describe(&held.choices))
        ));
    }
    if let Some(who) = &view.waits_on {
        let overdue = if view.response_overdue {
            ", answer overdue"
        } else {
            ""
        };
        text.push_str(&format!("  [waits on {who}{overdue}]"));
    }
    text
}

/// One question in full, as `login`, the person the tool works for, sees
/// it.
pub fn question(view: &QuestionView, login: &Login) -> String {
    let held = &view.question;
    let mut lines = vec![format!("Question {}: {}", held.id, flat(&held.question))];
    lines.push(format!(
        "{} asked {} on {}.",
        held.asked_by,
        held.asked_of.describe(),
        day(&held.created_at)
    ));
    lines.push(format!("State: {}.", held.state.label()));
    if let Some(answer) = held.answer() {
        let changed = match held.answers {
            0 | 1 => String::new(),
            2 => " (the answer was changed once)".to_owned(),
            more => format!(" (the answer was changed {} times)", more - 1),
        };
        lines.push(format!(
            "Answer by {} on {}{changed}: {}",
            answer.by,
            day(&answer.at),
            flat(&answer.describe(&held.choices))
        ));
    }
    lines.extend(waits_line(view.waits_on.as_ref(), view.response_overdue));
    if !held.context.trim().is_empty() {
        lines.push(format!("Context: {}", flat(&held.context)));
    }
    if !held.choices.is_empty() {
        let choices: Vec<String> = held.choices.iter().map(|choice| flat(choice)).collect();
        lines.push(format!("Answers to pick from: {}.", choices.join(", ")));
    }
    if let Some(project) = &held.project {
        lines.push(format!("Project: {project}."));
    }
    if !held.blocks.is_empty() {
        let blocks: Vec<String> = held.blocks.iter().map(About::describe).collect();
        lines.push(format!("What waits on the answer: {}.", blocks.join(", ")));
    }
    if !held.threads.is_empty() {
        lines.push(format!(
            "Threads to tell when it is answered: {}.",
            ids(&held.threads)
        ));
        if held.needs_telling() {
            lines.push("They have not been told this answer yet.".to_owned());
        } else if held.answer().is_some() && held.told.is_some() {
            lines.push("A computer of the asker has taken this answer to tell them.".to_owned());
        }
    }
    let labels: Vec<&str> = view
        .moves
        .iter()
        .map(|kind| kind.label_in(&held.state))
        .collect();
    lines.push(moves_line(&labels, login));
    lines.push("Exchange:".to_owned());
    let mut answered = false;
    for step in &held.exchange {
        let changed = step.kind == QuestionStepKind::Answered && answered;
        answered |= step.kind == QuestionStepKind::Answered;
        lines.push(question_step(step, &held.choices, changed));
    }
    lines.push(format!("Version {}.", held.version));
    lines.join("\n")
}

fn counted(count: u32, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// What is in an epic's way, in words: "1 decision, 2 questions in its
/// way". `None` when nothing is.
fn way_words(view: &EpicView) -> Option<String> {
    let way = &view.in_the_way;
    let count = |list: usize| u32::try_from(list).unwrap_or(u32::MAX);
    let mut parts = Vec::new();
    if !way.decisions.is_empty() {
        parts.push(counted(count(way.decisions.len()), "decision", "decisions"));
    }
    if !way.questions.is_empty() {
        parts.push(counted(count(way.questions.len()), "question", "questions"));
    }
    if !way.expectations.is_empty() {
        parts.push(counted(
            count(way.expectations.len()),
            "expectation",
            "expectations",
        ));
    }
    if parts.is_empty() {
        return None;
    }
    let mut text = format!("{} in its way", parts.join(", "));
    if view.late_expectations > 0 {
        text.push_str(&format!(" ({} late or at risk)", view.late_expectations));
    }
    Some(text)
}

/// An epic's GitHub issue, with what an app last saw of it.
fn anchor_words(epic: &Epic) -> Option<String> {
    let anchor = epic.anchor.as_ref()?;
    let mut text = format!("issue {anchor}");
    if let Some(seen) = &epic.observed {
        let mut said = Vec::new();
        if !seen.open {
            said.push("closed on GitHub".to_owned());
        }
        if let Some(milestone) = &seen.milestone {
            said.push(format!("milestone {}", flat(milestone)));
        }
        if let Some(sub) = &seen.sub_issues {
            said.push(format!("{} of {} sub-issues done", sub.done, sub.total));
        }
        if !said.is_empty() {
            text.push_str(&format!(" ({})", said.join(", ")));
        }
    }
    Some(text)
}

/// Areas in words: "Mobile, Platform", with "(guessed from its project)"
/// when they were.
fn areas_words(areas: &[Area], guessed: bool) -> String {
    let names: Vec<&str> = areas.iter().map(|area| area.label()).collect();
    let mut text = names.join(", ");
    if guessed {
        text.push_str(" (guessed from its project)");
    }
    text
}

/// How much of a tally is done: "3 of 8 done", with the dropped ones and
/// those not read yet after it when there are any. `None` for nothing.
fn tally_words(tally: &Tally) -> Option<String> {
    if tally.total() == 0 {
        return None;
    }
    let mut text = format!("{} of {} done", tally.done, tally.total());
    if tally.dropped > 0 {
        text.push_str(&format!(", {} dropped", tally.dropped));
    }
    if tally.unseen > 0 {
        text.push_str(&format!(", {} not read yet", tally.unseen));
    }
    Some(text)
}

/// What a part of the roadmap adds up to, as one line: its areas, then
/// "3 of 15 epics done, 41 of 59 items done".
pub fn rollup_words(rollup: &Rollup) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !rollup.areas.is_empty() {
        parts.push(areas_words(&rollup.areas, false));
    }
    parts.push(format!(
        "{} of {} epics done",
        rollup.epics.done,
        rollup.epics.total()
    ));
    if rollup.items.total() > 0 {
        parts.push(format!(
            "{} of {} items done",
            rollup.items.done,
            rollup.items.total()
        ));
    }
    if rollup.empty_open_epics > 0 {
        parts.push(counted(
            rollup.empty_open_epics,
            "open epic with nothing in it",
            "open epics with nothing in them",
        ));
    }
    parts.join(", ")
}

/// One epic as one line of a list.
pub fn epic_row(view: &EpicView) -> String {
    let held = &view.epic;
    let mut parts = vec![
        held.id.to_string(),
        held.state.label().to_owned(),
        flat(&held.title),
    ];
    if let Some(project) = &held.project {
        parts.push(project.to_string());
    }
    if !view.areas.is_empty() {
        parts.push(areas_words(&view.areas, false));
    }
    parts.extend(anchor_words(held));
    let counts = &view.counts;
    if counts.issues > 0 || counts.pull_requests > 0 {
        parts.push(format!(
            "{}, {}",
            counted(counts.issues, "issue", "issues"),
            counted(counts.pull_requests, "pull request", "pull requests")
        ));
    }
    parts.extend(tally_words(&view.progress.all));
    parts.extend(way_words(view));
    parts.join("  ")
}

/// One epic in full.
pub fn epic(view: &EpicView) -> String {
    let held = &view.epic;
    let mut lines = vec![format!("Epic {}: {}", held.id, flat(&held.title))];
    let category = match &held.category {
        Some(name) => format!("Category: {name}."),
        None => "In no category.".to_owned(),
    };
    lines.push(format!(
        "State: {}. {category} Made by {}.",
        held.state.label(),
        held.made_by.describe()
    ));
    if let Some(project) = &held.project {
        lines.push(format!("Project: {project}."));
    }
    if !view.areas.is_empty() {
        lines.push(format!(
            "Areas: {}.",
            areas_words(&view.areas, view.areas_guessed)
        ));
    }
    if let Some(release) = &view.release {
        let guessed = if view.release_guessed {
            " (guessed from the milestone of its GitHub issue)"
        } else {
            ""
        };
        lines.push(format!("Planned for: {}{guessed}.", flat(release)));
    }
    if let Some(progress) = tally_words(&view.progress.all) {
        lines.push(format!("Progress: {progress}."));
    }
    if let Some(anchor) = anchor_words(held) {
        let address = held
            .observed
            .as_ref()
            .map_or_else(String::new, |seen| format!(" {}", flat(&seen.url)));
        lines.push(format!("Its GitHub issue: {anchor}{address}"));
    }
    if let Some(summary) = held
        .summary
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        lines.push(format!("Summary: {}", flat(summary)));
    }
    let way = &view.in_the_way;
    let mut in_way: Vec<String> = Vec::new();
    in_way.extend(way.decisions.iter().map(|id| format!("decision {id}")));
    in_way.extend(way.questions.iter().map(|id| format!("question {id}")));
    in_way.extend(
        way.expectations
            .iter()
            .map(|id| format!("expectation {id}")),
    );
    if in_way.is_empty() {
        lines.push("Nothing open is in its way.".to_owned());
    } else {
        let late = if view.late_expectations > 0 {
            format!(" ({} late or at risk)", view.late_expectations)
        } else {
            String::new()
        };
        lines.push(format!("In its way: {}{late}.", in_way.join(", ")));
    }
    if held.items.is_empty() {
        lines.push("Nothing belongs to it yet.".to_owned());
    } else {
        lines.push("What belongs to it:".to_owned());
        let states = view.item_states.as_deref().unwrap_or_default();
        for join in &held.items {
            let mut text = format!("  {}", join.item.describe());
            if let Some(seen) = &join.seen {
                text.push_str(&format!(": {}", flat(&seen.title)));
            }
            if let Some(entry) = states.iter().find(|entry| entry.item == join.item) {
                text.push_str(&format!("  {}", entry.state.label()));
                if entry.state != ItemState::Open
                    && let Some(at) = &entry.at
                {
                    text.push_str(&format!(" on {}", day(at)));
                }
            }
            text.push_str(&format!(
                "  (joined by {} on {})",
                join.by.describe(),
                day(&join.at)
            ));
            lines.push(text);
        }
    }
    if !held.left_out.is_empty() {
        let left: Vec<String> = held.left_out.iter().map(Item::describe).collect();
        lines.push(format!(
            "Taken out by a person, and not joined again automatically: {}.",
            left.join(", ")
        ));
    }
    lines.push(format!("Version {}.", held.version));
    lines.join("\n")
}

/// One thing a line of a "What's left?" answer is about, as it is written
/// on the command line.
fn answer_ref(reference: &AnswerRef) -> String {
    match reference {
        AnswerRef::Issue { repo, number }
        | AnswerRef::PullRequest { repo, number }
        | AnswerRef::Github { repo, number } => format!("{repo}#{number}"),
        AnswerRef::Decision { decision } => decision.to_string(),
        AnswerRef::Question { question } => question.to_string(),
        AnswerRef::Expectation { expectation } => expectation.to_string(),
    }
}

fn answer_line(
    epic: Option<&decisions_core::ids::EpicId>,
    text: &str,
    refs: &[AnswerRef],
    extra: &str,
) -> String {
    let mut line = String::from("  - ");
    if let Some(epic) = epic {
        line.push_str(&format!("[{epic}] "));
    }
    line.push_str(&flat(text));
    line.push_str(extra);
    if !refs.is_empty() {
        let named: Vec<String> = refs.iter().map(answer_ref).collect();
        line.push_str(&format!(" ({})", named.join(", ")));
    }
    line
}

fn done_lines(lines: &[AnswerLine]) -> Vec<String> {
    lines
        .iter()
        .map(|line| answer_line(line.epic.as_ref(), &line.text, &line.refs, ""))
        .collect()
}

fn left_lines(lines: &[LeftLine]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let mut extra = format!(" Next: {}.", line.next.label().to_lowercase());
            if let Some(login) = &line.waits_on {
                extra.push_str(&format!(" Waits on {login}."));
            }
            answer_line(line.epic.as_ref(), &line.text, &line.refs, &extra)
        })
        .collect()
}

/// Where a run that is not the answer stands, in one line.
fn run_status(run: &RoadmapRunView) -> String {
    match &run.state {
        RunState::Asked => format!(
            "{} asked again on {}; it waits for a computer of {}'s.",
            run.asked_by,
            day_and_time(run.asked_at),
            run.run_by
        ),
        RunState::Running => format!(
            "{} asked again; it runs on {} since {}.",
            run.asked_by,
            run.computer.as_deref().unwrap_or("a computer"),
            day_and_time(run.started_at.unwrap_or(run.asked_at))
        ),
        RunState::Failed { error } => format!(
            "The run asked on {} failed: {}",
            day_and_time(run.asked_at),
            flat(error)
        ),
        RunState::Stopped { by } => format!(
            "The run asked on {} was stopped by {by}.",
            day_and_time(run.asked_at)
        ),
        RunState::Done { .. } => String::new(),
    }
}

fn day_and_time(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d %H:%M UTC").to_string()
}

/// The latest answer to "What's left?" about `scope`, and where the latest
/// run stands when it is not that one. Plain text: every line of the
/// answer is one line.
pub fn whats_left(
    scope: &RunScope,
    latest: Option<&RoadmapRunView>,
    answer: Option<&RoadmapRunView>,
) -> String {
    let mut lines = Vec::new();
    let Some(latest) = latest else {
        return format!(
            "Nobody has asked \"What's left?\" about {scope} yet. A person asks for it in the app or on the web page."
        );
    };
    match answer {
        Some(run) => {
            let RunState::Done {
                answer: RunAnswer::WhatsLeft(answer),
            } = &run.state
            else {
                return format!("There is no answer about {scope} yet.");
            };
            lines.push(format!(
                "What's left in {}: {}",
                match scope {
                    RunScope::Epic { epic } => epic.to_string(),
                    RunScope::Category { category } => category.to_string(),
                    RunScope::Everything { .. } => "everything".to_owned(),
                },
                flat(&run.title)
            ));
            let commits: Vec<String> = answer
                .commits
                .iter()
                .map(|commit| {
                    let sha = commit.sha.as_str();
                    format!("{}@{}", commit.repo, &sha[..sha.len().min(12)])
                })
                .collect();
            lines.push(format!(
                "Asked by {}, answered {} on {}, read at {}.",
                run.asked_by,
                run.ended_at
                    .map_or_else(|| "at an unknown time".to_owned(), day_and_time),
                run.computer.as_deref().unwrap_or("a computer"),
                commits.join(", ")
            ));
            lines.push(String::new());
            lines.extend(answer.summary.lines().map(flat));
            for (title, list) in [
                ("Done", done_lines(&answer.done)),
                ("Left", left_lines(&answer.left)),
                ("Not on the list", done_lines(&answer.not_listed)),
            ] {
                lines.push(String::new());
                if list.is_empty() {
                    lines.push(format!("{title}: nothing."));
                } else {
                    lines.push(format!("{title}:"));
                    lines.extend(list);
                }
            }
        }
        None => lines.push(format!("There is no answer about {scope} yet.")),
    }
    if latest.state.kind() != RunStateKind::Done {
        lines.push(String::new());
        lines.push(run_status(latest));
    }
    lines.join("\n")
}

/// One category as one line, with how many open and closed epics it has.
pub fn category(category: &Category, open: usize, closed: usize) -> String {
    let mut text = format!(
        "{}  {}  {} open, {} done or dropped  (made by {})",
        category.name,
        flat(&category.title),
        open,
        closed,
        category.made_by.describe()
    );
    if let Some(summary) = category
        .summary
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        text.push_str(&format!("\n     {}", flat(summary)));
    }
    text
}

/// One check of a QA answer, as one line.
fn qa_check(check: &QaCheck) -> String {
    let mut line = format!(
        "  - {}: {} [{}] ({})",
        check.verdict.label(),
        flat(&check.id),
        check.source.label(),
        flat(&check.title)
    );
    if !check.epics.is_empty() {
        let epics: Vec<String> = check.epics.iter().map(ToString::to_string).collect();
        line.push_str(&format!(" covers {}", epics.join(", ")));
    }
    if !check.note.is_empty() {
        line.push_str(&format!(". {}", flat(&check.note)));
    }
    line
}

/// The network and the counts of a QA answer, and its summary.
fn qa_answer_head(answer: &QaAnswer, lines: &mut Vec<String>) {
    let counts = answer.counts;
    let commits: Vec<String> = answer
        .network
        .commits
        .iter()
        .map(|commit| {
            let sha = commit.sha.as_str();
            format!("{}@{}", commit.repo, &sha[..sha.len().min(12)])
        })
        .collect();
    lines.push(format!(
        "{} of {} passed, {} failed, {} blocked, {} not run, on a local network of {} nodes (Platform {}, Core {}), at {}.",
        counts.passed,
        counts.total,
        counts.failed,
        counts.blocked,
        counts.not_run,
        answer.network.nodes,
        or_unknown(&answer.network.platform),
        or_unknown(&answer.network.core),
        commits.join(", ")
    ));
    lines.push(String::new());
    lines.extend(answer.summary.lines().map(flat));
    if !answer.network_problems.is_empty() {
        lines.push(String::new());
        lines.push("Bringing the network up:".to_owned());
        lines.extend(
            answer
                .network_problems
                .iter()
                .map(|line| format!("  - {}", flat(line))),
        );
    }
}

fn or_unknown(text: &str) -> &str {
    if text.is_empty() { "unknown" } else { text }
}

/// One run of a roadmap job: what it is, where it stands, and its answer
/// once it has one. The second line always starts `State: ` and the
/// state's own word, so that a thread can read it.
pub fn run(view: &RoadmapRunView) -> String {
    let mut lines = vec![format!(
        "{}: {} about {} ({}), asked by {} on {}.",
        view.id,
        view.kind.label(),
        view.scope,
        flat(&view.title),
        view.asked_by,
        day_and_time(view.asked_at)
    )];
    let state = match &view.state {
        RunState::Asked => format!(
            "State: asked. It waits for a computer of {}'s.",
            view.run_by
        ),
        RunState::Running => format!(
            "State: running, on {} since {}.",
            view.computer.as_deref().unwrap_or("a computer"),
            day_and_time(view.started_at.unwrap_or(view.asked_at))
        ),
        RunState::Done { .. } => format!(
            "State: done, on {}{}.",
            view.computer.as_deref().unwrap_or("a computer"),
            view.ended_at
                .map(|at| format!(" at {}", day_and_time(at)))
                .unwrap_or_default()
        ),
        RunState::Failed { error } => format!("State: failed. {}", flat(error)),
        RunState::Stopped { by } => format!(
            "State: stopped by {by}. Stop now: end what you started and hand in what you have."
        ),
    };
    lines.push(state);
    if let Some(qa) = &view.qa {
        let parts: Vec<&str> = qa.parts.iter().map(|part| part.label()).collect();
        lines.push(format!(
            "Tests {} at {}.",
            parts.join(", "),
            qa.branch.as_ref().map_or_else(
                || "the suggested branch".to_owned(),
                |branch| branch.to_string()
            )
        ));
    }
    match &view.state {
        RunState::Done {
            answer: RunAnswer::Qa(answer),
        } => {
            lines.push(String::new());
            qa_answer_head(answer, &mut lines);
            lines.push(String::new());
            if answer.checks.is_empty() {
                lines.push("Checks: none.".to_owned());
            } else {
                lines.push("Checks:".to_owned());
                lines.extend(answer.checks.iter().map(qa_check));
            }
            if !answer.uncovered.is_empty() {
                let epics: Vec<String> = answer.uncovered.iter().map(ToString::to_string).collect();
                lines.push(String::new());
                lines.push(format!("No check covers {}.", epics.join(", ")));
            }
        }
        RunState::Done {
            answer: RunAnswer::WhatsLeft(_),
        } => {
            lines.push(String::new());
            lines.push(whats_left(&view.scope, Some(view), Some(view)));
        }
        _ => {}
    }
    lines.join("\n")
}

/// How the checks came out, as a line says it: "12 of 14 checks passed,
/// 1 failed, 1 blocked". Failed, blocked and not run are named only when
/// there are some.
fn counts_in_words(counts: &VerdictCounts) -> String {
    let mut words = vec![format!(
        "{} of {} {} passed",
        counts.passed,
        counts.total,
        if counts.total == 1 { "check" } else { "checks" }
    )];
    if counts.failed > 0 {
        words.push(format!("{} failed", counts.failed));
    }
    if counts.blocked > 0 {
        words.push(format!("{} blocked", counts.blocked));
    }
    if counts.not_run > 0 {
        words.push(format!("{} not run", counts.not_run));
    }
    words.join(", ")
}

/// What QA has shown of `epic`: the latest finished QA run that had it in
/// scope (`run`), and each of its checks that covers the epic.
pub fn epic_qa(
    epic: &decisions_core::ids::EpicId,
    coverage: &QaCoverage,
    run: Option<&RoadmapRunView>,
) -> String {
    let answer = run.and_then(|view| match &view.state {
        RunState::Done {
            answer: RunAnswer::Qa(answer),
        } => Some(answer),
        _ => None,
    });
    match coverage {
        QaCoverage::NeverRun => format!(
            "QA of {epic}: never run. No finished QA run had it in scope. A person asks for QA in the app or on the web page."
        ),
        QaCoverage::NotCovered { run: id, ended_at } => format!(
            "QA of {epic}: no check covers this. The latest QA run that had it in scope, {id}, ended {}.",
            day_and_time(*ended_at)
        ),
        QaCoverage::NoNetwork { run: id, ended_at } => format!(
            "QA of {epic}: no network came up. The latest QA run that had it in scope, {id}, ended {} without bringing its local network up, so it tested nothing, and no earlier run tested it.",
            day_and_time(*ended_at)
        ),
        QaCoverage::Tested {
            run: id,
            ended_at,
            counts,
            commit,
            ..
        } => {
            let mut lines = vec![format!(
                "QA of {epic}: {} on a local network, {}, at {}, in {id}.",
                counts_in_words(counts),
                day_and_time(*ended_at),
                commit.as_ref().map_or_else(
                    || "an unknown commit".to_owned(),
                    |commit| {
                        let sha = commit.sha.as_str();
                        format!("{}@{}", commit.repo, &sha[..sha.len().min(12)])
                    }
                )
            )];
            if let Some(answer) = answer {
                lines.push(String::new());
                lines.push("Checks that cover it:".to_owned());
                lines.extend(
                    answer
                        .checks
                        .iter()
                        .filter(|check| check.epics.contains(epic))
                        .map(qa_check),
                );
            }
            lines.join("\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use chrono::TimeZone;
    use decisions_core::api::RoadmapWorld;
    use decisions_core::expectation::{
        Expectation, Explanation, Party, Standing, TraceStep, Tree, Trouble,
    };
    use decisions_core::ids::ExpectationId;
    use decisions_core::question::Question;
    use pretty_assertions::assert_eq;

    use super::*;

    // Core's own pinned records, as the register sends them.
    const EXPECTATION: &str = include_str!("../../decisions-core/tests/fixtures/expectation.json");
    const QUESTION: &str = include_str!("../../decisions-core/tests/fixtures/question.json");
    const EPIC: &str = include_str!("../../decisions-core/tests/fixtures/epic.json");

    fn login(text: &str) -> Login {
        text.parse().unwrap()
    }

    fn noon(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    #[test]
    fn should_show_an_expectation_with_its_whole_exchange() {
        let held: Expectation = serde_json::from_str(EXPECTATION).unwrap();
        let all = [held.clone()];
        let view = ExpectationView::of(&held, &Tree::new(&all), &login("sam"), noon(29));
        let text = expectation(&view, &login("sam"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..2],
            [
                "Expectation E-7: Post-quantum identity registration is complete on iOS.",
                "sam expects it of the mobile team (bruno), by 2027-01-20 (first asked for 2027-01-15).",
            ]
        );
        for line in [
            "Why: The 5.2 wallets cannot ship without it.",
            "It is about: epic dashpay/platform#7012, decision D-5.",
            "  2026-12-17  sam expected this by 2027-01-15.",
            "  2026-12-18  bruno asked a follow-up: \"Does that include the iPad layout?\"",
            "  2026-12-18  sam replied: \"No, phones only.\"",
            "  2026-12-19  bruno offered another date, 2027-01-20: \"The signer lands on the 16th.\"",
            "  2026-12-19  sam accepted the date, 2027-01-20.",
            "  2026-12-28  bruno said why, naming decision D-15: \"The key type for voting is still open.\"",
            "  2026-12-28  bruno offered another date, 2027-01-27.",
            "Version 7.",
        ] {
            assert!(lines.contains(&line), "{line}\n{text}");
        }
        // The other date waits on sam, who expects it: their moves.
        assert!(text.contains("Waits on sam."), "{text}");
        assert!(
            text.contains("sam can now: Accept the date (accept), Keep the date (hold)"),
            "{text}"
        );
        assert!(
            text.contains(
                "When sam told you to make one: decide expectation move E-7 <move> --version 7"
            ),
            "{text}"
        );
        // Someone else reading it is told nothing waits on them.
        let other = ExpectationView::of(&held, &Tree::new(&all), &login("ana"), noon(29));
        assert!(expectation(&other, &login("ana")).contains("Nothing waits on ana here."));
    }

    #[test]
    fn should_show_a_question_with_its_changed_answer() {
        let held: Question = serde_json::from_str(QUESTION).unwrap();
        let view = QuestionView::of(&held, &login("sam"), noon(20));
        let text = question(&view, &login("sam"));
        for line in [
            "Question Q-3: Are we using ML-DSA-44 for voting keys?",
            "sam asked the crypto team (petra) on 2026-12-17.",
            "State: Answered.",
            "Answer by petra on 2026-12-19 (the answer was changed once): No: We settled on Falcon-512 for its smaller signatures.",
            "Context: The wallet has to know the key size before the 5.2 freeze.",
            "Answers to pick from: Yes, No.",
            "What waits on the answer: pull request dashpay/platform#6101, decision D-15.",
            "Threads to tell when it is answered: thr_wallet.",
            "A computer of the asker has taken this answer to tell them.",
            "  2026-12-17  sam asked this.",
            "  2026-12-17  petra asked back: \"For identity keys too, or only voting?\"",
            "  2026-12-18  sam replied: \"Only voting.\"",
            "  2026-12-18  sam added context: \"The audit starts on Monday.\"",
            "Version 6.",
        ] {
            assert!(text.lines().any(|held| held == line), "{line}\n{text}");
        }
        assert!(text.contains("petra answered: \"Yes\"\n"), "{text}");
        assert!(
            text.contains(
                "petra changed the answer: \"No\", with a note: \"We settled on Falcon-512 for its smaller signatures.\""
            ),
            "{text}"
        );
        assert_eq!(
            question_row(&view),
            "Q-3  Answered  sam asked the crypto team (petra): Are we using ML-DSA-44 for voting keys?  Answer: No: We settled on Falcon-512 for its smaller signatures."
        );
    }

    #[test]
    fn should_show_an_epic_with_its_github_issue_and_what_belongs_to_it() {
        let held: Epic = serde_json::from_str(EPIC).unwrap();
        let view = EpicView::of(&held, &RoadmapWorld::new(&[], &[], &[]), noon(20));
        let text = epic(&view);
        for line in [
            "Epic R-3: Post-quantum identity keys",
            "State: Done. Category: pqai. Made by the import from GitHub.",
            "Areas: Mobile, Platform.",
            "Planned for: Platform v5.2.0.",
            "Progress: 2 of 5 done, 3 not read yet.",
            "Its GitHub issue: issue dashpay/platform#7012 (closed on GitHub, milestone v5.2, 6 of 8 sub-issues done) https://github.com/dashpay/platform/issues/7012",
            "Summary: Identity keys that stay safe against a quantum computer.",
            "Nothing open is in its way.",
            "  issue dashpay/platform#7100: Key rotation for identity keys  (joined by the automatic grouping on 2026-12-17)",
            "  decision D-15  (joined by sam on 2026-12-18)",
            "Taken out by a person, and not joined again automatically: issue dashpay/platform#7101.",
            "Version 11.",
        ] {
            assert!(text.lines().any(|held| held == line), "{line}\n{text}");
        }
        assert_eq!(
            epic_row(&view),
            "R-3  Done  Post-quantum identity keys  dashpay/platform  Mobile, Platform  issue dashpay/platform#7012 (closed on GitHub, milestone v5.2, 6 of 8 sub-issues done)  1 issue, 1 pull request  2 of 5 done, 3 not read yet"
        );
        // The answer about one epic says where each item stands, and when
        // a done one was done.
        let one = EpicView::one(&held, &RoadmapWorld::new(&[], &[], &[]), noon(20));
        let text = epic(&one);
        for line in [
            "  pull request dashpay/platform#6101: Hybrid signer for identity keys  Done on 2026-12-19  (joined by the automatic grouping on 2026-12-17)",
            "  question Q-3  Not read yet  (joined by sam on 2026-12-18)",
        ] {
            assert!(text.lines().any(|held| held == line), "{line}\n{text}");
        }
        let mut guessed = one.clone();
        guessed.areas_guessed = true;
        guessed.release_guessed = true;
        assert!(
            epic(&guessed).contains("Areas: Mobile, Platform (guessed from its project)."),
            "{}",
            epic(&guessed)
        );
        assert!(
            epic(&guessed).contains(
                "Planned for: Platform v5.2.0 (guessed from the milestone of its GitHub issue)."
            ),
            "{}",
            epic(&guessed)
        );
    }

    #[test]
    fn should_trace_down_to_where_it_slipped_first() {
        let step = |id: u64, depth: u32, troubles: Vec<Trouble>| TraceStep {
            expectation: ExpectationId::numbered(id),
            depth,
            what: format!("Part {id} is done."),
            expected_by: login("sam"),
            expected_of: Party::Person {
                login: login("bruno"),
            },
            due: NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(),
            first_due: NaiveDate::from_ymd_opt(2027, 1, 10).unwrap(),
            standing: if troubles.is_empty() {
                Standing::AtRisk
            } else {
                Standing::Late
            },
            days_late: (!troubles.is_empty()).then_some(3),
            troubles,
            named: depth > 0,
            explanations: Vec::new(),
        };
        let mut late = step(9, 1, vec![Trouble::Late, Trouble::DateMoved]);
        late.explanations.push(Explanation {
            set_by_agent: None,
            by: login("bruno"),
            at: noon(28),
            note: "The signer waited on a decision.".to_owned(),
            because: Some(Cause::Decision {
                decision: "D-15".parse().unwrap(),
            }),
        });
        let traced = Trace {
            of: ExpectationId::numbered(7),
            steps: vec![step(7, 0, vec![]), late],
            causes: vec![ExpectationId::numbered(9)],
            decisions: vec!["D-15".parse().unwrap()],
            truncated: true,
        };
        assert_eq!(
            trace(&traced),
            "Trace of E-7:
  E-7  At risk  due 2027-01-15  sam expects of bruno: Part 7 is done.
    E-9  Late  due 2027-01-15  sam expects of bruno: Part 9 is done.  (3 days late)  [named as the cause]
       It is late.
       Its date moved later than first asked.
       2026-12-28  bruno said why, naming decision D-15: \"The signer waited on a decision.\"
Where it slipped first: E-9.
Decisions named as a cause: D-15.
The chain goes deeper than the trace follows."
        );
    }

    #[test]
    fn should_keep_the_device_name_on_one_line() {
        let mut held: Expectation = serde_json::from_str(EXPECTATION).unwrap();
        held.set_by_agent = Some(SetByAgent {
            computer: Some("My\nMac".into()),
            thread: None,
        });
        let all = [held.clone()];
        let view = ExpectationView::of(&held, &Tree::new(&all), &login("sam"), noon(29));
        let text = expectation(&view, &login("sam"));
        assert!(text.contains("Set by an agent for sam on My Mac."));
        assert!(text.contains("sam, through an agent on My Mac, expected"));
    }
}
