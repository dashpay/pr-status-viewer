//! Actions: what runs because a decision was answered. The plan is worked
//! out here so that the preview a person confirms, on any screen, is the
//! list that is then created; and the wording of every message is here so
//! that every sender says the same thing.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::claim::{Claim, ClaimError, Claimant, Slot, Taking, check_claim, check_holder};
use crate::decision::Decision;
use crate::ids::{ActionId, CardId, DecisionId, DeviceId, LinkId, Login, Repo, ThreadId};
use crate::importance::Register;
use crate::limits::MAX_FAILURE_CHARS;
use crate::link::{Direction, Effect, LinkTarget, WorkBrief};
use crate::outcome::Answer;

/// One thing to run because a decision was answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    /// Its id, given by the store.
    pub id: ActionId,
    /// The decision whose answer it follows from.
    pub decision: DecisionId,
    /// What to do.
    pub kind: ActionKind,
    /// Whose computer runs it: only a device of this person may claim it.
    pub run_by: Login,
    /// Where it stands.
    pub state: ActionState,
    /// How many times a computer has taken it. Renewing a lease does not
    /// count.
    pub attempts: u32,
    /// When it was planned.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What an action does. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ActionKind {
    /// Send a message to a T3 Code thread that was waiting.
    MessageThread {
        /// The thread.
        thread: ThreadId,
        /// The message, worded by [`thread_message`].
        text: String,
    },
    /// Answer a T3 Code question card.
    AnswerCard {
        /// The thread that asked.
        thread: ThreadId,
        /// The card.
        card: CardId,
        /// The answer to give it.
        answer: String,
    },
    /// Start prepared work as a new T3 Code thread.
    StartThread {
        /// The link that holds the brief, so the started thread can be
        /// noted on it.
        link: LinkId,
        /// What to start.
        brief: WorkBrief,
    },
    /// Comment on an issue or a pull request, as the decider. Never made
    /// for a local decision.
    Comment {
        /// The repository.
        repo: Repo,
        /// The issue or pull request number.
        number: u64,
        /// The comment, worded by [`comment_body`].
        body: String,
    },
    /// Release another decision that was waiting on this one: it no longer
    /// waits on it, and its history says so.
    ReleaseDecision {
        /// The decision to release.
        target: DecisionId,
    },
}

impl ActionKind {
    /// A few words for this kind of action, such as "message a thread".
    pub fn label(&self) -> &'static str {
        match self {
            ActionKind::MessageThread { .. } => "message a thread",
            ActionKind::AnswerCard { .. } => "answer a question card",
            ActionKind::StartThread { .. } => "start a new thread",
            ActionKind::Comment { .. } => "post a comment",
            ActionKind::ReleaseDecision { .. } => "release a decision",
        }
    }
}

/// Where an action stands. In JSON it is an object tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ActionState {
    /// Planned by the answer, but the person has not confirmed the plan.
    /// No computer may take it.
    AwaitingConfirmation,
    /// Confirmed and free for a computer to take.
    Planned,
    /// A computer has taken it and is running it.
    Claimed {
        /// That computer's hold.
        claim: Claim,
    },
    /// It ran.
    Done {
        /// What came of it.
        result: ActionResult,
        /// When the computer reported it.
        at: DateTime<Utc>,
    },
    /// It was tried and did not work. A computer may take it again.
    Failed {
        /// What went wrong, as the computer reported it.
        error: String,
        /// When the computer reported it.
        at: DateTime<Utc>,
    },
}

/// What came of an action that ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ActionResult {
    /// The message was sent.
    Sent,
    /// The card was answered.
    Answered,
    /// The thread was started.
    ThreadStarted {
        /// The new thread.
        thread: ThreadId,
    },
    /// The comment was posted.
    Commented {
        /// Where it is, when GitHub said.
        url: Option<String>,
    },
    /// The other decision was released.
    Released,
}

/// Why an action could not be completed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActionError {
    /// The claim rules refused it.
    #[error(transparent)]
    Claim(#[from] ClaimError),
    /// The result reported is not the kind this action produces.
    #[error("the result does not fit an action that is to {action}")]
    WrongResult {
        /// What the action does.
        action: &'static str,
    },
}

