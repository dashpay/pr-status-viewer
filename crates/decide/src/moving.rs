//! `decide move`: moving decisions from this computer to the team's
//! register, for a person who asked for those to be moved, and the preview
//! that sends nothing.
//!
//! Which ones may be moved is core's to say, and the hub asks it before a
//! word is sent. Here the decisions are taken one at a time, each with a
//! result of its own, so that it is always clear which of them others can
//! read now, and who.

use std::num::NonZeroU64;

use decisions_client::{AgentMove, HubError, MoveReach, MoveStopped, MovedToTeam, can_wait};
use decisions_core::api::DecisionView;
use decisions_core::decision::{Decision, ReadAt, Visibility};
use decisions_core::ids::{DecisionId, StoreKind, ThreadId};
use decisions_core::link::{Direction, Effect, LinkTarget, NewLink};
use decisions_core::moving::{MovePreview, StaysBehind, already_moved, check_move_by_agent, texts};
use serde_json::{Value, json};

use crate::app::{App, Outcome};
use crate::cli::{Destination, Moving};
use crate::links::describe;
use crate::output::{Failure, Output};
use crate::render;

/// How the person's words are given, for the command line and for MCP
/// alike.
const HOW_TO_GIVE_THEIR_WORDS: &str =
    "Then give what they wrote with --person-said (personSaid over MCP).";

/// Puts the words given with `--person-said` with the decisions they name.
pub(crate) fn with_words(
    mut decisions: Vec<Moving>,
    said: Vec<(DecisionId, String)>,
) -> Result<Vec<Moving>, Failure> {
    for (id, words) in said {
        let Some(one) = decisions.iter_mut().find(|one| one.id == id) else {
            return Err(Failure::bad_input(format!(
                "--person-said names {id}, which is not among the decisions to move."
            )));
        };
        if one.person_said.replace(words).is_some() {
            return Err(Failure::bad_input(format!(
                "--person-said is given twice for {id}."
            )));
        }
    }
    Ok(decisions)
}

/// Refuses a list that cannot be meant: an empty one, a decision named
/// twice, and one that is in the team's register already.
fn check_list(decisions: &[Moving]) -> Result<(), Failure> {
    if decisions.is_empty() {
        return Err(Failure::bad_input("Name at least one decision to move."));
    }
    for (index, one) in decisions.iter().enumerate() {
        let id = &one.id;
        if id.store() != StoreKind::Local {
            return Err(Failure::bad_input(format!(
                "{id} is already in the team's register. Only a decision on this computer, such as L-3, can be moved. Nothing was sent."
            )));
        }
        if decisions[..index].iter().any(|other| &other.id == id) {
            return Err(Failure::bad_input(format!(
                "{id} is named twice. Nothing was sent."
            )));
        }
    }
    Ok(())
}

/// What came of one decision.
struct Row {
    /// What is printed for it.
    text: String,
    /// The same as JSON.
    json: Value,
    /// The line for the last message, when others can read it now.
    link: Option<String>,
    /// What went wrong, when something did.
    failure: Option<Failure>,
}

fn stays_json(stays: &[StaysBehind]) -> Vec<Value> {
    stays
        .iter()
        .map(|one| {
            let mut value = json!(one);
            value["text"] = json!(one.describe());
            value
        })
        .collect()
}

/// True when what is wrong is that the person's own words are missing, or
/// do not name the decision.
fn waits_for_words(failure: &Failure) -> bool {
    failure.api.as_ref().is_some_and(|api| {
        api.problems
            .iter()
            .any(|problem| problem.field == "personSaid")
    })
}

/// Who can read a decision of the team's register.
fn who_reads(restricted: bool) -> &'static str {
    if restricted {
        "Only DCG team members, its decider and whoever filed it can read it."
    } else {
        "Everyone on the team can read it."
    }
}

