//! History: one event per change to a decision. Events are only ever
//! added, never edited or removed. The history on a card and the team log
//! are both read from them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::action::{Action, ActionPlan};
use crate::decision::{Actor, ClosedByAgent, Decision, Visibility};
use crate::grading::Grading;
use crate::ids::{DecisionId, EventId, Login, OptionId};
use crate::limits::MAX_EVENT_SUMMARY_CHARS;
use crate::outcome::{Answer, Outcome};
use crate::status::{DeferUntil, Status};
use crate::together::TogetherStep;

/// One change to a decision: who did what, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Its id, given by the store. Later events have later ids.
    pub id: EventId,
    /// The decision that changed.
    pub decision: DecisionId,
    /// Who did it, and the thread that acted for them when one did.
    pub who: Actor,
    /// When.
    pub at: DateTime<Utc>,
    /// What kind of change it was.
    pub kind: EventKind,
    /// One short plain sentence for a history line, such as "Chose option
    /// B, "Use a plain server".".
    pub summary: String,
    /// More about the change, for whoever wants it. Its shape depends on
    /// the kind and is not a contract.
    pub detail: Option<serde_json::Value>,
}

/// The history line of a cancelled grading, before the reason.
const GRADING_CANCELLED: &str = "Cancelled the grading that was asked for.";

/// The kinds of change a history holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    /// The decision was filed.
    Filed,
    /// Its question, decider or another field was edited.
    Updated,
    /// An option was added, edited or removed.
    OptionsChanged,
    /// A link was added or removed.
    LinksChanged,
    /// A grading was asked for.
    GradingRequested,
    /// A grading arrived.
    Graded,
    /// The status moved without one of the more telling kinds below.
    StatusChanged,
    /// The decider answered.
    Decided,
    /// The decider confirmed what the answer runs.
    PlanConfirmed,
    /// An action ran.
    ActionDone,
    /// An action was tried and failed.
    ActionFailed,
    /// It was put aside.
    Deferred,
    /// It came back from being put aside.
    Resumed,
    /// It was withdrawn.
    Withdrawn,
    /// Another decision took its place.
    Replaced,
    /// It was marked "not a decision".
    NotADecision,
    /// A linked pull request was seen in a new state.
    PullRequestObserved,
    /// Someone commented. The comment is the event's `detail.text`.
    Commented,
}

/// What a comment is. Most are notes. The other two are the two halves of
/// asking the grader: the decider's question, and the grader's reply to it.
/// Neither is an answer to the decision, which only its decider gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommentKind {
    /// A comment for whoever reads the history.
    #[default]
    Note,
    /// A question a person put to the thread that graded the decision.
    Question,
    /// The grading thread's reply to such a question.
    Reply,
}

impl CommentKind {
    /// True for a plain comment. Used to leave the field out of JSON.
    pub fn is_note(&self) -> bool {
        *self == CommentKind::Note
    }
}

impl Event {
    /// An event with the given summary and no detail. The summary is cut
    /// to its size limit.
    pub fn new(
        id: EventId,
        decision: DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        kind: EventKind,
        summary: impl Into<String>,
    ) -> Self {
        let summary: String = summary.into();
        Self {
            id,
            decision,
            who,
            at,
            kind,
            summary: summary.chars().take(MAX_EVENT_SUMMARY_CHARS).collect(),
            detail: None,
        }
    }

    /// The grading that waited for a computer was cancelled. There is no
    /// kind of its own for it, so that a client from before this could be
    /// cancelled still reads the history: it is a `statusChanged` event
    /// whose `detail.gradingCancelled` is true, which is a contract (see
    /// [`Event::is_grading_cancelled`]). `why` is added to the summary and
    /// kept as `detail.reason`.
    pub fn grading_cancelled(
        id: EventId,
        decision: DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        why: Option<&str>,
    ) -> Self {
        let why = why.map(str::trim).filter(|why| !why.is_empty());
        let summary = match why {
            Some(why) => format!("{GRADING_CANCELLED} {why}"),
            None => GRADING_CANCELLED.to_owned(),
        };
        let mut detail = serde_json::json!({ "gradingCancelled": true });
        if let Some(why) = why {
            detail["reason"] = serde_json::Value::String(why.to_owned());
        }
        Self::new(id, decision, who, at, EventKind::StatusChanged, summary).with_detail(detail)
    }