impl Action {
    fn slot(&self) -> Slot<'_> {
        match &self.state {
            ActionState::AwaitingConfirmation => Slot::Unconfirmed,
            ActionState::Planned | ActionState::Failed { .. } => Slot::Free,
            ActionState::Claimed { claim } => Slot::Held(claim),
            ActionState::Done { .. } => Slot::Finished,
        }
    }

    /// True once the action has run. It never runs again.
    pub fn is_done(&self) -> bool {
        matches!(self.state, ActionState::Done { .. })
    }

    /// The person's "confirm once": the action becomes free to take.
    pub fn confirm(&mut self, now: DateTime<Utc>) -> Result<(), ClaimError> {
        if self.state != ActionState::AwaitingConfirmation {
            return Err(ClaimError::AlreadyConfirmed);
        }
        self.state = ActionState::Planned;
        self.updated_at = now;
        Ok(())
    }

    /// The same by a colleague who decides together with the decider. What
    /// runs is what the plan says, on the computers it says, except that a
    /// comment is posted by whoever confirmed it and in their name: nobody
    /// speaks on GitHub as the decider but the decider.
    pub fn confirm_as(&mut self, who: &Login, now: DateTime<Utc>) -> Result<(), ClaimError> {
        self.confirm(now)?;
        if matches!(self.kind, ActionKind::Comment { .. }) {
            self.run_by = who.clone();
        }
        Ok(())
    }

    /// Whether `device` could take the action at `now`: when it is planned,
    /// when it failed (a retry), when the lease of whoever holds it has run
    /// out, or when `device` itself holds it (a renewal). Never while it
    /// awaits confirmation, and never once it is done.
    pub fn can_claim(&self, device: &DeviceId, now: DateTime<Utc>) -> bool {
        check_claim(&self.slot(), device, now).is_ok()
    }

    /// Takes the action for a computer, or renews that computer's lease. A
    /// new taking counts as an attempt; a renewal does not.
    pub fn claim(&mut self, by: &Claimant<'_>, now: DateTime<Utc>) -> Result<(), ClaimError> {
        let taking = check_claim(&self.slot(), by.device, now)?;
        if taking == Taking::Fresh {
            self.attempts = self.attempts.saturating_add(1);
        }
        self.state = ActionState::Claimed {
            claim: by.claim(now),
        };
        self.updated_at = now;
        Ok(())
    }

    /// Records that the action ran. Only the computer that holds it may say
    /// so, and the result must be the kind the action produces.
    pub fn complete(
        &mut self,
        device: &DeviceId,
        result: ActionResult,
        now: DateTime<Utc>,
    ) -> Result<(), ActionError> {
        check_holder(&self.slot(), device)?;
        let fits = matches!(
            (&self.kind, &result),
            (ActionKind::MessageThread { .. }, ActionResult::Sent)
                | (ActionKind::AnswerCard { .. }, ActionResult::Answered)
                | (
                    ActionKind::StartThread { .. },
                    ActionResult::ThreadStarted { .. }
                )
                | (ActionKind::Comment { .. }, ActionResult::Commented { .. })
                | (ActionKind::ReleaseDecision { .. }, ActionResult::Released)
        );
        if !fits {
            return Err(ActionError::WrongResult {
                action: self.kind.label(),
            });
        }
        self.state = ActionState::Done { result, at: now };
        self.updated_at = now;
        Ok(())
    }

    /// Records that the action was tried and did not work. Only the
    /// computer that holds it may say so. It can then be taken again.
    pub fn fail(
        &mut self,
        device: &DeviceId,
        error: &str,
        now: DateTime<Utc>,
    ) -> Result<(), ClaimError> {
        check_holder(&self.slot(), device)?;
        self.state = ActionState::Failed {
            error: error.chars().take(MAX_FAILURE_CHARS).collect(),
            at: now,
        };
        self.updated_at = now;
        Ok(())
    }
}

/// An action that an answer would create, before a store gives it an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedAction {
    /// What to do.
    pub kind: ActionKind,
    /// Whose computer runs it.
    pub run_by: Login,
}

