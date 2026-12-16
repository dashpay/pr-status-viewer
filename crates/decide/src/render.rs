//! Decisions as plain text, for a terminal and for an agent that reads
//! one.

use decisions_client::Unavailable;
use decisions_core::api::DecisionView;
use decisions_core::decision::{DecisionOption, OptionEffort, Visibility};
use decisions_core::link::{Direction, Effect, Link};
use decisions_core::status::{DeferUntil, Status};

use crate::links::describe;

/// The line an agent puts in its last message: `Decision D-12: <question>`.
pub fn link_line(view: &DecisionView) -> String {
    format!(
        "Decision {}: {}",
        view.decision.id,
        view.decision.question.trim()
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
        Visibility::Restricted => "  [only on this computer]",
    };
    format!(
        "{}  {}  {}  {}  (decider {}){place}",
        decision.id,
        status_words(&decision.status),
        view.level.label(),
        decision.question.trim(),
        decision.decider
    )
}

fn effort(effort: OptionEffort) -> &'static str {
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
    lines.push(match decision.visibility {
        Visibility::Team => "Kept in the team's register.".to_owned(),
        Visibility::Restricted => "Kept on this computer only (restricted).".to_owned(),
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
    if let Some(outcome) = &decision.outcome {
        lines.push(format!(
            "Answered by {} on {}: {}",
            outcome.decided_by,
            outcome.decided_at.format("%Y-%m-%d"),
            outcome.answer.describe(decision)
        ));
        if let Some(note) = &outcome.note {
            lines.push(format!("Their note: {}", note.trim()));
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
