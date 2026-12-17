//! Validation. Every check reports all the problems it finds, not only the
//! first, so whoever filed (often an agent) can fix them in one go.
//!
//! Some things cannot be wrong by the time these checks run, because the
//! types refuse them when JSON is read: an empty or misshapen id, a login
//! GitHub would not accept, a status that does not exist.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::decision::ReadAt;
use crate::decision::{Decision, DecisionOption, Pick, Visibility};
use crate::filing::NewDecision;
use crate::ids::{DecisionId, Login, OptionId, StoreKind};
use crate::limits::{
    MAX_AREA_CHARS, MAX_BRIEF_FIELD_CHARS, MAX_EFFECT_TEXT_CHARS, MAX_LINKED_DECISIONS, MAX_LINKS,
    MAX_NOTE_CHARS, MAX_OPTION_TEXT_CHARS, MAX_OPTION_TITLE_CHARS, MAX_OPTIONS, MAX_POINT_CHARS,
    MAX_POINTS, MAX_PROMPT_CHARS, MAX_QUESTION_CHARS, MAX_READ_AT, MAX_REASON_CHARS, MAX_WHY_CHARS,
    MIN_OPTIONS, chars,
};
use crate::link::{Direction, Effect, LinkTarget, OnChoice, WorkBrief};
use crate::outcome::Answer;

/// One thing wrong with what was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Where it is, as a path into the JSON that was sent, such as
    /// `options[1].title`.
    pub field: String,
    /// What is wrong and what is expected, as one plain sentence.
    pub message: String,
}

impl Problem {
    /// A problem at `field`.
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }

    /// All the problems on one line, for an error message.
    pub fn join(problems: &[Problem]) -> String {
        problems
            .iter()
            .map(Problem::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

/// Collects problems as checks run.
#[derive(Default)]
pub(crate) struct Problems(Vec<Problem>);

impl Problems {
    pub(crate) fn add(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem::new(field, message));
    }

    pub(crate) fn extend(&mut self, more: Vec<Problem>) {
        self.0.extend(more);
    }

    pub(crate) fn into_vec(self) -> Vec<Problem> {
        self.0
    }

    /// Requires `text` to hold something other than spaces and to fit in
    /// `max` characters.
    pub(crate) fn text(&mut self, field: &str, what: &str, text: &str, max: usize) {
        if text.trim().is_empty() {
            self.add(field, format!("{what} is empty."));
        } else {
            self.at_most(field, what, text, max);
        }
    }

    /// Requires `question` to be a question: not empty, one line, ending
    /// in a question mark, and within [`MAX_QUESTION_CHARS`]. A decision's
    /// question and a question one person asks another are held to the
    /// same checks.
    pub(crate) fn question(&mut self, field: &str, question: &str) {
        let question = question.trim();
        if question.is_empty() {
            self.add(field, "The question is empty.");
        } else {
            if !question.ends_with('?') {
                self.add(field, "The question must end in a question mark.");
            }
            if question.contains('\n') {
                self.add(field, "The question must be one line.");
            }
            self.at_most(field, "The question", question, MAX_QUESTION_CHARS);
        }
    }

    /// Requires `text` to fit in `max` characters. Empty is fine.
    pub(crate) fn at_most(&mut self, field: &str, what: &str, text: &str, max: usize) {
        let length = chars(text);
        if length > max {
            self.add(
                field,
                format!("{what} is {length} characters long; the most is {max}."),
            );
        }
    }

    /// Requires a list to hold at most `max` entries.
    pub(crate) fn count(&mut self, field: &str, what: &str, length: usize, max: usize) {
        if length > max {
            self.add(
                field,
                format!("There are {length} {what}; the most is {max}."),
            );
        }
    }
}

/// The parts of a filing and of a stored decision that the same rules
/// apply to.
struct Content<'a> {
    id: Option<&'a DecisionId>,
    question: &'a str,
    why_it_matters: &'a str,
    decider: Option<&'a Login>,
    area: Option<&'a str>,
    options: &'a [DecisionOption],
    author_pick: Option<&'a Pick>,
    links: Vec<(&'a LinkTarget, Direction, &'a [OnChoice])>,
    linked_decisions: &'a [DecisionId],
    read_at: &'a [ReadAt],
    visibility: Visibility,
}