    /// The decision's type changed: who can read it is different from now on.
    pub fn type_changed(
        id: EventId,
        decision: DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        to: Visibility,
    ) -> Self {
        let summary = match to {
            Visibility::Team => "Shown to the whole team. Before, it was restricted.",
            Visibility::Restricted => {
                "Made restricted. Only DCG team members, its decider, whoever filed it and any colleague involved can read it now."
            }
            Visibility::Local => "Kept on one computer only.",
        };
        Self::new(
            id,
            decision,
            who,
            at,
            EventKind::Updated,
            summary.to_owned(),
        )
        .with_detail(serde_json::json!({ "visibility": to }))
    }

    /// True for the event [`Event::grading_cancelled`] makes: after it, no
    /// grading that was asked for is waiting.
    pub fn is_grading_cancelled(&self) -> bool {
        self.detail
            .as_ref()
            .and_then(|detail| detail.get("gradingCancelled"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    /// The same event with detail attached.
    pub fn with_detail(mut self, detail: serde_json::Value) -> Self {
        self.detail = Some(detail);
        self
    }

    /// A comment on a decision. The whole comment is kept as
    /// `detail.text`, which is a contract for this kind; the summary is
    /// the comment itself, cut to the size of a history line (with "..."
    /// at the end when it was cut). A question to the grader and a reply
    /// to one also carry `detail.kind` (`question` or `reply`), which is a
    /// contract too; a plain comment has no `detail.kind`.
    pub fn commented(
        id: EventId,
        decision: &DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        text: &str,
        kind: CommentKind,
    ) -> Self {
        let text = text.trim();
        let summary: String = if crate::limits::chars(text) > MAX_EVENT_SUMMARY_CHARS {
            let cut: String = text.chars().take(MAX_EVENT_SUMMARY_CHARS - 3).collect();
            format!("{}...", cut.trim_end())
        } else {
            text.to_owned()
        };
        let detail = match kind {
            CommentKind::Note => serde_json::json!({ "text": text }),
            CommentKind::Question | CommentKind::Reply => {
                serde_json::json!({ "text": text, "kind": kind })
            }
        };
        Self::new(id, decision.clone(), who, at, EventKind::Commented, summary).with_detail(detail)
    }

    /// "Filed the decision." The actor and time are the decision's own. One
    /// an agent moved here from its decider's computer says that instead,
    /// and on which device; the mark is `detail.movedByAgent` too.
    pub fn filed(id: EventId, decision: &Decision) -> Self {
        let decider = &decision.decider;
        let summary = match &decision.moved_by_agent {
            None => format!("Filed the decision for {decider} to answer."),
            Some(agent) => format!(
                "Moved the decision here from {}, through an agent{}, for {decider} to answer.",
                agent.from,
                agent.suffix()
            ),
        };
        let filed = Self::new(
            id,
            decision.id.clone(),
            decision.filed_by.clone(),
            decision.created_at,
            EventKind::Filed,
            summary,
        );
        match &decision.moved_by_agent {
            None => filed,
            Some(agent) => filed.with_detail(serde_json::json!({ "movedByAgent": agent })),
        }
    }

    /// An edit of the named fields, such as "Changed the question and the
    /// due date."
    pub fn updated(
        id: EventId,
        decision: &DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        fields: &[&str],
    ) -> Self {
        let summary = match fields.split_last() {
            None => "Edited the decision.".to_owned(),
            Some((only, [])) => format!("Changed {only}."),
            Some((last, rest)) => format!("Changed {} and {last}.", rest.join(", ")),
        };
        Self::new(id, decision.clone(), who, at, EventKind::Updated, summary)
    }

    /// A change to the options: `what` is "Added", "Edited" or "Removed".
    pub fn options_changed(
        id: EventId,
        decision: &DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        what: &str,
        option: &OptionId,
    ) -> Self {
        Self::new(
            id,
            decision.clone(),
            who,
            at,
            EventKind::OptionsChanged,
            format!("{what} option {option}."),
        )
    }

    /// A grading arrived: which model graded, how hard, on whose computer,
    /// and what it picked.
    pub fn graded(id: EventId, decision: &DecisionId, who: Actor, grading: &Grading) -> Self {
        let letter = grading
            .report
            .pick_letter()
            .map_or_else(String::new, |letter| format!(" (grade {letter})"));
        let on = grading
            .graded_by
            .as_ref()
            .and_then(|by| by.computer.as_deref())
            .map_or_else(String::new, |computer| format!(", on {computer}"));
        Self::new(
            id,
            decision.clone(),
            who,
            grading.graded_at,
            EventKind::Graded,
            format!(
                "Graded by {} at {} effort{on}. It would choose option {}{letter}.",
                grading.model,
                grading.effort.as_str(),
                grading.report.pick.option
            ),
        )
    }

    /// The decider answered. The actor and time are the outcome's own. An
    /// answer that went with the grading says so in the summary, and has
    /// `detail.trustedGrading: true`.
    ///
    /// For an answer an agent recorded for the decider
    /// ([`Decision::record_outcome_by_agent`]) the line says so, as in
    /// "Answered: option B, "Use a plain server", recorded by an agent on
    /// decide on Sam's Mac." The actor is the person with the agent's
    /// thread, and the device, the thread and the person's own words are
    /// `detail.recordedByAgent`.
    pub fn decided(id: EventId, decision: &Decision, outcome: &Outcome) -> Self {
        let answer = outcome.describe(decision);
        let Some(agent) = &outcome.recorded_by_agent else {
            let summary = match decision.together {
                None => format!("Answered: {answer}."),
                Some(_) => format!(
                    "Made the final decision: {}. Decided by {}.",
                    outcome.answer.describe(decision),
                    decision.answered_by()
                ),
            };
            return Self::new(
                id,
                decision.id.clone(),
                Actor::person(outcome.decided_by.clone()),
                outcome.decided_at,
                EventKind::Decided,
                summary,
            )
            .with_detail(if outcome.trusted_grading {
                serde_json::json!({ "note": outcome.note, "trustedGrading": true })
            } else {
                serde_json::json!({ "note": outcome.note })
            });
        };
        let mut detail = serde_json::json!({
            "note": outcome.note,
            "recordedByAgent": {
                "computer": agent.computer,
                "thread": agent.thread,
                "personSaid": agent.person_said,
            },
        });
        if outcome.trusted_grading
            && let Some(object) = detail.as_object_mut()
        {
            object.insert("trustedGrading".to_owned(), serde_json::json!(true));
        }
        Self::new(
            id,
            decision.id.clone(),
            Actor {
                login: outcome.decided_by.clone(),
                thread: agent.thread.clone(),
            },
            outcome.decided_at,
            EventKind::Decided,
            format!(
                "Answered: {answer}, recorded by an agent{}.",
                agent.suffix()
            ),
        )
        .with_detail(detail)
    }

    /// One step of deciding with colleagues, other than the final decision.
    /// It has no kind of its own, so that a client from before it still
    /// reads the history: it is an `updated` event whose `detail.together`
    /// is the step, which is a contract.
    pub fn together(id: EventId, decision: &Decision, who: Actor, step: &TogetherStep) -> Self {
        let because = |note: &Option<String>| match note.as_deref().map(str::trim) {
            Some(note) if !note.is_empty() => format!(" {note}"),
            _ => String::new(),
        };
        let summary = match step {
            TogetherStep::Involve { login } => format!("Involved {login} in the decision."),
            TogetherStep::Remove { login } => format!("Took {login} out of the decision."),
            TogetherStep::Choose { answer, note } => {
                format!("Chose {}.{}", answer.describe(decision), because(note))
            }
            TogetherStep::AskOverride { option, reason } => format!(
                "Asked for an override, to make {} final. {}",
                Answer::option(option.clone()).describe(decision),
                reason.trim()
            ),
            TogetherStep::AnswerOverride { agrees, note } => format!(
                "{} the override.{}",
                if *agrees { "Agreed to" } else { "Refused" },
                because(note)
            ),
            TogetherStep::MakeFinal { .. } => "Made the final decision.".to_owned(),
        };
        Self::new(
            id,
            decision.id.clone(),
            who,
            decision.updated_at,
            EventKind::Updated,
            summary,
        )
        .with_detail(serde_json::json!({ "together": step }))
    }

    /// An override that was asked for was dropped, with the agreements it
    /// had, because of an edit by `who`.
    pub fn override_dropped(id: EventId, decision: &Decision, who: Actor) -> Self {
        Self::new(
            id,
            decision.id.clone(),
            who,
            decision.updated_at,
            EventKind::Updated,
            "The override that was asked for no longer holds, because what it rested on changed. It was dropped, with what people said to it.".to_owned(),
        )
        .with_detail(serde_json::json!({ "overrideDropped": true }))
    }

    /// The decider confirmed what the answer runs, or a colleague did who
    /// decides together with them.
    pub fn plan_confirmed(
        id: EventId,
        decision: &DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        plan: &ActionPlan,
    ) -> Self {
        let count = plan.actions.len();
        let summary = match count {
            0 => "Confirmed the answer. Nothing runs.".to_owned(),
            1 => "Confirmed the answer. 1 action runs.".to_owned(),
            _ => format!("Confirmed the answer. {count} actions run."),
        };
        Self::new(
            id,
            decision.clone(),
            who,
            at,
            EventKind::PlanConfirmed,
            summary,
        )
    }

    /// An action ran or failed, read from the action's state. `None` for
    /// an action that has done neither.
    pub fn action_finished(id: EventId, action: &Action, who: Actor) -> Option<Self> {
        use crate::action::ActionState;
        let (kind, at, summary) = match &action.state {
            ActionState::Done { at, .. } => (
                EventKind::ActionDone,
                *at,
                format!("Done: {}.", action.kind.label()),
            ),
            ActionState::Failed { at, error } => (
                EventKind::ActionFailed,
                *at,
                format!("Could not {}: {error}", action.kind.label()),
            ),
            _ => return None,
        };
        Some(Self::new(
            id,
            action.decision.clone(),
            who,
            at,
            kind,
            summary,
        ))
    }

    /// A move from one status to another, with the kind and words that
    /// fit the status reached.
    pub fn status_changed(
        id: EventId,
        decision: &DecisionId,
        who: Actor,
        at: DateTime<Utc>,
        from: &Status,
        to: &Status,
    ) -> Self {
        let (kind, summary) = match to {
            Status::Deferred { until, .. } => (
                EventKind::Deferred,
                match until {
                    DeferUntil::Date { at } => {
                        format!("Deferred until {}.", at.format("%Y-%m-%d"))
                    }
                    DeferUntil::Event { name } => format!("Deferred until {}.", name.trim()),
                },
            ),
            Status::Withdrawn => (EventKind::Withdrawn, "Withdrew the decision.".to_owned()),
            Status::Replaced { by } => (EventKind::Replaced, format!("Replaced by {by}.")),
            Status::NotADecision => (
                EventKind::NotADecision,
                "Marked as not a decision.".to_owned(),
            ),
            Status::Grading if matches!(from, Status::Draft) => {
                (EventKind::GradingRequested, "Sent for grading.".to_owned())
            }
            Status::Grading => (
                EventKind::GradingRequested,
                "Sent to be graded again.".to_owned(),
            ),
            _ if matches!(from, Status::Deferred { .. }) => (
                EventKind::Resumed,
                format!("Brought back. It is now \"{}\".", to.kind()),
            ),
            _ => (
                EventKind::StatusChanged,
                format!("Moved from \"{}\" to \"{}\".", from.kind(), to.kind()),
            ),
        };
        Self::new(id, decision.clone(), who, at, kind, summary)
    }

    /// An agent closed the decision in `decider`'s name
    /// ([`Decision::close_by_agent`]). The kind and the words are those of
    /// the same move by a person ([`Event::status_changed`]), and the line
    /// goes on to say that it was an agent, on which device, and why:
    /// "Withdrew the decision, through an agent on decide on Sam's Mac.
    /// Answered in the pull request." The actor is the person with the
    /// agent's thread. The whole reason is `detail.reason`, as for a
    /// person, and the device and thread are `detail.closedByAgent`.
    pub fn closed_by_agent(
        id: EventId,
        decision: &DecisionId,
        decider: &Login,
        at: DateTime<Utc>,
        from: &Status,
        to: &Status,
        agent: &ClosedByAgent,
    ) -> Self {
        let who = Actor {
            login: decider.clone(),
            thread: agent.thread.clone(),
        };
        let moved = Self::status_changed(id, decision, who, at, from, to);
        let summary = format!(
            "{}, through an agent{}. {}",
            moved.summary.trim_end_matches('.'),
            agent.suffix(),
            agent.reason.trim()
        );
        Self::new(moved.id, moved.decision, moved.who, at, moved.kind, summary).with_detail(
            serde_json::json!({
                "reason": agent.reason,
                "closedByAgent": { "computer": agent.computer, "thread": agent.thread },
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::action::{ActionKind, ActionResult, PlannedAction};
    use crate::claim::Claimant;
    use crate::ids::ActionId;
    use crate::outcome::Answer;
    use crate::status::ResumeStatus;
    use crate::testing::{at, decision, device, graded, login, option_id, thread};

    fn id(text: &str) -> EventId {
        EventId::parse(text).unwrap()
    }

    fn sam() -> Actor {
        Actor::person(login("sam"))
    }

    #[test]
    fn should_record_a_filing_with_the_decisions_own_actor_and_time() {
        let record = decision(4);
        let event = Event::filed(id("e1"), &record);
        assert_eq!(event.kind, EventKind::Filed);
        assert_eq!(event.who, record.filed_by);
        assert_eq!(event.at, record.created_at);
        assert_eq!(event.decision, record.id);
        assert_eq!(event.summary, "Filed the decision for sam to answer.");
        assert_eq!(event.detail, None);
    }

    #[test]
    fn should_name_the_fields_an_edit_changed() {
        let decision = DecisionId::service(1);
        let summary =
            |fields: &[&str]| Event::updated(id("e1"), &decision, sam(), at(0), fields).summary;
        assert_eq!(summary(&[]), "Edited the decision.");
        assert_eq!(summary(&["the question"]), "Changed the question.");
        assert_eq!(
            summary(&["the question", "the area", "the due date"]),
            "Changed the question, the area and the due date."
        );
    }

    #[test]
    fn should_record_an_answer_with_its_note_as_detail() {
        let record = decision(1);
        let outcome = Outcome {
            answer: Answer::option(option_id("B")),
            note: Some("Start small.".to_owned()),
            decided_by: login("sam"),
            decided_at: at(7),
            recorded_by_agent: None,
            trusted_grading: false,
        };
        let event = Event::decided(id("e2"), &record, &outcome);
        assert_eq!(event.kind, EventKind::Decided);
        assert_eq!(event.summary, "Answered: option B, \"Option B\".");
        assert_eq!(event.at, at(7));
        assert_eq!(event.who, sam());
        assert_eq!(
            event.detail,
            Some(serde_json::json!({ "note": "Start small." }))
        );
    }

    #[test]
    fn should_say_that_an_agent_recorded_an_answer_and_keep_the_persons_words() {
        let record = decision(1);
        let mut outcome = Outcome {
            answer: Answer::option(option_id("B")),
            note: None,
            decided_by: login("sam"),
            decided_at: at(7),
            recorded_by_agent: Some(crate::outcome::RecordedByAgent {
                computer: Some("decide on Sam's Mac".to_owned()),
                thread: Some(thread("thr_1")),
                person_said: "D and D".to_owned(),
            }),
            trusted_grading: false,
        };
        let event = Event::decided(id("e2"), &record, &outcome);
        assert_eq!(event.kind, EventKind::Decided);
        assert_eq!(
            event.summary,
            "Answered: option B, \"Option B\", recorded by an agent on decide on Sam's Mac."
        );
        assert_eq!(event.who, Actor::thread(login("sam"), thread("thr_1")));
        assert_eq!(
            event.detail,
            Some(serde_json::json!({
                "note": null,
                "recordedByAgent": {
                    "computer": "decide on Sam's Mac",
                    "thread": "thr_1",
                    "personSaid": "D and D",
                },
            }))
        );
        // From a call that named no device.
        if let Some(agent) = outcome.recorded_by_agent.as_mut() {
            agent.computer = None;
        }
        assert_eq!(
            Event::decided(id("e2"), &record, &outcome).summary,
            "Answered: option B, \"Option B\", recorded by an agent."
        );
    }

    #[test]
    fn should_say_in_the_history_that_an_answer_trusted_the_grading() {
        let record = decision(1);
        let outcome = Outcome {
            answer: Answer::option(option_id("B")),
            note: None,
            decided_by: login("sam"),
            decided_at: at(7),
            recorded_by_agent: None,
            trusted_grading: true,
        };
        let event = Event::decided(id("e2"), &record, &outcome);
        assert_eq!(
            event.summary,
            "Answered: option B, \"Option B\" (not sure, trusting AI grading)."
        );
        assert_eq!(
            event.detail,
            Some(serde_json::json!({ "note": null, "trustedGrading": true }))
        );
    }

    #[test]
    fn should_record_a_grading_with_its_pick_and_letter() {
        let record = graded(decision(1));
        let grading = record.grading.as_ref().unwrap();
        let event = Event::graded(id("e3"), &record.id, sam(), grading);
        assert_eq!(event.kind, EventKind::Graded);
        assert_eq!(event.at, grading.graded_at);
        assert_eq!(
            event.summary,
            format!(
                "Graded by claude-fable-5-2 at high effort, on Ana's Mac. It would choose option B (grade {}).",
                grading.report.pick_letter().unwrap()
            )
        );
        // A grading kept before the computer was recorded, or handed in
        // without one, names none.
        let mut nowhere = grading.clone();
        nowhere.graded_by = None;
        let event = Event::graded(id("e3"), &record.id, sam(), &nowhere);
        assert!(
            event
                .summary
                .starts_with("Graded by claude-fable-5-2 at high effort. It would"),
            "{}",
            event.summary
        );
        // The line names the model and the effort that really ran.
        let mut light = grading.clone();
        light.model = "claude-opus-5-5".to_owned();
        light.effort = crate::grading::GradingEffort::Medium;
        let event = Event::graded(id("e3"), &record.id, sam(), &light);
        assert!(
            event
                .summary
                .starts_with("Graded by claude-opus-5-5 at medium effort,"),
            "{}",
            event.summary
        );
    }

    #[test]
    fn should_word_status_changes_by_where_they_lead() {
        let decision = DecisionId::service(1);
        let change = |from: Status, to: Status| {
            let event = Event::status_changed(id("e4"), &decision, sam(), at(0), &from, &to);
            (event.kind, event.summary)
        };
        assert_eq!(
            change(Status::Draft, Status::Grading),
            (EventKind::GradingRequested, "Sent for grading.".to_owned())
        );
        assert_eq!(
            change(Status::NeedsYou, Status::Grading),
            (
                EventKind::GradingRequested,
                "Sent to be graded again.".to_owned()
            )
        );
        assert_eq!(
            change(Status::Grading, Status::NeedsYou),
            (
                EventKind::StatusChanged,
                "Moved from \"Grading\" to \"Needs you\".".to_owned()
            )
        );
        let put_aside = Status::Deferred {
            until: DeferUntil::Date {
                at: crate::testing::at(0),
            },
            return_to: ResumeStatus::NeedsYou,
        };
        assert_eq!(
            change(Status::NeedsYou, put_aside.clone()),
            (EventKind::Deferred, "Deferred until 2026-12-16.".to_owned())
        );
        assert_eq!(
            change(
                Status::NeedsYou,
                Status::Deferred {
                    until: DeferUntil::Event {
                        name: "the 5.2 release".to_owned()
                    },
                    return_to: ResumeStatus::NeedsYou
                }
            ),
            (
                EventKind::Deferred,
                "Deferred until the 5.2 release.".to_owned()
            )
        );
        assert_eq!(
            change(put_aside, Status::NeedsYou),
            (
                EventKind::Resumed,
                "Brought back. It is now \"Needs you\".".to_owned()
            )
        );
        assert_eq!(
            change(Status::NeedsYou, Status::Withdrawn),
            (EventKind::Withdrawn, "Withdrew the decision.".to_owned())
        );
        assert_eq!(
            change(
                Status::Done,
                Status::Replaced {
                    by: DecisionId::service(9)
                }
            ),
            (EventKind::Replaced, "Replaced by D-9.".to_owned())
        );
        assert_eq!(
            change(Status::Draft, Status::NotADecision),
            (
                EventKind::NotADecision,
                "Marked as not a decision.".to_owned()
            )
        );
    }

    #[test]
    fn should_say_that_an_agent_closed_it_where_and_why() {
        let decision = DecisionId::service(1);
        let agent = ClosedByAgent {
            computer: Some("decide on Sam's Mac".to_owned()),
            thread: Some(thread("thr_1")),
            reason: "The release shipped without it.".to_owned(),
        };
        let close = |to: Status, agent: &ClosedByAgent| {
            Event::closed_by_agent(
                id("e4"),
                &decision,
                &login("sam"),
                at(3),
                &Status::NeedsYou,
                &to,
                agent,
            )
        };
        let withdrawn = close(Status::Withdrawn, &agent);
        assert_eq!(withdrawn.kind, EventKind::Withdrawn);
        assert_eq!(withdrawn.at, at(3));
        assert_eq!(withdrawn.who, Actor::thread(login("sam"), thread("thr_1")));
        assert_eq!(
            withdrawn.summary,
            "Withdrew the decision, through an agent on decide on Sam's Mac. The release shipped without it."
        );
        assert_eq!(
            withdrawn.detail,
            Some(serde_json::json!({
                "reason": "The release shipped without it.",
                "closedByAgent": { "computer": "decide on Sam's Mac", "thread": "thr_1" },
            }))
        );
        // Without a device's name or a thread it still says it was an agent.
        let nowhere = ClosedByAgent {
            computer: None,
            thread: None,
            ..agent.clone()
        };
        let marked = close(Status::NotADecision, &nowhere);
        assert_eq!(marked.kind, EventKind::NotADecision);
        assert_eq!(marked.who, sam());
        assert_eq!(
            marked.summary,
            "Marked as not a decision, through an agent. The release shipped without it."
        );
        let by = DecisionId::service(9);
        let replaced = close(Status::Replaced { by }, &agent);
        assert_eq!(replaced.kind, EventKind::Replaced);
        assert!(
            replaced
                .summary
                .starts_with("Replaced by D-9, through an agent on decide on Sam's Mac."),
            "{}",
            replaced.summary
        );
        // A long reason is cut in the line and whole in the detail.
        let long = ClosedByAgent {
            reason: "x".repeat(500),
            ..agent
        };
        let cut = close(Status::Withdrawn, &long);
        assert_eq!(cut.summary.chars().count(), MAX_EVENT_SUMMARY_CHARS);
        assert_eq!(cut.detail.unwrap()["reason"], long.reason);
    }

    #[test]
    fn should_record_an_action_only_once_it_ran_or_failed() {
        let mut action = PlannedAction {
            kind: ActionKind::MessageThread {
                thread: thread("t1"),
                text: "Hello.".to_owned(),
            },
            run_by: login("ana"),
        }
        .into_action(
            ActionId::parse("a1").unwrap(),
            DecisionId::service(1),
            at(0),
        );
        assert_eq!(Event::action_finished(id("e5"), &action, sam()), None);

        let mac = device("mac");
        let by = Claimant {
            device: &mac,
            computer: "Mac",
            lease: chrono::TimeDelta::minutes(10),
        };
        action.confirm(at(0)).unwrap();
        action.claim(&by, at(1)).unwrap();
        action.fail(&mac, "T3 Code did not answer.", at(2)).unwrap();
        let failed = Event::action_finished(id("e5"), &action, sam()).unwrap();
        assert_eq!(failed.kind, EventKind::ActionFailed);
        assert_eq!(
            failed.summary,
            "Could not message a thread: T3 Code did not answer."
        );
        assert_eq!(failed.at, at(2));

        action.claim(&by, at(3)).unwrap();
        action.complete(&mac, ActionResult::Sent, at(4)).unwrap();
        let done = Event::action_finished(id("e6"), &action, sam()).unwrap();
        assert_eq!(done.kind, EventKind::ActionDone);
        assert_eq!(done.summary, "Done: message a thread.");
        assert_eq!(done.at, at(4));
    }

    #[test]
    fn should_count_the_actions_a_confirmation_lets_run() {
        let decision = DecisionId::service(1);
        let plan = |count: usize| ActionPlan {
            actions: (0..count)
                .map(|n| PlannedAction {
                    kind: ActionKind::MessageThread {
                        thread: thread(&format!("t{n}")),
                        text: String::new(),
                    },
                    run_by: login("ana"),
                })
                .collect(),
        };
        let summary = |count: usize| {
            Event::plan_confirmed(id("e7"), &decision, sam(), at(0), &plan(count)).summary
        };
        assert_eq!(summary(0), "Confirmed the answer. Nothing runs.");
        assert_eq!(summary(1), "Confirmed the answer. 1 action runs.");
        assert_eq!(summary(3), "Confirmed the answer. 3 actions run.");
    }

    #[test]
    fn should_mark_a_cancelled_grading_in_a_kind_every_client_reads() {
        let plain = Event::grading_cancelled(id("e1"), DecisionId::service(1), sam(), at(4), None);
        // No kind of its own: a client from before this reads the history.
        assert_eq!(plain.kind, EventKind::StatusChanged);
        assert_eq!(plain.summary, "Cancelled the grading that was asked for.");
        assert_eq!(
            plain.detail,
            Some(serde_json::json!({ "gradingCancelled": true }))
        );
        assert!(plain.is_grading_cancelled());
        // The reason is trimmed, added to the line and kept; an empty one
        // is none.
        let why = Event::grading_cancelled(
            id("e2"),
            DecisionId::service(1),
            sam(),
            at(5),
            Some("  Filed twice.  "),
        );
        assert_eq!(
            why.summary,
            "Cancelled the grading that was asked for. Filed twice."
        );
        assert_eq!(
            why.detail,
            Some(serde_json::json!({ "gradingCancelled": true, "reason": "Filed twice." }))
        );
        let blank =
            Event::grading_cancelled(id("e3"), DecisionId::service(1), sam(), at(6), Some("  "));
        assert_eq!(blank.summary, plain.summary);
        // Any other event is not one, whatever its detail holds.
        let other = Event::new(
            id("e4"),
            DecisionId::service(1),
            sam(),
            at(7),
            EventKind::StatusChanged,
            "Put aside.",
        );
        assert!(!other.is_grading_cancelled());
        assert!(
            !other
                .with_detail(serde_json::json!({ "gradingCancelled": "yes" }))
                .is_grading_cancelled()
        );
    }

    #[test]
    fn should_keep_a_whole_comment_as_detail_and_cut_only_its_summary() {
        let short = Event::commented(
            id("e1"),
            &DecisionId::service(1),
            Actor::person(login("ana")),
            at(4),
            "  I would wait for the release.  ",
            CommentKind::Note,
        );
        assert_eq!(short.kind, EventKind::Commented);
        assert_eq!(short.summary, "I would wait for the release.");
        assert_eq!(
            short.detail,
            Some(serde_json::json!({ "text": "I would wait for the release." }))
        );
        assert_eq!(
            serde_json::to_value(short.kind).unwrap(),
            serde_json::json!("commented")
        );

        let long_text = "word ".repeat(200);
        let long = Event::commented(
            id("e2"),
            &DecisionId::service(1),
            Actor::person(login("ana")),
            at(5),
            &long_text,
            CommentKind::Note,
        );
        assert_eq!(long.summary.chars().count(), MAX_EVENT_SUMMARY_CHARS);
        assert!(long.summary.starts_with("word word "));
        assert!(long.summary.ends_with("..."));
        assert_eq!(
            long.detail.unwrap()["text"].as_str().unwrap(),
            long_text.trim()
        );
    }

    #[test]
    fn should_mark_a_question_and_a_reply_in_the_detail_and_leave_a_note_unmarked() {
        let comment = |kind| {
            Event::commented(
                id("e1"),
                &DecisionId::service(1),
                Actor::person(login("ana")),
                at(4),
                "How many callers are there?",
                kind,
            )
            .detail
            .unwrap()
        };
        assert_eq!(
            comment(CommentKind::Question),
            serde_json::json!({ "text": "How many callers are there?", "kind": "question" })
        );
        assert_eq!(comment(CommentKind::Reply)["kind"], "reply");
        assert!(comment(CommentKind::Note).get("kind").is_none());
    }

    #[test]
    fn should_cut_a_long_summary() {
        let event = Event::new(
            id("e8"),
            DecisionId::service(1),
            sam(),
            at(0),
            EventKind::Updated,
            "x".repeat(MAX_EVENT_SUMMARY_CHARS + 10),
        );
        assert_eq!(event.summary.chars().count(), MAX_EVENT_SUMMARY_CHARS);
    }

    #[test]
    fn should_write_events_in_camel_case() {
        let event = Event::options_changed(
            id("e9"),
            &DecisionId::service(1),
            Actor::thread(login("ana"), thread("t1")),
            at(0),
            "Added",
            &option_id("C"),
        );
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["kind"], "optionsChanged");
        assert_eq!(json["summary"], "Added option C.");
        assert_eq!(json["who"]["thread"], "t1");
        assert_eq!(json["detail"], serde_json::Value::Null);
        assert_eq!(serde_json::from_value::<Event>(json).unwrap(), event);
    }
}