impl PlannedAction {
    /// The stored action: awaiting the person's confirmation, never tried.
    pub fn into_action(self, id: ActionId, decision: DecisionId, now: DateTime<Utc>) -> Action {
        Action {
            id,
            decision,
            kind: self.kind,
            run_by: self.run_by,
            state: ActionState::AwaitingConfirmation,
            attempts: 0,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Everything one answer would run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionPlan {
    /// The actions, in the order of the decision's links, releases last.
    pub actions: Vec<PlannedAction>,
}

/// How many actions of each kind a plan holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCounts {
    /// Threads that get a message.
    pub messages: u32,
    /// Question cards that get answered.
    pub answers: u32,
    /// New threads that get started.
    pub starts: u32,
    /// Comments that get posted.
    pub comments: u32,
    /// Decisions that get released.
    pub releases: u32,
}

impl ActionPlan {
    /// How many actions of each kind there are.
    pub fn counts(&self) -> PlanCounts {
        let mut counts = PlanCounts::default();
        for action in &self.actions {
            match action.kind {
                ActionKind::MessageThread { .. } => counts.messages += 1,
                ActionKind::AnswerCard { .. } => counts.answers += 1,
                ActionKind::StartThread { .. } => counts.starts += 1,
                ActionKind::Comment { .. } => counts.comments += 1,
                ActionKind::ReleaseDecision { .. } => counts.releases += 1,
            }
        }
        counts
    }

    /// The one line shown before the person confirms, such as "Choosing B
    /// messages 1 thread and starts 2 new threads." An answer in the
    /// person's own words reads "Your answer ...", and a plan with nothing
    /// in it reads "... runs nothing."
    pub fn summary(&self, answer: &Answer) -> String {
        let lead = match answer {
            Answer::Option { option } => format!("Choosing {option}"),
            Answer::Other { .. } => "Your answer".to_owned(),
        };
        let counts = self.counts();
        let parts: Vec<String> = [
            (counts.messages, "messages", "thread", "threads"),
            (counts.answers, "answers", "question card", "question cards"),
            (counts.starts, "starts", "new thread", "new threads"),
            (counts.comments, "posts", "comment", "comments"),
            (counts.releases, "releases", "decision", "decisions"),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, verb, one, many)| {
            format!("{verb} {count} {}", if count == 1 { one } else { many })
        })
        .collect();
        match parts.split_last() {
            None => format!("{lead} runs nothing."),
            Some((only, [])) => format!("{lead} {only}."),
            Some((last, rest)) => format!("{lead} {} and {last}.", rest.join(", ")),
        }
    }
}

/// Works out what answering `decision` with `answer` would run.
///
/// Only links that say the decision blocks something lead to an action. A
/// waiting thread is messaged and a question card is answered, unless the
/// link says to skip the chosen option. Prepared work is started only when
/// the link says to run it for the chosen option, and never twice. An
/// issue, epic or pull request gets a comment, but never for a local
/// decision. Every open decision waiting on this one is released, whichever
/// of the two the link is written on (`register` supplies the others).
/// Nothing is planned twice for the same thread, card, issue or decision.
///
/// A message, a card's answer and a start are for the computers of whoever
/// added the link, where that thread lives and whose brief it is; comments
/// and releases are for the decider's.
pub fn plan_actions(
    decision: &Decision,
    answer: &Answer,
    note: Option<&str>,
    register: &Register<'_>,
) -> ActionPlan {
    let chosen = answer.option_id();
    let may_comment = decision.is_the_teams();
    let decider = &decision.decider;
    let mut actions: Vec<PlannedAction> = Vec::new();
    let mut releases: Vec<DecisionId> = Vec::new();
    // Adds an action unless one for the same target is already planned.
    fn push(actions: &mut Vec<PlannedAction>, kind: ActionKind, run_by: &Login) {
        if !actions
            .iter()
            .any(|existing| same_work(&existing.kind, &kind))
        {
            actions.push(PlannedAction {
                kind,
                run_by: run_by.clone(),
            });
        }
    }

    for link in &decision.links {
        if link.direction != Direction::Blocks {
            continue;
        }
        let effect = link.effect_for(chosen);
        if effect == Some(&Effect::Skip) {
            continue;
        }
        let asked_to_run = matches!(effect, Some(Effect::Run { .. }));
        let text = match effect {
            Some(Effect::Run { text: Some(text) }) if !text.trim().is_empty() => {
                Some(text.as_str())
            }
            _ => None,
        };
        match &link.target {
            LinkTarget::Thread { thread } => push(
                &mut actions,
                ActionKind::MessageThread {
                    thread: thread.clone(),
                    text: thread_message(decision, answer, note, text),
                },
                &link.added_by,
            ),
            LinkTarget::QuestionCard { thread, card } => push(
                &mut actions,
                ActionKind::AnswerCard {
                    thread: thread.clone(),
                    card: card.clone(),
                    answer: text.map_or_else(|| answer.describe(decision), str::to_owned),
                },
                &link.added_by,
            ),
            LinkTarget::Work {
                brief,
                started: None,
            } if asked_to_run => push(
                &mut actions,
                ActionKind::StartThread {
                    link: link.id.clone(),
                    brief: brief.clone(),
                },
                &link.added_by,
            ),
            LinkTarget::Work { .. } => {}
            LinkTarget::PullRequest { repo, number, .. }
            | LinkTarget::Issue { repo, number }
            | LinkTarget::Epic { repo, number, .. } => {
                if may_comment {
                    push(
                        &mut actions,
                        ActionKind::Comment {
                            repo: repo.clone(),
                            number: *number,
                            body: comment_body(decision, answer),
                        },
                        decider,
                    );
                }
            }
            LinkTarget::Decision { decision: other } => {
                // Released unless it is known to be answered or closed
                // already. One the register does not hold is still named:
                // whoever runs the release will find out.
                let still_waiting = register.get(other).is_none_or(Decision::is_open);
                if other != &decision.id && still_waiting && !releases.contains(other) {
                    releases.push(other.clone());
                }
            }
        }
    }
    let mut written_on_the_other: Vec<DecisionId> = register
        .waiting_on(&decision.id)
        .into_iter()
        .map(|other| other.id.clone())
        .filter(|other| !releases.contains(other) && !skipped_decision(decision, other, answer))
        .collect();
    written_on_the_other.sort();
    releases.extend(written_on_the_other);
    for target in releases {
        push(
            &mut actions,
            ActionKind::ReleaseDecision { target },
            decider,
        );
    }
    ActionPlan { actions }
}

/// True when `decision` has a link saying it blocks `other` and that link
/// says to skip the chosen option. Such a decision is not released even
/// if `other` also names `decision` as its blocker.
fn skipped_decision(decision: &Decision, other: &DecisionId, answer: &Answer) -> bool {
    decision.links.iter().any(|link| {
        link.direction == Direction::Blocks
            && matches!(&link.target, LinkTarget::Decision { decision: target } if target == other)
            && link.effect_for(answer.option_id()) == Some(&Effect::Skip)
    })
}

/// True when two actions would do the same thing to the same target.
fn same_work(a: &ActionKind, b: &ActionKind) -> bool {
    use ActionKind as K;
    match (a, b) {
        (K::MessageThread { thread: a, .. }, K::MessageThread { thread: b, .. }) => a == b,
        (
            K::AnswerCard {
                thread: a, card: x, ..
            },
            K::AnswerCard {
                thread: b, card: y, ..
            },
        ) => a == b && x == y,
        (K::StartThread { link: a, .. }, K::StartThread { link: b, .. }) => a == b,
        (
            K::Comment {
                repo: a, number: x, ..
            },
            K::Comment {
                repo: b, number: y, ..
            },
        ) => a == b && x == y,
        (K::ReleaseDecision { target: a }, K::ReleaseDecision { target: b }) => a == b,
        _ => false,
    }
}

/// The message a waiting thread gets when its decision is answered. Every
/// sender words it this way: the decision's id and question, the answer,
/// what happens next for a chosen option, the decider's note when there is
/// one, and `extra`, the line the link holds for this option, when there is
/// one.
pub fn thread_message(
    decision: &Decision,
    answer: &Answer,
    note: Option<&str>,
    extra: Option<&str>,
) -> String {
    let mut lines = vec![
        format!(
            "Decision {} has been answered by {}.",
            decision.id,
            decision.answered_by()
        ),
        String::new(),
        format!("Question: {}", decision.question.trim()),
        format!("Answer: {}", answer.describe(decision)),
    ];
    if let Some(option) = answer.option_id().and_then(|id| decision.option(id)) {
        let next = option.what_happens_next.trim();
        if !next.is_empty() {
            lines.push(format!("What happens next: {next}"));
        }
    }
    if let Some(note) = note.map(str::trim).filter(|note| !note.is_empty()) {
        lines.push(format!("Note: {note}"));
    }
    if let Some(extra) = extra.map(str::trim).filter(|extra| !extra.is_empty()) {
        lines.push(format!("For this thread: {extra}"));
    }
    lines.push(String::new());
    if !decision.is_the_teams() {
        lines.push(format!(
            "Not everyone may read {id}. Do not name or quote it in a pull request, an issue, a commit or a team decision.",
            id = decision.id
        ));
    }
    lines.push("This thread was waiting on that answer and can carry on.".to_owned());
    lines.join("\n")
}

/// The comment an issue or pull request gets when a decision that blocked
/// it is answered. It is posted in public, so it is neutral and short: the
/// id, the question and the answer, and never the decider's note.
pub fn comment_body(decision: &Decision, answer: &Answer) -> String {
    format!(
        "Decision {} has been answered.\n\nQuestion: {}\nAnswer: {}",
        decision.id,
        decision.question.trim(),
        answer.describe(decision)
    )
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::Visibility;
    use crate::link::{NewLink, OnChoice};
    use crate::status::Status;
    use crate::testing::{at, brief, card, decision, device, login, option_id, repo, thread};

    fn with_links(id: u64, links: Vec<NewLink>) -> Decision {
        let mut record = decision(id);
        record.status = Status::NeedsYou;
        for link in links {
            let link_id = record.next_link_id();
            record.links.push(link.into_link(link_id, login("ana")));
        }
        record
    }

    fn on(mut link: NewLink, option: &str, effect: Effect) -> NewLink {
        link.on_choice.push(OnChoice {
            option: option_id(option),
            effect,
        });
        link
    }

    fn work(title: &str) -> NewLink {
        NewLink::blocks(LinkTarget::Work {
            brief: brief(title),
            started: None,
        })
    }

    fn waiting_thread(id: &str) -> NewLink {
        NewLink::blocks(LinkTarget::Thread { thread: thread(id) })
    }

    fn plan(record: &Decision, option: &str) -> ActionPlan {
        let all = [record.clone()];
        plan_actions(
            record,
            &Answer::option(option_id(option)),
            None,
            &Register::new(&all),
        )
    }

    fn run() -> Effect {
        Effect::Run { text: None }
    }

    #[test]
    fn should_preview_the_plan_in_one_line() {
        let record = with_links(
            1,
            vec![
                waiting_thread("t1"),
                on(work("First"), "B", run()),
                on(work("Second"), "B", run()),
                on(work("Only for A"), "A", run()),
            ],
        );
        let answer = Answer::option(option_id("B"));
        let chosen = plan(&record, "B");
        assert_eq!(
            chosen.summary(&answer),
            "Choosing B messages 1 thread and starts 2 new threads."
        );
        assert_eq!(
            chosen.counts(),
            PlanCounts {
                messages: 1,
                starts: 2,
                ..PlanCounts::default()
            }
        );
        assert_eq!(
            plan(&record, "A").summary(&Answer::option(option_id("A"))),
            "Choosing A messages 1 thread and starts 1 new thread."
        );
    }

    #[test]
    fn should_word_every_size_of_plan() {
        let answer = Answer::option(option_id("B"));
        assert_eq!(
            ActionPlan::default().summary(&answer),
            "Choosing B runs nothing."
        );
        let record = with_links(
            1,
            vec![
                waiting_thread("t1"),
                waiting_thread("t2"),
                NewLink::blocks(LinkTarget::QuestionCard {
                    thread: thread("t3"),
                    card: card("c1"),
                }),
                on(work("W"), "B", run()),
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                NewLink::blocks(LinkTarget::Decision {
                    decision: DecisionId::service(2),
                }),
            ],
        );
        assert_eq!(
            plan(&record, "B").summary(&answer),
            "Choosing B messages 2 threads, answers 1 question card, starts 1 new thread, posts 1 comment and releases 1 decision."
        );
        let own = Answer::Other {
            text: "Neither.".to_owned(),
        };
        let all = [record.clone()];
        assert_eq!(
            plan_actions(&record, &own, None, &Register::new(&all)).summary(&own),
            "Your answer messages 2 threads, answers 1 question card, posts 1 comment and releases 1 decision."
        );
    }

    #[test]
    fn should_start_work_only_for_the_options_that_say_so() {
        let record = with_links(1, vec![work("Unmarked"), on(work("Marked"), "B", run())]);
        let starts = |option: &str| plan(&record, option).counts().starts;
        assert_eq!(starts("A"), 0);
        assert_eq!(starts("B"), 1);
        let own = Answer::Other {
            text: "Something else.".to_owned(),
        };
        let all = [record.clone()];
        assert_eq!(
            plan_actions(&record, &own, None, &Register::new(&all))
                .counts()
                .starts,
            0
        );
    }

    #[test]
    fn should_not_start_work_that_has_already_started() {
        let record = with_links(
            1,
            vec![on(
                NewLink::blocks(LinkTarget::Work {
                    brief: brief("Started"),
                    started: Some(thread("t9")),
                }),
                "B",
                run(),
            )],
        );
        assert_eq!(plan(&record, "B").actions, Vec::new());
    }

    #[test]
    fn should_skip_a_target_for_an_option_that_says_skip() {
        let record = with_links(
            1,
            vec![
                on(waiting_thread("t1"), "A", Effect::Skip),
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
            ],
        );
        assert_eq!(plan(&record, "A").counts().messages, 0);
        assert_eq!(plan(&record, "B").counts().messages, 1);
        assert_eq!(plan(&record, "A").counts().comments, 1);
    }

    #[test]
    fn should_plan_nothing_for_what_blocks_the_decision() {
        let record = with_links(
            1,
            vec![
                NewLink::blocked_by(LinkTarget::Thread {
                    thread: thread("t1"),
                }),
                NewLink::blocked_by(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
            ],
        );
        assert_eq!(plan(&record, "A").actions, Vec::new());
    }

    #[test]
    fn should_never_comment_for_a_local_decision() {
        let links = || {
            vec![
                waiting_thread("t1"),
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                NewLink::blocks(LinkTarget::Issue {
                    repo: repo("dashpay/platform"),
                    number: 6,
                }),
                NewLink::blocks(LinkTarget::Epic {
                    repo: repo("dashpay/platform"),
                    number: 7,
                    release: true,
                    next_step: true,
                }),
            ]
        };
        let team = with_links(1, links());
        assert_eq!(plan(&team, "A").counts().comments, 3);

        let mut kept_local = with_links(1, links());
        kept_local.id = DecisionId::local(1);
        kept_local.visibility = Visibility::Local;
        let planned = plan(&kept_local, "A");
        assert_eq!(planned.counts().comments, 0);
        assert_eq!(planned.counts().messages, 1);
        assert!(
            !planned
                .actions
                .iter()
                .any(|action| matches!(action.kind, ActionKind::Comment { .. }))
        );

        // Either sign of a local decision is enough.
        let mut marked = with_links(1, links());
        marked.visibility = Visibility::Local;
        assert_eq!(plan(&marked, "A").counts().comments, 0);
        let mut local = with_links(1, links());
        local.id = DecisionId::local(1);
        assert_eq!(plan(&local, "A").counts().comments, 0);
        // A restricted one is on the server, and is as private on GitHub.
        let mut restricted = with_links(1, links());
        restricted.id = DecisionId::restricted(1);
        restricted.visibility = Visibility::Restricted;
        assert_eq!(plan(&restricted, "A").counts().comments, 0);
        assert_eq!(plan(&restricted, "A").counts().messages, 1);
    }

    #[test]
    fn should_warn_a_thread_that_not_everyone_may_read_the_decision() {
        let warning = |record: &Decision| {
            let text = thread_message(record, &Answer::option(option_id("A")), None, None);
            text.contains("Do not name or quote it in a pull request")
        };
        let mut record = decision(1);
        assert!(!warning(&record));
        record.id = DecisionId::restricted(1);
        record.visibility = Visibility::Restricted;
        assert!(warning(&record));
        record.id = DecisionId::local(1);
        record.visibility = Visibility::Local;
        assert!(warning(&record));
    }

    #[test]
    fn should_plan_one_action_per_target() {
        let record = with_links(
            1,
            vec![
                waiting_thread("t1"),
                waiting_thread("t1"),
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                NewLink::blocks(LinkTarget::Issue {
                    repo: repo("Dashpay/Platform"),
                    number: 5,
                }),
            ],
        );
        let counts = plan(&record, "A").counts();
        assert_eq!(counts.messages, 1);
        assert_eq!(counts.comments, 1);
    }

    #[test]
    fn should_release_waiting_decisions_written_on_either_side() {
        let first = with_links(
            1,
            vec![
                NewLink::blocks(LinkTarget::Decision {
                    decision: DecisionId::service(2),
                }),
                // Not in the register: still named.
                NewLink::blocks(LinkTarget::Decision {
                    decision: DecisionId::service(77),
                }),
                // Already answered: not released.
                NewLink::blocks(LinkTarget::Decision {
                    decision: DecisionId::service(4),
                }),
            ],
        );
        let second = with_links(
            2,
            vec![NewLink::blocked_by(LinkTarget::Decision {
                decision: DecisionId::service(1),
            })],
        );
        let third = with_links(
            3,
            vec![NewLink::blocked_by(LinkTarget::Decision {
                decision: DecisionId::service(1),
            })],
        );
        let mut fourth = with_links(4, vec![]);
        fourth.status = Status::Done;
        let all = [first.clone(), second, third, fourth];
        let planned = plan_actions(
            &first,
            &Answer::option(option_id("A")),
            None,
            &Register::new(&all),
        );
        let released: Vec<String> = planned
            .actions
            .iter()
            .filter_map(|action| match &action.kind {
                ActionKind::ReleaseDecision { target } => Some(target.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(released, vec!["D-2", "D-77", "D-3"]);
    }

    #[test]
    fn should_not_release_a_decision_its_link_says_to_skip() {
        let first = with_links(
            1,
            vec![on(
                NewLink::blocks(LinkTarget::Decision {
                    decision: DecisionId::service(2),
                }),
                "A",
                Effect::Skip,
            )],
        );
        let second = with_links(
            2,
            vec![NewLink::blocked_by(LinkTarget::Decision {
                decision: DecisionId::service(1),
            })],
        );
        let all = [first.clone(), second];
        let register = Register::new(&all);
        let releases = |option: &str| {
            plan_actions(&first, &Answer::option(option_id(option)), None, &register)
                .counts()
                .releases
        };
        assert_eq!(releases("A"), 0);
        assert_eq!(releases("B"), 1);
    }

    #[test]
    fn should_send_thread_work_to_whoever_added_the_link_and_comments_to_the_decider() {
        let mut record = with_links(
            1,
            vec![
                waiting_thread("t1"),
                on(work("W"), "A", run()),
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
            ],
        );
        // A brief that someone else added starts on their computer, never
        // on the filer's.
        let id = record.next_link_id();
        record
            .links
            .push(on(work("Bob's"), "A", run()).into_link(id, login("bob")));
        let planned = plan(&record, "A");
        let run_by: Vec<&str> = planned
            .actions
            .iter()
            .map(|action| action.run_by.as_str())
            .collect();
        assert_eq!(run_by, vec!["ana", "ana", "sam", "bob"]);
    }

    #[test]
    fn should_word_the_message_to_a_waiting_thread() {
        let record = decision(12);
        let message = thread_message(
            &record,
            &Answer::option(option_id("B")),
            Some("  Start small. "),
            Some("Rebase first."),
        );
        assert_eq!(
            message,
            "Decision D-12 has been answered by sam.\n\
             \n\
             Question: Which way should number 12 go?\n\
             Answer: option B, \"Option B\"\n\
             What happens next: Next for B.\n\
             Note: Start small.\n\
             For this thread: Rebase first.\n\
             \n\
             This thread was waiting on that answer and can carry on."
        );
    }

    #[test]
    fn should_leave_out_the_lines_it_has_nothing_for() {
        let record = decision(12);
        let message = thread_message(
            &record,
            &Answer::Other {
                text: "Ask again in March.".to_owned(),
            },
            Some("   "),
            None,
        );
        assert_eq!(
            message,
            "Decision D-12 has been answered by sam.\n\
             \n\
             Question: Which way should number 12 go?\n\
             Answer: Ask again in March.\n\
             \n\
             This thread was waiting on that answer and can carry on."
        );
    }

    #[test]
    fn should_put_the_links_text_for_the_option_in_the_message_and_the_card() {
        let record = with_links(
            1,
            vec![
                on(
                    waiting_thread("t1"),
                    "B",
                    Effect::Run {
                        text: Some("Rebase first.".to_owned()),
                    },
                ),
                on(
                    NewLink::blocks(LinkTarget::QuestionCard {
                        thread: thread("t2"),
                        card: card("c1"),
                    }),
                    "B",
                    Effect::Run {
                        text: Some("Use the plain server".to_owned()),
                    },
                ),
            ],
        );
        let kinds = |option: &str| -> Vec<ActionKind> {
            plan(&record, option)
                .actions
                .into_iter()
                .map(|action| action.kind)
                .collect()
        };
        let chosen = kinds("B");
        let ActionKind::MessageThread { text, .. } = &chosen[0] else {
            panic!("expected a message, got {:?}", chosen[0]);
        };
        assert!(text.contains("For this thread: Rebase first."));
        assert_eq!(
            chosen[1],
            ActionKind::AnswerCard {
                thread: thread("t2"),
                card: card("c1"),
                answer: "Use the plain server".to_owned()
            }
        );
        // Another option gets the default wording.
        let other = kinds("A");
        let ActionKind::MessageThread { text, .. } = &other[0] else {
            panic!("expected a message, got {:?}", other[0]);
        };
        assert!(!text.contains("For this thread"));
        assert_eq!(
            other[1],
            ActionKind::AnswerCard {
                thread: thread("t2"),
                card: card("c1"),
                answer: "option A, \"Option A\"".to_owned()
            }
        );
    }

    #[test]
    fn should_keep_the_note_out_of_a_public_comment() {
        let record = with_links(
            12,
            vec![NewLink::blocks(LinkTarget::pull_request(
                repo("dashpay/platform"),
                5,
            ))],
        );
        let all = [record.clone()];
        let planned = plan_actions(
            &record,
            &Answer::option(option_id("A")),
            Some("PRIVATE-NOTE"),
            &Register::new(&all),
        );
        let ActionKind::Comment { body, number, .. } = &planned.actions[0].kind else {
            panic!("expected a comment, got {:?}", planned.actions[0].kind);
        };
        assert_eq!(*number, 5);
        assert_eq!(
            body,
            "Decision D-12 has been answered.\n\nQuestion: Which way should number 12 go?\nAnswer: option A, \"Option A\""
        );
        assert!(!body.contains("PRIVATE-NOTE"));
        assert!(!body.contains('@'));
    }

    fn action() -> Action {
        PlannedAction {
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
        )
    }

    fn claimant(device: &DeviceId, minutes: i64) -> Claimant<'_> {
        Claimant {
            device,
            computer: "Mac",
            lease: TimeDelta::minutes(minutes),
        }
    }

    #[test]
    fn should_create_actions_awaiting_confirmation() {
        let mut action = action();
        let mac = device("mac");
        assert_eq!(action.state, ActionState::AwaitingConfirmation);
        assert_eq!(action.attempts, 0);
        assert!(!action.can_claim(&mac, at(1)));
        assert_eq!(
            action.claim(&claimant(&mac, 10), at(1)),
            Err(ClaimError::NotConfirmed)
        );
        assert_eq!(action.confirm(at(2)), Ok(()));
        assert_eq!(action.state, ActionState::Planned);
        assert_eq!(action.updated_at, at(2));
        assert_eq!(action.confirm(at(3)), Err(ClaimError::AlreadyConfirmed));
        assert!(action.can_claim(&mac, at(3)));
    }

    #[test]
    fn should_run_an_action_once() {
        let mut action = action();
        let (mac, laptop) = (device("mac"), device("laptop"));
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(1)).unwrap();
        assert_eq!(action.attempts, 1);
        assert!(!action.can_claim(&laptop, at(2)));
        assert!(matches!(
            action.claim(&claimant(&laptop, 10), at(2)),
            Err(ClaimError::Held { .. })
        ));
        action.complete(&mac, ActionResult::Sent, at(3)).unwrap();
        assert!(action.is_done());
        assert!(!action.can_claim(&mac, at(4)));
        assert!(!action.can_claim(&laptop, at(400)));
        assert_eq!(
            action.claim(&claimant(&laptop, 10), at(400)),
            Err(ClaimError::Finished)
        );
        assert_eq!(
            action.complete(&mac, ActionResult::Sent, at(5)),
            Err(ActionError::Claim(ClaimError::Finished))
        );
    }

    #[test]
    fn should_free_an_action_when_its_lease_runs_out() {
        let mut action = action();
        let (mac, laptop) = (device("mac"), device("laptop"));
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(0)).unwrap();
        assert!(!action.can_claim(&laptop, at(9)));
        assert!(action.can_claim(&laptop, at(10)));
        action.claim(&claimant(&laptop, 10), at(10)).unwrap();
        assert_eq!(action.attempts, 2);
        // The first computer woke up too late.
        assert_eq!(
            action.complete(&mac, ActionResult::Sent, at(11)),
            Err(ActionError::Claim(ClaimError::NotTheHolder {
                computer: "Mac".to_owned()
            }))
        );
        assert_eq!(action.complete(&laptop, ActionResult::Sent, at(12)), Ok(()));
    }

    #[test]
    fn should_take_a_late_report_from_the_holder_if_nobody_else_took_it() {
        let mut action = action();
        let mac = device("mac");
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(0)).unwrap();
        assert_eq!(action.complete(&mac, ActionResult::Sent, at(30)), Ok(()));
    }

    #[test]
    fn should_retry_a_failed_action() {
        let mut action = action();
        let (mac, laptop) = (device("mac"), device("laptop"));
        action.confirm(at(0)).unwrap();
        assert_eq!(
            action.fail(&mac, "not claimed", at(0)),
            Err(ClaimError::NotClaimed)
        );
        action.claim(&claimant(&mac, 10), at(1)).unwrap();
        assert_eq!(
            action.fail(&laptop, "not mine", at(2)),
            Err(ClaimError::NotTheHolder {
                computer: "Mac".to_owned()
            })
        );
        action.fail(&mac, "T3 Code did not answer.", at(2)).unwrap();
        assert_eq!(
            action.state,
            ActionState::Failed {
                error: "T3 Code did not answer.".to_owned(),
                at: at(2)
            }
        );
        assert!(action.can_claim(&laptop, at(3)));
        action.claim(&claimant(&laptop, 10), at(3)).unwrap();
        assert_eq!(action.attempts, 2);
    }

    #[test]
    fn should_not_count_a_renewal_as_an_attempt() {
        let mut action = action();
        let mac = device("mac");
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(8)).unwrap();
        assert_eq!(action.attempts, 1);
        let ActionState::Claimed { claim } = &action.state else {
            panic!("expected a claim, got {:?}", action.state);
        };
        assert_eq!(claim.expires_at, at(18));
    }