/// Checks a filing before a decision is made from it.
///
/// It asks for: a question that is one line and ends in a question mark; a
/// "why it matters"; a decider; at least two options with ids that differ
/// (letter case aside), each with a title, what it means and what happens
/// next; picks that name options the filing has; links whose per-option
/// entries name its options; and every text within its size limit. Pros and
/// cons may be left empty at filing: see [`ready_for_decider`].
pub fn validate_filing(filing: &NewDecision) -> Vec<Problem> {
    check_content(&Content {
        id: None,
        question: &filing.question,
        why_it_matters: &filing.why_it_matters,
        decider: filing.decider.as_ref(),
        area: filing.area.as_deref(),
        options: &filing.options,
        author_pick: filing.author_pick.as_ref(),
        links: filing
            .links
            .iter()
            .map(|link| (&link.target, link.direction, link.on_choice.as_slice()))
            .collect(),
        linked_decisions: &filing.linked_decisions,
        read_at: &filing.read_at,
        visibility: filing.visibility,
    })
}

/// Checks a stored decision by the same rules as a filing, and that its id
/// belongs to the store its visibility calls for. The edits in
/// [`crate::edit`] run it on the changed record before they keep it.
pub fn validate_decision(decision: &Decision) -> Vec<Problem> {
    let mut problems = check_content(&Content {
        id: Some(&decision.id),
        question: &decision.question,
        why_it_matters: &decision.why_it_matters,
        decider: Some(&decision.decider),
        area: decision.area.as_deref(),
        options: &decision.options,
        author_pick: decision.author_pick.as_ref(),
        links: decision
            .links
            .iter()
            .map(|link| (&link.target, link.direction, link.on_choice.as_slice()))
            .collect(),
        linked_decisions: &decision.linked_decisions,
        read_at: &decision.read_at,
        visibility: decision.visibility,
    });
    if let Some(problem) = store_problem(&decision.id, decision.visibility) {
        problems.push(problem);
    }
    problems
}

/// The problem with keeping a decision of this visibility under this id, if
/// there is one: a restricted decision lives only in a local store (`L-`
/// ids) and a team decision only in the service (`D-` ids).
pub fn store_problem(id: &DecisionId, visibility: Visibility) -> Option<Problem> {
    if id.store() == visibility.store() {
        return None;
    }
    let message = match visibility {
        Visibility::Restricted => {
            "A restricted decision is kept only on its decider's computer, never in the team's service."
        }
        Visibility::Team => {
            "A team decision is kept in the team's service, not in a restricted local store."
        }
    };
    Some(Problem::new("visibility", message))
}