/// One that is in the team's register now, asked to go to the readers `to`
/// names.
fn moved_row(from: &DecisionId, to: Destination, moved: &MovedToTeam) -> Row {
    let id = &moved.id;
    let view: Option<&DecisionView> = moved.decision.as_ref();
    // As the register says it now: its person may have changed it since.
    let restricted = view.map_or(id.says_restricted(), |view| {
        view.decision.visibility == Visibility::Restricted
    });
    // An earlier move, or an earlier try of this one, may have filed it for
    // others than were named now.
    let other_readers = restricted != (to == Destination::Restricted);
    let marked = view.is_some_and(|view| view.decision.moved_by_agent.is_some());
    let link = view.map(|view| {
        format!(
            "Decision {id}, moved from {from}: {}",
            render::flat(&view.decision.question)
        )
    });
    let mut lines = Vec::new();
    if moved.already_moved {
        lines.push(format!(
            "{from} was already replaced by {id}. Nothing was sent."
        ));
    } else {
        lines.push(format!(
            "Moved {from} to the team's register: it is {id} now. {} No grading was asked for.",
            who_reads(restricted)
        ));
        lines.push(if marked {
            "It is marked as moved by an agent.".to_owned()
        } else {
            "Warning: the team's register did not mark it as moved by an agent. An older service does not. Say so in your last message.".to_owned()
        });
        if moved.text_differs {
            lines.push(format!(
                "Warning: an earlier try filed {id}, and {from} or {id} was edited since. {id} was left as it is. Compare the two."
            ));
        }
        for one in &moved.stays_behind {
            lines.push(format!("Stays on this computer: {}", one.describe()));
        }
    }
    if other_readers {
        lines.push(format!(
            "Warning: you asked for --to {}, and it is there as {id} from an earlier move. {} Only your person can change that, in PR Status. Say so in your last message.",
            to.as_str(),
            who_reads(restricted)
        ));
    }
    Row {
        text: lines.join("\n  "),
        json: json!({
            "from": from,
            "result": if moved.already_moved { "alreadyMoved" } else { "moved" },
            "id": id,
            "markedAsAgent": marked,
            "textDiffers": moved.text_differs,
            "otherReaders": other_readers,
            "staysBehind": stays_json(&moved.stays_behind),
            "link": link,
            "decision": view,
            "error": null,
        }),
        link: link.filter(|_| !moved.already_moved),
        failure: None,
    }
}

/// One that was not moved, or not to the end. It says what this try did and
/// no more: an earlier one may have filed it.
fn stopped_row(from: &DecisionId, stopped: MoveStopped) -> Row {
    let MoveStopped { error, reach } = stopped;
    let mut failure = Failure::from(error);
    if waits_for_words(&failure) {
        failure.message = format!("{} {HOW_TO_GIVE_THEIR_WORDS}", failure.message);
    }
    let again = "Make the same move again: it is filed only once.";
    let (result, id, what) = match &reach {
        MoveReach::Nothing => (
            "notMoved",
            None,
            format!("{from} was not moved. This try filed nothing."),
        ),
        MoveReach::Unknown => (
            "noAnswer",
            None,
            format!(
                "{from}: the service gave no clear answer, so others may be able to read it already. It is still open on this computer. {again}"
            ),
        ),
        MoveReach::Filed(id) => (
            "notFinished",
            Some(id.clone()),
            format!(
                "{from} is in the team's register as {id}. {} It is still open on this computer too. {again}",
                who_reads(id.says_restricted())
            ),
        ),
    };
    Row {
        text: what,
        json: json!({
            "from": from,
            "result": result,
            "id": id,
            "error": failure.error_json(),
        }),
        link: None,
        failure: Some(failure),
    }
}

fn not_tried_row(from: &DecisionId) -> Row {
    Row {
        text: format!("{from} was not tried. This run sent nothing of it."),
        json: json!({"from": from, "result": "notTried", "id": null, "error": null}),
        link: None,
        failure: None,
    }
}