    #[test]
    fn should_refuse_a_result_of_the_wrong_kind() {
        let mut action = action();
        let mac = device("mac");
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(0)).unwrap();
        assert_eq!(
            action.complete(
                &mac,
                ActionResult::ThreadStarted {
                    thread: thread("t9")
                },
                at(1)
            ),
            Err(ActionError::WrongResult {
                action: "message a thread"
            })
        );
        assert!(!action.is_done());
    }

    #[test]
    fn should_cut_a_long_failure_text() {
        let mut action = action();
        let mac = device("mac");
        action.confirm(at(0)).unwrap();
        action.claim(&claimant(&mac, 10), at(0)).unwrap();
        action
            .fail(&mac, &"x".repeat(MAX_FAILURE_CHARS + 50), at(1))
            .unwrap();
        let ActionState::Failed { error, .. } = &action.state else {
            panic!("expected a failure, got {:?}", action.state);
        };
        assert_eq!(error.chars().count(), MAX_FAILURE_CHARS);
    }

    #[test]
    fn should_write_the_waiting_state_in_camel_case() {
        let json = serde_json::to_value(action()).unwrap();
        assert_eq!(json["state"]["state"], "awaitingConfirmation");
        assert_eq!(json["kind"]["kind"], "messageThread");
        assert_eq!(json["runBy"], "ana");
        let started = ActionResult::ThreadStarted {
            thread: thread("t9"),
        };
        assert_eq!(
            serde_json::to_string(&started).unwrap(),
            r#"{"kind":"threadStarted","thread":"t9"}"#
        );
    }
}