fn check_content(content: &Content<'_>) -> Vec<Problem> {
    let mut problems = Problems::default();

    problems.question("question", content.question);
    problems.text(
        "whyItMatters",
        "\"Why it matters\"",
        content.why_it_matters,
        MAX_WHY_CHARS,
    );
    if content.decider.is_none() {
        problems.add(
            "decider",
            "There is no decider. Name the one person whose call this is.",
        );
    }
    if let Some(area) = content.area {
        problems.text("area", "The area", area, MAX_AREA_CHARS);
    }

    check_options(content.options, &mut problems);

    if let Some(pick) = content.author_pick {
        if !has_option(content.options, &pick.option) {
            problems.add(
                "authorPick.option",
                format!(
                    "The author's pick names option {}, which does not exist.",
                    pick.option
                ),
            );
        }
        problems.text(
            "authorPick.reason",
            "The reason for the author's pick",
            &pick.reason,
            MAX_REASON_CHARS,
        );
    }

    problems.count("links", "links", content.links.len(), MAX_LINKS);
    let mut seen_targets: Vec<(&LinkTarget, Direction)> = Vec::new();
    for (index, (target, direction, on_choice)) in content.links.iter().enumerate() {
        let field = format!("links[{index}]");
        check_target(&field, target, content, &mut problems);
        // Work has no identity beyond its brief, and two pieces of work may
        // share one, so it is never a duplicate.
        let is_work = matches!(target, LinkTarget::Work { .. });
        if !is_work
            && seen_targets
                .iter()
                .any(|(seen, way)| way == direction && same_target(seen, target))
        {
            problems.add(&field, "The same thing is already linked this way.");
        }
        seen_targets.push((target, *direction));
        let mut seen_options: Vec<&OptionId> = Vec::new();
        for (entry_index, entry) in on_choice.iter().enumerate() {
            let entry_field = format!("{field}.onChoice[{entry_index}]");
            if !has_option(content.options, &entry.option) {
                problems.add(
                    format!("{entry_field}.option"),
                    format!("There is no option {}.", entry.option),
                );
            }
            if seen_options.contains(&&entry.option) {
                problems.add(
                    format!("{entry_field}.option"),
                    format!("Option {} has two entries on this link.", entry.option),
                );
            }
            seen_options.push(&entry.option);
            if let Effect::Run { text: Some(text) } = &entry.effect {
                problems.at_most(
                    &format!("{entry_field}.effect.text"),
                    "The text",
                    text,
                    MAX_EFFECT_TEXT_CHARS,
                );
            }
        }
    }

    problems.count(
        "linkedDecisions",
        "linked decisions",
        content.linked_decisions.len(),
        MAX_LINKED_DECISIONS,
    );
    for (index, linked) in content.linked_decisions.iter().enumerate() {
        let field = format!("linkedDecisions[{index}]");
        check_other_decision(&field, linked, content, &mut problems);
        if content.linked_decisions[..index].contains(linked) {
            problems.add(&field, format!("{linked} is listed twice."));
        }
    }

    problems.count(
        "readAt",
        "\"read at\" references",
        content.read_at.len(),
        MAX_READ_AT,
    );
    for (index, read_at) in content.read_at.iter().enumerate() {
        if let ReadAt::PullRequest { number: 0, .. } = read_at {
            problems.add(
                format!("readAt[{index}].number"),
                "A pull request number starts at 1.",
            );
        }
    }

    problems.into_vec()
}

fn has_option(options: &[DecisionOption], id: &OptionId) -> bool {
    options.iter().any(|option| &option.id == id)
}

fn same_target(a: &LinkTarget, b: &LinkTarget) -> bool {
    use LinkTarget as T;
    match (a, b) {
        (
            T::PullRequest {
                repo: a, number: x, ..
            },
            T::PullRequest {
                repo: b, number: y, ..
            },
        )
        | (T::Issue { repo: a, number: x }, T::Issue { repo: b, number: y })
        | (
            T::Epic {
                repo: a, number: x, ..
            },
            T::Epic {
                repo: b, number: y, ..
            },
        ) => a == b && x == y,
        (T::Thread { thread: a }, T::Thread { thread: b }) => a == b,
        (T::QuestionCard { thread: a, card: x }, T::QuestionCard { thread: b, card: y }) => {
            a == b && x == y
        }
        (T::Decision { decision: a }, T::Decision { decision: b }) => a == b,
        _ => false,
    }
}

fn check_options(options: &[DecisionOption], problems: &mut Problems) {
    if options.len() < MIN_OPTIONS {
        problems.add(
            "options",
            format!(
                "A decision needs at least {MIN_OPTIONS} options; this has {}. \"Do nothing\" and \"decide later\" count.",
                options.len()
            ),
        );
    }
    problems.count("options", "options", options.len(), MAX_OPTIONS);
    for (index, option) in options.iter().enumerate() {
        let field = format!("options[{index}]");
        if options[..index]
            .iter()
            .any(|earlier| earlier.id.as_str().eq_ignore_ascii_case(option.id.as_str()))
        {
            problems.add(
                format!("{field}.id"),
                format!("Two options have the id {}.", option.id),
            );
        }
        problems.extend(option_problems(option, &field));
    }
}