/// Everything that came of a move, as one output, or as a failure that
/// carries it when not every decision is in the team's register now.
fn report(to: Destination, who: &str, rows: Vec<Row>) -> Outcome {
    let count = |result: &str| {
        rows.iter()
            .filter(|row| row.json["result"] == result)
            .count()
    };
    let (moved, before) = (count("moved"), count("alreadyMoved"));
    let asked = rows.len();
    let single = asked == 1;
    let document = json!({
        "to": to,
        "asked": asked,
        "moved": moved,
        "alreadyMoved": before,
        "decisions": rows.iter().map(|row| row.json.clone()).collect::<Vec<_>>(),
    });
    let mut lines = Vec::new();
    if !single {
        lines.push(format!(
            "Moved {moved} of {asked} decisions to the team's register."
        ));
    }
    for row in &rows {
        // Why is on standard error when there is only one to speak of.
        match &row.failure {
            Some(failure) if !single => {
                lines.push(format!("{} Why: {}", row.text, failure.message))
            }
            _ => lines.push(row.text.clone()),
        }
    }
    let links: Vec<&str> = rows.iter().filter_map(|row| row.link.as_deref()).collect();
    if !links.is_empty() {
        let these = if links.len() == 1 {
            "this line"
        } else {
            "these lines"
        };
        lines.push(format!(
            "It cannot be taken back. Put {these} in your last message, so {who} knows what others can read now:"
        ));
        lines.extend(links.iter().map(|link| (*link).to_owned()));
    }
    let output = Output::new(lines.join("\n"), document);
    let Some(first) = rows.into_iter().find_map(|row| row.failure) else {
        return Ok(output);
    };
    let message = if single {
        first.message.clone()
    } else {
        format!(
            "{} of {asked} decisions are not in the team's register, or not finished. The first: {}",
            asked - moved - before,
            first.message
        )
    };
    Err(Failure {
        message,
        report: Some(Box::new(output)),
        ..first
    })
}

/// What one move that went through prints.
#[cfg(test)]
pub(crate) fn receipt(who: &str, from: &DecisionId, moved: &MovedToTeam) -> Output {
    report(
        Destination::Team,
        who,
        vec![moved_row(from, Destination::Team, moved)],
    )
    .unwrap()
}