/// Checks one option by itself: its title, what it means and what happens
/// next must be there, and its texts and lists within their limits. `field`
/// is where the option sits, such as `options[1]`.
pub fn option_problems(option: &DecisionOption, field: &str) -> Vec<Problem> {
    let mut problems = Problems::default();
    problems.text(
        &format!("{field}.title"),
        "The option's title",
        &option.title,
        MAX_OPTION_TITLE_CHARS,
    );
    problems.text(
        &format!("{field}.whatItMeans"),
        "\"What it means\"",
        &option.what_it_means,
        MAX_OPTION_TEXT_CHARS,
    );
    problems.text(
        &format!("{field}.whatHappensNext"),
        "\"What happens next\"",
        &option.what_happens_next,
        MAX_OPTION_TEXT_CHARS,
    );
    points(
        &mut problems,
        &format!("{field}.pros"),
        "pros",
        &option.pros,
    );
    points(
        &mut problems,
        &format!("{field}.cons"),
        "cons",
        &option.cons,
    );
    problems.into_vec()
}

/// Checks a list of pros or cons: not too many, none empty, none too long.
pub(crate) fn points(problems: &mut Problems, field: &str, what: &str, list: &[String]) {
    problems.count(field, what, list.len(), MAX_POINTS);
    for (index, point) in list.iter().enumerate() {
        problems.text(
            &format!("{field}[{index}]"),
            "This entry",
            point,
            MAX_POINT_CHARS,
        );
    }
}

fn check_target(field: &str, target: &LinkTarget, content: &Content<'_>, problems: &mut Problems) {
    match target {
        LinkTarget::PullRequest { number: 0, .. }
        | LinkTarget::Issue { number: 0, .. }
        | LinkTarget::Epic { number: 0, .. } => {
            problems.add(
                format!("{field}.target.number"),
                "Issue and pull request numbers start at 1.",
            );
        }
        LinkTarget::Work { brief, .. } => {
            problems.extend(brief_problems(brief, &format!("{field}.target.brief")));
        }
        LinkTarget::Decision { decision } => {
            check_other_decision(
                &format!("{field}.target.decision"),
                decision,
                content,
                problems,
            );
        }
        _ => {}
    }
}

/// A decision may not point at itself, and a team decision may not point at
/// a restricted one: its id would tell the team that the restricted
/// decision exists.
fn check_other_decision(
    field: &str,
    other: &DecisionId,
    content: &Content<'_>,
    problems: &mut Problems,
) {
    if content.id == Some(other) {
        problems.add(field, "A decision cannot be linked to itself.");
    }
    if content.visibility == Visibility::Team && other.store() == StoreKind::Local {
        problems.add(
            field,
            format!("A team decision cannot name the restricted decision {other}."),
        );
    }
}

/// Checks a prepared brief: every field is needed to start the thread.
pub fn brief_problems(brief: &WorkBrief, field: &str) -> Vec<Problem> {
    let mut problems = Problems::default();
    for (name, what, text) in [
        ("title", "The title", &brief.title),
        ("t3Project", "The T3 project", &brief.t3_project),
        ("baseBranch", "The base branch", &brief.base_branch),
        ("provider", "The provider", &brief.provider),
        ("model", "The model", &brief.model),
    ] {
        problems.text(
            &format!("{field}.{name}"),
            what,
            text,
            MAX_BRIEF_FIELD_CHARS,
        );
    }
    problems.text(
        &format!("{field}.prompt"),
        "The prompt",
        &brief.prompt,
        MAX_PROMPT_CHARS,
    );
    problems.into_vec()
}

/// What still keeps a decision from going to its decider. Empty when it is
/// ready.
///
/// It needs a grading that is not out of date (it covers every option the
/// decision has now, and what it read has not moved: see
/// [`crate::grading::Grading::stale_reasons`]), and at least one pro and
/// one con for every option. Pros and cons count whether they are on the
/// option itself or in the grading's entry for it.
pub fn ready_for_decider(decision: &Decision) -> Vec<Problem> {
    let mut problems = Problems::default();
    let report = decision.grading.as_ref().map(|grading| &grading.report);
    if report.is_none() {
        problems.add("grading", "The decision has not been graded yet.");
    }
    for reason in decision.grading_stale_reasons() {
        problems.add(
            "grading",
            format!("{} The decision has to be graded again.", reason.describe()),
        );
    }
    for (index, option) in decision.options.iter().enumerate() {
        let grade = report.and_then(|report| report.grade(&option.id));
        let has_pro = !option.pros.is_empty() || grade.is_some_and(|grade| !grade.pros.is_empty());
        let has_con = !option.cons.is_empty() || grade.is_some_and(|grade| !grade.cons.is_empty());
        if !has_pro {
            problems.add(
                format!("options[{index}].pros"),
                format!("Option {} has no pro yet.", option.id),
            );
        }
        if !has_con {
            problems.add(
                format!("options[{index}].cons"),
                format!("Option {} has no con yet.", option.id),
            );
        }
    }
    problems.into_vec()
}

/// Checks an answer before it is recorded: a chosen option must be one the
/// decision has, an answer in the decider's own words must say something,
/// and the answer and the note must fit their limits.
pub fn answer_problems(decision: &Decision, answer: &Answer, note: Option<&str>) -> Vec<Problem> {
    let mut problems = Problems::default();
    match answer {
        Answer::Option { option } => {
            if decision.option(option).is_none() {
                problems.add(
                    "answer.option",
                    format!("The decision has no option {option}."),
                );
            }
        }
        Answer::Other { text } => {
            problems.text("answer.text", "The answer", text, MAX_NOTE_CHARS);
        }
    }
    if let Some(note) = note {
        problems.at_most("note", "The note", note, MAX_NOTE_CHARS);
    }
    problems.into_vec()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::link::NewLink;
    use crate::testing::{brief, decision, filing, graded, option, option_id, repo, thread};

    fn fields(problems: &[Problem]) -> Vec<&str> {
        problems
            .iter()
            .map(|problem| problem.field.as_str())
            .collect()
    }

    #[test]
    fn should_accept_a_complete_filing() {
        assert_eq!(validate_filing(&filing()), Vec::new());
    }

    #[test]
    fn should_accept_options_without_pros_or_cons_at_filing() {
        let mut new = filing();
        for option in &mut new.options {
            option.pros.clear();
            option.cons.clear();
        }
        assert_eq!(validate_filing(&new), Vec::new());
    }

    #[test]
    fn should_ask_for_a_question_that_ends_in_a_question_mark() {
        let mut new = filing();
        new.question = "Pick a host".to_owned();
        assert_eq!(fields(&validate_filing(&new)), vec!["question"]);
        new.question = "   ".to_owned();
        assert_eq!(
            validate_filing(&new),
            vec![Problem::new("question", "The question is empty.")]
        );
        new.question = "Which host?\nAnd why?".to_owned();
        assert_eq!(fields(&validate_filing(&new)), vec!["question"]);
        // Spaces after the question mark do not matter.
        new.question = "Which host?  ".to_owned();
        assert_eq!(validate_filing(&new), Vec::new());
    }

    #[test]
    fn should_ask_for_why_it_matters_and_a_decider() {
        let mut new = filing();
        new.why_it_matters = String::new();
        new.decider = None;
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["whyItMatters", "decider"]
        );
    }

    #[test]
    fn should_ask_for_at_least_two_options() {
        let mut new = filing();
        new.options.truncate(1);
        new.author_pick = None;
        let problems = validate_filing(&new);
        assert_eq!(fields(&problems), vec!["options"]);
        assert!(problems[0].message.contains("at least 2"));
        new.options.clear();
        assert_eq!(fields(&validate_filing(&new)), vec!["options"]);
    }

    #[test]
    fn should_refuse_two_options_with_the_same_id_whatever_the_case() {
        let mut new = filing();
        new.options.push(option("a"));
        let problems = validate_filing(&new);
        assert_eq!(fields(&problems), vec!["options[2].id"]);
    }

    #[test]
    fn should_ask_each_option_for_its_texts() {
        let mut new = filing();
        new.options[1].title = " ".to_owned();
        new.options[1].what_it_means = String::new();
        new.options[1].what_happens_next = String::new();
        new.options[0].pros = vec![String::new()];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec![
                "options[0].pros[0]",
                "options[1].title",
                "options[1].whatItMeans",
                "options[1].whatHappensNext"
            ]
        );
    }

    #[test]
    fn should_refuse_a_pick_that_names_no_option() {
        let mut new = filing();
        new.author_pick = Some(Pick {
            option: option_id("Z"),
            reason: String::new(),
        });
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["authorPick.option", "authorPick.reason"]
        );
    }

    #[test]
    fn should_report_every_problem_at_once() {
        let mut new = filing();
        new.question = "No question mark".to_owned();
        new.why_it_matters = String::new();
        new.decider = None;
        new.options.truncate(1);
        new.author_pick = Some(Pick {
            option: option_id("Z"),
            reason: "Because.".to_owned(),
        });
        assert_eq!(
            fields(&validate_filing(&new)),
            vec![
                "question",
                "whyItMatters",
                "decider",
                "options",
                "authorPick.option"
            ]
        );
    }

    #[test]
    fn should_hold_texts_to_their_limits_counted_in_characters() {
        let mut new = filing();
        new.question = format!("{}?", "é".repeat(MAX_QUESTION_CHARS - 1));
        assert_eq!(validate_filing(&new), Vec::new());
        new.question = format!("{}?", "é".repeat(MAX_QUESTION_CHARS));
        let problems = validate_filing(&new);
        assert_eq!(fields(&problems), vec!["question"]);
        assert!(problems[0].message.contains("301 characters"));

        let mut new = filing();
        new.why_it_matters = "x".repeat(MAX_WHY_CHARS + 1);
        new.options[0].pros = vec!["p".to_owned(); MAX_POINTS + 1];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["whyItMatters", "options[0].pros"]
        );
    }

    #[test]
    fn should_check_links_against_the_options() {
        let mut new = filing();
        let mut link = NewLink::blocks(LinkTarget::Thread {
            thread: thread("t1"),
        });
        link.on_choice = vec![
            OnChoice {
                option: option_id("A"),
                effect: Effect::Skip,
            },
            OnChoice {
                option: option_id("A"),
                effect: Effect::Run { text: None },
            },
            OnChoice {
                option: option_id("Q"),
                effect: Effect::Skip,
            },
        ];
        new.links = vec![link];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["links[0].onChoice[1].option", "links[0].onChoice[2].option"]
        );
    }

    #[test]
    fn should_refuse_the_same_target_linked_twice_the_same_way() {
        let mut new = filing();
        let pr = || LinkTarget::pull_request(repo("dashpay/platform"), 5);
        new.links = vec![
            NewLink::blocks(pr()),
            NewLink::blocked_by(pr()),
            NewLink::blocks(LinkTarget::pull_request(repo("Dashpay/Platform"), 5)),
        ];
        assert_eq!(fields(&validate_filing(&new)), vec!["links[2]"]);
    }

    #[test]
    fn should_allow_two_pieces_of_work_with_the_same_brief() {
        let mut new = filing();
        let work = || {
            NewLink::blocks(LinkTarget::Work {
                brief: brief("Do it"),
                started: None,
            })
        };
        new.links = vec![work(), work()];
        assert_eq!(validate_filing(&new), Vec::new());
    }

    #[test]
    fn should_ask_a_brief_for_every_field() {
        let mut empty = brief("x");
        empty.title = String::new();
        empty.prompt = " ".to_owned();
        empty.model = String::new();
        let mut new = filing();
        new.links = vec![NewLink::blocks(LinkTarget::Work {
            brief: empty,
            started: None,
        })];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec![
                "links[0].target.brief.title",
                "links[0].target.brief.model",
                "links[0].target.brief.prompt"
            ]
        );
    }

    #[test]
    fn should_keep_restricted_ids_out_of_team_decisions() {
        let mut new = filing();
        new.visibility = Visibility::Team;
        new.linked_decisions = vec![DecisionId::local(3), DecisionId::service(4)];
        new.links = vec![NewLink::blocked_by(LinkTarget::Decision {
            decision: DecisionId::local(5),
        })];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["links[0].target.decision", "linkedDecisions[0]"]
        );
        // A restricted decision may name both kinds.
        new.visibility = Visibility::Restricted;
        assert_eq!(validate_filing(&new), Vec::new());
    }

    #[test]
    fn should_refuse_a_decision_linked_to_itself_or_listed_twice() {
        let mut record = decision(1);
        record.linked_decisions = vec![
            DecisionId::service(1),
            DecisionId::service(2),
            DecisionId::service(2),
        ];
        assert_eq!(
            fields(&validate_decision(&record)),
            vec!["linkedDecisions[0]", "linkedDecisions[2]"]
        );
    }

    #[test]
    fn should_tie_the_id_to_the_visibility() {
        let mut record = decision(1);
        assert_eq!(validate_decision(&record), Vec::new());
        record.visibility = Visibility::Restricted;
        assert_eq!(fields(&validate_decision(&record)), vec!["visibility"]);
        record.id = DecisionId::local(1);
        assert_eq!(validate_decision(&record), Vec::new());
        record.visibility = Visibility::Team;
        assert_eq!(fields(&validate_decision(&record)), vec!["visibility"]);
    }

    #[test]
    fn should_refuse_number_zero() {
        let mut new = filing();
        new.links = vec![NewLink::blocks(LinkTarget::pull_request(
            repo("dashpay/platform"),
            0,
        ))];
        new.read_at = vec![ReadAt::PullRequest {
            repo: repo("dashpay/platform"),
            number: 0,
            head: crate::testing::sha('a'),
        }];
        assert_eq!(
            fields(&validate_filing(&new)),
            vec!["links[0].target.number", "readAt[0].number"]
        );
    }

    #[test]
    fn should_need_a_grading_before_the_decider_sees_it() {
        let record = decision(1);
        assert_eq!(fields(&ready_for_decider(&record)), vec!["grading"]);
        assert_eq!(ready_for_decider(&graded(record)), Vec::new());
    }

    #[test]
    fn should_need_a_pro_and_a_con_for_every_option() {
        let mut record = graded(decision(1));
        record.options[0].pros.clear();
        record.options[1].cons.clear();
        // The grading's own pros and cons still cover them.
        assert_eq!(ready_for_decider(&record), Vec::new());

        if let Some(grading) = &mut record.grading {
            grading.report.grades[0].pros.clear();
            grading.report.grades[1].cons.clear();
        }
        assert_eq!(
            fields(&ready_for_decider(&record)),
            vec!["options[0].pros", "options[1].cons"]
        );
    }

    #[test]
    fn should_need_a_new_grading_after_an_option_is_added() {
        let mut record = graded(decision(1));
        record.options.push(option("C"));
        let problems = ready_for_decider(&record);
        assert_eq!(fields(&problems), vec!["grading"]);
        assert!(problems[0].message.contains("Option C"));
    }

    #[test]
    fn should_need_a_new_grading_after_what_it_read_has_moved() {
        let mut record = graded(decision(1));
        record.read_at = vec![ReadAt::Commit {
            repo: repo("dashpay/platform"),
            commit: crate::testing::sha('c'),
        }];
        let problems = ready_for_decider(&record);
        assert_eq!(fields(&problems), vec!["grading"]);
        assert_eq!(
            problems[0].message,
            "The decision now names other commits than the ones the grading read. The decision has to be graded again."
        );
    }

    #[test]
    fn should_check_an_answer_against_the_options() {
        let record = decision(1);
        assert_eq!(
            answer_problems(&record, &Answer::option(option_id("A")), Some("Go.")),
            Vec::new()
        );
        assert_eq!(
            fields(&answer_problems(
                &record,
                &Answer::option(option_id("Z")),
                None
            )),
            vec!["answer.option"]
        );
        let empty = Answer::Other {
            text: "  ".to_owned(),
        };
        let long_note = "n".repeat(MAX_NOTE_CHARS + 1);
        assert_eq!(
            fields(&answer_problems(&record, &empty, Some(&long_note))),
            vec!["answer.text", "note"]
        );
    }

    #[test]
    fn should_print_a_problem_as_field_and_sentence() {
        let problems = [
            Problem::new("question", "The question is empty."),
            Problem::new("decider", "There is no decider."),
        ];
        assert_eq!(
            Problem::join(&problems),
            "question: The question is empty. decider: There is no decider."
        );
    }
}