/// `text` as it is, set off line by line, so that it cannot be taken for a
/// line of the tool's own.
fn set_off(text: &str) -> String {
    text.split('\n')
        .map(|line| format!("  | {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn link_fact(number: usize, link: &NewLink) -> String {
    let way = match link.direction {
        Direction::Blocks => "it blocks",
        Direction::BlockedBy => "it is blocked by",
    };
    let mut text = format!("Link {number}: {way} {}", describe(&link.target));
    if let LinkTarget::Work { brief, .. } = &link.target {
        text.push_str(&format!(
            ", with {} on {} at {} effort",
            brief.model,
            brief.provider,
            brief.effort.as_str()
        ));
    }
    for entry in &link.on_choice {
        let what = match &entry.effect {
            Effect::Skip => "leave it alone",
            Effect::Run { .. } => "run",
        };
        text.push_str(&format!("; if {} is chosen, {what}", entry.option));
    }
    text.push('.');
    text
}

/// Everything of the filing beside its texts, one line each.
fn facts(preview: &MovePreview) -> Vec<String> {
    let filing = &preview.filing;
    let mut facts = Vec::new();
    if let Some(decider) = &filing.decider {
        facts.push(format!("Decider: {decider}."));
    }
    if let Some(project) = &filing.project {
        facts.push(format!("Project: {project}."));
    }
    if filing.cannot_be_undone {
        facts.push("Marked \"cannot be undone\".".to_owned());
    }
    if !filing.grading_depth.is_full() {
        facts.push(format!("Grading: {}.", filing.grading_depth.as_str()));
    }
    if let Some(due) = filing.due_at {
        facts.push(format!("Needed by {}.", due.format("%Y-%m-%d")));
    }
    for option in &filing.options {
        let undone = if option.can_be_undone {
            "can be undone"
        } else {
            "cannot be undone"
        };
        facts.push(format!(
            "Option {}: {}, {undone}.",
            option.id,
            render::effort(option.effort)
        ));
    }
    if let Some(pick) = &filing.author_pick {
        facts.push(format!("The author's pick: {}.", pick.option));
    }
    facts.extend(
        (1..)
            .zip(&filing.links)
            .map(|(number, link)| link_fact(number, link)),
    );
    if !filing.linked_decisions.is_empty() {
        let ids: Vec<String> = filing
            .linked_decisions
            .iter()
            .map(ToString::to_string)
            .collect();
        facts.push(format!("Must agree with: {}.", ids.join(", ")));
    }
    for read_at in &filing.read_at {
        facts.push(match read_at {
            ReadAt::Commit { repo, commit } => format!("Read at commit {commit} of {repo}."),
            ReadAt::PullRequest { repo, number, head } => {
                format!("Read at pull request {repo}#{number}, commit {head}.")
            }
        });
    }
    facts
}

/// What is sent beside the filing: where the copy came from and who moved
/// it.
fn also_sent(held: &Decision, thread: Option<&ThreadId>) -> String {
    let filer = held.filed_by.thread.as_ref().map_or_else(
        || "no thread that filed it".to_owned(),
        |thread| format!("the thread that filed it ({thread})"),
    );
    let mover = thread.map_or_else(String::new, |thread| format!(" and your thread ({thread})"));
    format!(
        "Also sent: its id here ({}), the day it was filed ({}), {filer}, and that an agent moved it, with the name of this tool's device{mover}.",
        held.id,
        held.created_at.format("%Y-%m-%d")
    )
}

/// One decision as a preview shows it.
fn preview_row(
    to: Destination,
    held: &Decision,
    preview: &MovePreview,
    refused: Option<&Failure>,
    has_words: bool,
    thread: Option<&ThreadId>,
) -> (String, Value) {
    let (id, version, decider) = (&preview.id, preview.version, &held.decider);
    let moved_to = already_moved(held);
    let (readers, whole) = match to {
        Destination::Team => ("Everyone on the team", "the whole team, since not everyone"),
        Destination::Restricted => (
            "DCG team members, its decider and whoever filed it",
            "its other readers, since not all of them",
        ),
    };
    let mut lines = vec![format!(
        "{id}, version {version}. {readers} could read all of this, and it could not be taken back:"
    )];
    for held in texts(&preview.filing) {
        lines.push(format!("{}:", capital(&held.place)));
        lines.push(set_off(held.text));
    }
    lines.extend(facts(preview));
    let sent = also_sent(held, thread);
    lines.push(sent.clone());
    lines.push(format!("What stays on this computer with {id}:"));
    lines.extend(
        preview
            .stays_behind
            .iter()
            .map(|one| format!("- {}", one.describe())),
    );
    if !preview.mentions.is_empty() {
        lines.push(format!(
            "What will make no sense to {whole} can open these:"
        ));
        lines.extend(
            preview
                .mentions
                .iter()
                .map(|one| format!("- {} names {}.", capital(&one.place), one.decision)),
        );
    }
    if preview.security_signs.is_empty() {
        lines.push(
            "No word in it suggests something that is not public. This looks for words only: read the text yourself."
                .to_owned(),
        );
    } else {
        lines.push("It may hold something that is not public:".to_owned());
        lines.extend(
            preview
                .security_signs
                .iter()
                .map(|one| format!("- {} says \"{}\".", capital(&one.place), one.words)),
        );
        lines.push(match to {
            Destination::Team => format!(
                "Tell {decider} what in it may not be public, and move it only after they confirm {id} by name. This looks for words only: read the text yourself."
            ),
            Destination::Restricted => "A restricted decision may hold such a thing. This looks for words only: read the text yourself.".to_owned(),
        });
    }
    match (moved_to, refused) {
        (Some(to), _) => lines.push(format!(
            "It was already replaced by {to}: moving it again would send nothing."
        )),
        // All that is missing is the person's word, which was asked for just
        // above.
        (None, Some(failure)) if !has_words && waits_for_words(failure) => lines.push(format!(
            "To move it, once {decider} confirmed it: decide move {id}@{version} --to {} --person-said {id}=\"<what they wrote>\"",
            to.as_str()
        )),
        (None, Some(failure)) => {
            lines.push(format!("It would be refused now: {}", failure.message));
        }
        (None, None) => lines.push(format!(
            "To move it, when {decider} asked for this one to be moved: decide move {id}@{version} --to {}",
            to.as_str()
        )),
    }
    let json = json!({
        "id": id,
        "version": version,
        "filing": preview.filing,
        "alsoSent": sent,
        "staysBehind": stays_json(&preview.stays_behind),
        "mentions": preview.mentions,
        "securitySigns": preview.security_signs,
        "alreadyMoved": moved_to,
        "refused": refused.filter(|_| moved_to.is_none()).map(Failure::error_json),
    });
    (lines.join("\n"), json)
}

impl App {
    /// `decide move`: moves the decisions named to the team's register, in
    /// the name of the person the tool works for, each at the version that
    /// was read and never at a newer one. One that is refused does not stop
    /// the others. When the service cannot be used the rest are not tried.
    /// Nothing waits in the outbox. Made again, it files nothing twice.
    pub async fn move_decisions(&self, to: Destination, decisions: Vec<Moving>) -> Outcome {
        check_list(&decisions)?;
        let mut asked: Vec<(DecisionId, NonZeroU64, Option<String>)> = Vec::new();
        for one in decisions {
            let Some(version) = one.version else {
                return Err(Failure::bad_input(format!(
                    "Give the version you read of {id}, as {id}@2. `decide read {id}` shows it, and so does a preview. Nothing was sent.",
                    id = one.id
                )));
            };
            asked.push((one.id, version, one.person_said));
        }
        let hub = self.hub().await?;
        self.check_sender(&hub, "moving it", Failure::from).await?;
        let mut rows = Vec::new();
        let mut service_is_away = false;
        for (id, version, person_said) in asked {
            if service_is_away {
                rows.push(not_tried_row(&id));
                continue;
            }
            let by = AgentMove {
                to: to.readers(),
                thread: self.thread(),
                person_said,
            };
            rows.push(
                match hub.move_to_team_by_agent(&id, version.get(), by).await {
                    Ok(moved) => moved_row(&id, to, &moved),
                    Err(stopped) => {
                        service_is_away = can_wait(&stopped.error)
                            || matches!(stopped.error, HubError::Unavailable(_));
                        stopped_row(&id, stopped)
                    }
                },
            );
        }
        report(to, hub.login().as_str(), rows)
    }

    /// `decide move --preview`: what moving the decisions named would show
    /// their readers there, leave behind and break. It reads this computer's register
    /// and asks the service nothing.
    pub async fn preview_moves(&self, to: Destination, decisions: Vec<Moving>) -> Outcome {
        check_list(&decisions)?;
        let hub = self.hub().await?;
        let thread = self.thread();
        let mut texts = vec!["Preview. Nothing was sent and nothing changed.".to_owned()];
        let mut previews = Vec::new();
        for one in decisions {
            let (held, preview) = hub.preview_move(&one.id, to.readers()).await?;
            let refused = check_move_by_agent(
                &held,
                hub.login(),
                to.readers(),
                one.version.map_or(held.version, NonZeroU64::get),
                one.person_said.as_deref(),
            )
            .err()
            .map(Failure::refused);
            let (text, json) = preview_row(
                to,
                &held,
                &preview,
                refused.as_ref(),
                one.person_said.is_some(),
                thread.as_ref(),
            );
            texts.push(text);
            previews.push(json);
        }
        Ok(Output::new(
            texts.join("\n\n"),
            json!({
                "preview": true,
                "sent": false,
                "to": to,
                "decisions": previews,
            }),
        ))
    }
}
