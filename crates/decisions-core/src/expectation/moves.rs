//! Moves: every way an expectation changes after it is filed, and who may
//! make each. [`Expectation::apply`] is the only thing that changes one.
//!
//! | Move | Who | From | To |
//! | --- | --- | --- | --- |
//! | agree | expected of | proposed | agreed |
//! | decline | expected of | proposed | declined |
//! | ask | expected of | proposed | asked |
//! | counter | expected of | proposed, agreed, countered | countered |
//! | answer | expects it | asked | proposed |
//! | accept | expects it | countered | agreed, on the date offered |
//! | hold | expects it | countered | agreed if it was, else proposed |
//! | propose | expects it | proposed, asked, countered (not agreed), declined | proposed |
//! | deliver | expected of | agreed | delivered |
//! | not yet | expects it | delivered | agreed |
//! | confirm | expects it | agreed, delivered | met |
//! | miss | expects it | agreed, delivered, countered (agreed), after the date | not met |
//! | explain | expected of | any commitment, also a closed one, but not one met in time | unchanged |
//! | withdraw | expects it | anything not final | withdrawn |
//!
//! "Expected of" is the person who answers: the person themselves, or the
//! lead of the team when it was filed.

use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Cause, Expectation, SetByAgent, State, Step, StepKind};
use crate::ids::Login;
use crate::limits::{MAX_EXPECTATION_STEPS, MAX_EXPECTATION_TEXT_CHARS};
use crate::validate::{Problem, Problems};

/// One move on an expectation. In JSON it is an object tagged by `move`,
/// for example `{"move":"counter","due":"2027-01-20","reason":"..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "move",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Move {
    /// Agree to it for the date asked.
    Agree,
    /// Disagree with it.
    Decline {
        /// Why. Needed.
        reason: String,
    },
    /// Ask a follow-up before answering.
    Ask {
        /// The follow-up.
        question: String,
    },
    /// Offer another date. Also how an agreed date is asked to move.
    Counter {
        /// The date offered. Not the one in force, and not in the past.
        due: NaiveDate,
        /// Why that date.
        reason: Option<String>,
    },
    /// Reply to a follow-up. The expectation is then proposed again.
    Answer {
        /// The reply.
        text: String,
    },
    /// Accept the date that was offered. It becomes the agreed date.
    Accept,
    /// Keep the date in force instead of the one offered.
    Hold {
        /// Why the offered date does not work.
        reason: Option<String>,
    },
    /// Ask again with another date, or with the same date after a decline.
    Propose {
        /// The date now asked for. Not in the past.
        due: NaiveDate,
        /// What changed.
        note: Option<String>,
    },
    /// Report it as done.
    Deliver {
        /// Where to look, or what was delivered.
        note: Option<String>,
    },
    /// Say a reported delivery does not meet it yet. It is agreed again.
    NotYet {
        /// What is missing. Needed.
        reason: String,
    },
    /// Confirm it was met.
    Confirm,
    /// Close it as not met. Only once its date has passed.
    Miss {
        /// What this cost, or what happens now.
        note: Option<String>,
    },
    /// Say why it is late, or was not met.
    Explain {
        /// What happened. Needed.
        note: String,
        /// What it was waiting on, when that is one thing: one of its
        /// sub-expectations, or a decision in the team's register, such as `D-15`.
        because: Option<Cause>,
    },
    /// Take it back.
    Withdraw {
        /// Why it is taken back.
        reason: Option<String>,
    },
}

/// The kind of a [`Move`], without what it carries.
// No doc comments on the variants: see `Level`. Each names the move of the
// same name.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum MoveKind {
    Agree,
    Decline,
    Ask,
    Counter,
    Answer,
    Accept,
    Hold,
    Propose,
    Deliver,
    NotYet,
    Confirm,
    Miss,
    Explain,
    Withdraw,
}

impl MoveKind {
    /// Every kind, in the order a screen offers them.
    pub const ALL: [MoveKind; 14] = [
        MoveKind::Agree,
        MoveKind::Counter,
        MoveKind::Ask,
        MoveKind::Decline,
        MoveKind::Answer,
        MoveKind::Accept,
        MoveKind::Hold,
        MoveKind::Propose,
        MoveKind::Deliver,
        MoveKind::Confirm,
        MoveKind::NotYet,
        MoveKind::Miss,
        MoveKind::Explain,
        MoveKind::Withdraw,
    ];

    /// The move as the words on its button.
    pub fn label(self) -> &'static str {
        match self {
            MoveKind::Agree => "Agree",
            MoveKind::Decline => "Decline",
            MoveKind::Ask => "Ask a follow-up",
            MoveKind::Counter => "Offer another date",
            MoveKind::Answer => "Reply",
            MoveKind::Accept => "Accept the date",
            MoveKind::Hold => "Keep the date",
            MoveKind::Propose => "Ask again",
            MoveKind::Deliver => "Report as done",
            MoveKind::NotYet => "Not done yet",
            MoveKind::Confirm => "Confirm it was met",
            MoveKind::Miss => "Close as not met",
            MoveKind::Explain => "Say why",
            MoveKind::Withdraw => "Withdraw",
        }
    }

    /// Whose move it is.
    pub fn role(self) -> Role {
        match self {
            MoveKind::Agree
            | MoveKind::Decline
            | MoveKind::Ask
            | MoveKind::Counter
            | MoveKind::Deliver
            | MoveKind::Explain => Role::ExpectedOf,
            MoveKind::Answer
            | MoveKind::Accept
            | MoveKind::Hold
            | MoveKind::Propose
            | MoveKind::NotYet
            | MoveKind::Confirm
            | MoveKind::Miss
            | MoveKind::Withdraw => Role::ExpectedBy,
        }
    }

    /// True when an expectation in `state` takes this move at all, whoever
    /// asks and whatever day it is.
    pub fn fits(self, state: &State) -> bool {
        match self {
            MoveKind::Agree | MoveKind::Decline | MoveKind::Ask => {
                matches!(state, State::Proposed)
            }
            MoveKind::Counter => matches!(
                state,
                State::Proposed | State::Agreed | State::Countered { .. }
            ),
            MoveKind::Answer => matches!(state, State::Asked),
            MoveKind::Accept | MoveKind::Hold => matches!(state, State::Countered { .. }),
            MoveKind::Propose => matches!(
                state,
                State::Proposed
                    | State::Asked
                    | State::Countered { agreed: false, .. }
                    | State::Declined
            ),
            MoveKind::Deliver => matches!(state, State::Agreed),
            MoveKind::NotYet => matches!(state, State::Delivered),
            MoveKind::Confirm => matches!(state, State::Agreed | State::Delivered),
            MoveKind::Miss => matches!(
                state,
                State::Agreed | State::Delivered | State::Countered { agreed: true, .. }
            ),
            MoveKind::Explain => matches!(
                state,
                State::Agreed
                    | State::Delivered
                    | State::Countered { agreed: true, .. }
                    | State::Met { .. }
                    | State::NotMet
            ),
            MoveKind::Withdraw => {
                !matches!(state, State::Met { .. } | State::NotMet | State::Withdrawn)
            }
        }
    }
}

impl Move {
    /// Which kind of move this is.
    pub fn kind(&self) -> MoveKind {
        match self {
            Move::Agree => MoveKind::Agree,
            Move::Decline { .. } => MoveKind::Decline,
            Move::Ask { .. } => MoveKind::Ask,
            Move::Counter { .. } => MoveKind::Counter,
            Move::Answer { .. } => MoveKind::Answer,
            Move::Accept => MoveKind::Accept,
            Move::Hold { .. } => MoveKind::Hold,
            Move::Propose { .. } => MoveKind::Propose,
            Move::Deliver { .. } => MoveKind::Deliver,
            Move::NotYet { .. } => MoveKind::NotYet,
            Move::Confirm => MoveKind::Confirm,
            Move::Miss { .. } => MoveKind::Miss,
            Move::Explain { .. } => MoveKind::Explain,
            Move::Withdraw { .. } => MoveKind::Withdraw,
        }
    }

    /// What an explanation names as its cause, when this is one that does.
    pub fn cause(&self) -> Option<&Cause> {
        match self {
            Move::Explain { because, .. } => because.as_ref(),
            _ => None,
        }
    }
}

/// One of the two sides of an expectation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// Whoever expects it.
    ExpectedBy,
    /// Whoever answers for it: the person it is expected of, or the lead
    /// of the team.
    ExpectedOf,
}

/// Why a move was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    /// Someone else moved first.
    #[error(
        "the expectation has changed since it was read: it is at version {actual}, not {expected}"
    )]
    VersionConflict {
        /// The version the move was made against.
        expected: u64,
        /// The version the expectation has now.
        actual: u64,
    },
    /// The move belongs to the other side, or to neither of them.
    #[error("only {who}, {}, can do this", match .role {
        Role::ExpectedBy => "who expects it",
        Role::ExpectedOf => "whom it is expected of",
    })]
    NotYours {
        /// The side the move belongs to.
        role: Role,
        /// Who that is.
        who: Login,
    },
    /// The expectation is not in a state that takes this move.
    #[error("\"{}\" is not possible for an expectation that is {state}", .kind.label())]
    NotNow {
        /// The move asked for.
        kind: MoveKind,
        /// The state it is in, in words.
        state: &'static str,
    },
    /// Its date has not passed, so it cannot be closed as not met.
    #[error("it can be closed as not met only after {due}")]
    TooEarly {
        /// The date in force.
        due: NaiveDate,
    },
    /// What the move carries is not usable.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
}

/// What a store looked up for a move before it asks core to apply it.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveContext<'a> {
    /// The expectation an explanation names as its cause, when the store
    /// has it.
    pub cause: Option<&'a Expectation>,
    /// True when the explanation names a decision and the store has it.
    pub decision_exists: bool,
}

fn needed(problems: &mut Problems, field: &str, what: &str, text: &str) -> Option<String> {
    problems.text(field, what, text, MAX_EXPECTATION_TEXT_CHARS);
    Some(text.trim().to_owned())
}

fn optional(
    problems: &mut Problems,
    field: &str,
    what: &str,
    text: Option<&String>,
) -> Option<String> {
    let text = text
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())?;
    problems.at_most(field, what, text, MAX_EXPECTATION_TEXT_CHARS);
    Some(text.to_owned())
}

impl Expectation {
    /// The person a side of this expectation is.
    pub fn person(&self, role: Role) -> &Login {
        match role {
            Role::ExpectedBy => &self.expected_by,
            Role::ExpectedOf => self.expected_of.answers(),
        }
    }

    /// The moves `who` can make now, in the order a screen offers them.
    /// "Close as not met" is offered only once the date has passed.
    pub fn moves_for(&self, who: &Login, now: DateTime<Utc>) -> Vec<MoveKind> {
        MoveKind::ALL
            .into_iter()
            .filter(|kind| self.person(kind.role()) == who && kind.fits(&self.state))
            .filter(|kind| *kind != MoveKind::Miss || now.date_naive() > self.due)
            .filter(|kind| *kind != MoveKind::Explain || self.has_something_to_explain())
            .collect()
    }

    /// False for an expectation that was met in time: there is nothing to
    /// say why about.
    fn has_something_to_explain(&self) -> bool {
        !matches!(self.state, State::Met { on } if on <= self.due)
    }

    /// Makes one move an agent sent in `who`'s name.
    pub fn apply_by_agent(
        &mut self,
        movement: Move,
        who: &Login,
        agent: SetByAgent,
        expected_version: u64,
        context: &MoveContext<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), MoveError> {
        self.apply(movement, who, expected_version, context, now)?;
        if let Some(step) = self.exchange.last_mut() {
            step.set_by_agent = Some(agent);
        }
        Ok(())
    }

    /// Makes one move, if `who` may make it now. On success the state is
    /// the new one, the step is at the end of the exchange and the version
    /// is one higher. On a refusal nothing has changed.
    pub fn apply(
        &mut self,
        movement: Move,
        who: &Login,
        expected_version: u64,
        context: &MoveContext<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), MoveError> {
        if self.version != expected_version {
            return Err(MoveError::VersionConflict {
                expected: expected_version,
                actual: self.version,
            });
        }
        let kind = movement.kind();
        let owner = self.person(kind.role());
        if owner != who {
            return Err(MoveError::NotYours {
                role: kind.role(),
                who: owner.clone(),
            });
        }
        if !kind.fits(&self.state) {
            return Err(MoveError::NotNow {
                kind,
                state: self.state.label(),
            });
        }
        let today = now.date_naive();
        if kind == MoveKind::Miss && today <= self.due {
            return Err(MoveError::TooEarly { due: self.due });
        }
        if kind == MoveKind::Explain && !self.has_something_to_explain() {
            return Err(MoveError::NotNow {
                kind,
                state: "met in time",
            });
        }

        let mut problems = Problems::default();
        if self.exchange.len() >= MAX_EXPECTATION_STEPS {
            problems.add(
                "exchange",
                format!(
                    "This expectation already has {MAX_EXPECTATION_STEPS} steps. Withdraw it \
                     and file a new one."
                ),
            );
        }

        let mut step = Step {
            kind: StepKind::Agreed,
            // As the expectation spells the login.
            by: owner.clone(),
            at: now,
            due: None,
            note: None,
            because: None,
            set_by_agent: None,
        };
        let mut due = self.due;
        let state = match movement {
            Move::Agree => {
                step.kind = StepKind::Agreed;
                step.due = Some(self.due);
                State::Agreed
            }
            Move::Decline { reason } => {
                step.kind = StepKind::Declined;
                step.note = needed(&mut problems, "reason", "The reason", &reason);
                State::Declined
            }
            Move::Ask { question } => {
                step.kind = StepKind::Asked;
                step.note = needed(&mut problems, "question", "The follow-up", &question);
                State::Asked
            }
            Move::Counter {
                due: offered,
                reason,
            } => {
                step.kind = StepKind::Countered;
                step.due = Some(offered);
                step.note = optional(&mut problems, "reason", "The reason", reason.as_ref());
                if offered == self.due {
                    problems.add("due", "That is the date already in force.");
                } else if offered < today {
                    problems.add("due", "The date has already passed.");
                }
                State::Countered {
                    due: offered,
                    agreed: matches!(
                        self.state,
                        State::Agreed | State::Countered { agreed: true, .. }
                    ),
                }
            }
            Move::Answer { text } => {
                step.kind = StepKind::Answered;
                step.note = needed(&mut problems, "text", "The reply", &text);
                State::Proposed
            }
            Move::Accept => {
                step.kind = StepKind::Accepted;
                if let State::Countered { due: offered, .. } = self.state {
                    due = offered;
                }
                step.due = Some(due);
                State::Agreed
            }
            Move::Hold { reason } => {
                step.kind = StepKind::Held;
                step.due = Some(self.due);
                step.note = optional(&mut problems, "reason", "The reason", reason.as_ref());
                match self.state {
                    State::Countered { agreed: true, .. } => State::Agreed,
                    _ => State::Proposed,
                }
            }
            Move::Propose { due: asked, note } => {
                step.kind = StepKind::Proposed;
                step.due = Some(asked);
                step.note = optional(&mut problems, "note", "The note", note.as_ref());
                if asked < today {
                    problems.add("due", "The date has already passed.");
                }
                due = asked;
                State::Proposed
            }
            Move::Deliver { note } => {
                step.kind = StepKind::Delivered;
                step.note = optional(&mut problems, "note", "The note", note.as_ref());
                State::Delivered
            }
            Move::NotYet { reason } => {
                step.kind = StepKind::NotYet;
                step.note = needed(&mut problems, "reason", "The reason", &reason);
                State::Agreed
            }
            Move::Confirm => {
                step.kind = StepKind::Confirmed;
                State::Met {
                    on: match self.state {
                        State::Delivered => self.delivered_on().unwrap_or(today),
                        _ => today,
                    },
                }
            }
            Move::Miss { note } => {
                step.kind = StepKind::Missed;
                step.note = optional(&mut problems, "note", "The note", note.as_ref());
                State::NotMet
            }
            Move::Explain { note, because } => {
                step.kind = StepKind::Explained;
                step.note = needed(&mut problems, "note", "What happened", &note);
                match &because {
                    Some(Cause::Expectation { expectation }) => {
                        let found = context.cause.filter(|found| &found.id == expectation);
                        match found {
                            None => problems
                                .add("because", format!("There is no expectation {expectation}.")),
                            Some(found) if !self.is_parent_of(found) => problems.add(
                                "because",
                                format!("{expectation} is not a sub-expectation of {}.", self.id),
                            ),
                            Some(_) => {}
                        }
                    }
                    Some(Cause::Decision { decision }) if !context.decision_exists => {
                        problems.add("because", format!("There is no decision {decision}."));
                    }
                    Some(Cause::Decision { .. }) | None => {}
                }
                step.because = because;
                self.state.clone()
            }
            Move::Withdraw { reason } => {
                step.kind = StepKind::Withdrawn;
                step.note = optional(&mut problems, "reason", "The reason", reason.as_ref());
                State::Withdrawn
            }
        };

        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(MoveError::Invalid(problems));
        }
        self.state = state;
        self.due = due;
        self.exchange.push(step);
        self.version = self.version.saturating_add(1);
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::{day, expectation, noon, sub};
    use super::*;
    use crate::ids::DecisionId;
    use crate::testing::login;

    const NONE: MoveContext<'static> = MoveContext {
        cause: None,
        decision_exists: false,
    };

    /// Makes the move at the expectation's current version, at noon on a
    /// day of December 2026.
    fn go(e: &mut Expectation, who: &str, december: u32, movement: Move) -> Result<(), MoveError> {
        let version = e.version;
        e.apply(
            movement,
            &login(who),
            version,
            &NONE,
            noon(2026, 12, december),
        )
    }

    fn agreed(number: u64, due: NaiveDate) -> Expectation {
        let mut e = expectation(number, "sam", "bruno", due);
        go(&mut e, "bruno", 18, Move::Agree).unwrap();
        e
    }

    #[test]
    fn should_become_a_commitment_when_agreed() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(&mut e, "bruno", 18, Move::Agree).unwrap();
        assert_eq!(e.state, State::Agreed);
        assert_eq!(e.version, 2);
        assert_eq!(e.updated_at, noon(2026, 12, 18));
        assert_eq!(e.exchange.len(), 2);
        assert_eq!(e.exchange[1].kind, StepKind::Agreed);
        assert_eq!(e.exchange[1].due, Some(day(2027, 1, 15)));
        assert_eq!(e.waits_on(), None);
        assert!(e.is_commitment());
    }

    #[test]
    fn should_agree_on_the_date_offered_when_a_counter_is_accepted() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(
            &mut e,
            "bruno",
            18,
            Move::Counter {
                due: day(2027, 1, 20),
                reason: Some("  The Android build lands on the 16th.  ".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(
            e.state,
            State::Countered {
                due: day(2027, 1, 20),
                agreed: false
            }
        );
        // The date in force is still the one asked for.
        assert_eq!(e.due, day(2027, 1, 15));
        assert_eq!(
            e.exchange[1].note.as_deref(),
            Some("The Android build lands on the 16th.")
        );
        assert_eq!(e.waits_on(), Some(&login("sam")));

        go(&mut e, "sam", 19, Move::Accept).unwrap();
        assert_eq!(e.state, State::Agreed);
        assert_eq!(e.due, day(2027, 1, 20));
        assert_eq!(e.first_due, day(2027, 1, 15));
        assert_eq!(e.exchange[2].due, Some(day(2027, 1, 20)));
    }

    #[test]
    fn should_go_back_to_proposed_when_a_first_counter_is_not_taken() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(
            &mut e,
            "bruno",
            18,
            Move::Counter {
                due: day(2027, 1, 20),
                reason: None,
            },
        )
        .unwrap();
        go(&mut e, "sam", 19, Move::Hold { reason: None }).unwrap();
        assert_eq!(e.state, State::Proposed);
        assert_eq!(e.due, day(2027, 1, 15));
        assert_eq!(e.waits_on(), Some(&login("bruno")));
    }

    #[test]
    fn should_keep_the_agreement_when_a_request_to_move_its_date_is_not_taken() {
        let mut e = agreed(1, day(2027, 1, 15));
        go(
            &mut e,
            "bruno",
            20,
            Move::Counter {
                due: day(2027, 1, 22),
                reason: Some("We lost a week to the outage.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(
            e.state,
            State::Countered {
                due: day(2027, 1, 22),
                agreed: true
            }
        );
        assert!(e.is_commitment());
        go(
            &mut e,
            "sam",
            21,
            Move::Hold {
                reason: Some("The release is cut on the 16th.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Agreed);
        assert_eq!(e.due, day(2027, 1, 15));
    }

    #[test]
    fn should_propose_again_after_a_follow_up_is_answered() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(
            &mut e,
            "bruno",
            18,
            Move::Ask {
                question: "Does that include the iPad layout?".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Asked);
        assert_eq!(e.waits_on(), Some(&login("sam")));
        go(
            &mut e,
            "sam",
            18,
            Move::Answer {
                text: "No, phones only.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Proposed);
        assert_eq!(e.waits_on(), Some(&login("bruno")));
        assert_eq!(e.exchange[2].kind, StepKind::Answered);
    }

    #[test]
    fn should_stay_declined_until_it_is_asked_again_or_withdrawn() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(
            &mut e,
            "bruno",
            18,
            Move::Decline {
                reason: "Mobile does not own that screen.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Declined);
        assert!(!e.is_open());
        assert_eq!(e.waits_on(), None);
        assert_eq!(
            e.moves_for(&login("sam"), noon(2026, 12, 18)),
            [MoveKind::Propose, MoveKind::Withdraw]
        );
        assert!(e.moves_for(&login("bruno"), noon(2026, 12, 18)).is_empty());

        go(
            &mut e,
            "sam",
            19,
            Move::Propose {
                due: day(2027, 2, 1),
                note: Some("Then only the part mobile owns.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Proposed);
        assert_eq!(e.due, day(2027, 2, 1));
        assert_eq!(e.first_due, day(2027, 1, 15));
    }

    #[test]
    fn should_record_the_day_of_delivery_as_the_day_it_was_met() {
        let mut e = agreed(1, day(2026, 12, 22));
        go(&mut e, "bruno", 21, Move::Deliver { note: None }).unwrap();
        assert_eq!(e.state, State::Delivered);
        assert_eq!(e.waits_on(), Some(&login("sam")));
        // Confirmed after the date, delivered before it: met in time.
        go(&mut e, "sam", 28, Move::Confirm).unwrap();
        assert_eq!(
            e.state,
            State::Met {
                on: day(2026, 12, 21)
            }
        );
        assert_eq!(e.standing(day(2026, 12, 28)), super::super::Standing::Met);
    }

    #[test]
    fn should_be_agreed_again_when_a_delivery_is_sent_back() {
        let mut e = agreed(1, day(2026, 12, 22));
        go(&mut e, "bruno", 21, Move::Deliver { note: None }).unwrap();
        go(
            &mut e,
            "sam",
            21,
            Move::NotYet {
                reason: "Registration still fails on iOS 17.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(e.state, State::Agreed);
        go(&mut e, "bruno", 24, Move::Deliver { note: None }).unwrap();
        go(&mut e, "sam", 24, Move::Confirm).unwrap();
        // The second delivery is the one that counts, and it was late.
        assert_eq!(
            e.state,
            State::Met {
                on: day(2026, 12, 24)
            }
        );
        assert_eq!(e.days_late(day(2026, 12, 30)), Some(2));
    }

    #[test]
    fn should_close_as_not_met_only_after_the_date() {
        let mut e = agreed(1, day(2026, 12, 22));
        assert_eq!(
            go(&mut e, "sam", 22, Move::Miss { note: None }),
            Err(MoveError::TooEarly {
                due: day(2026, 12, 22)
            })
        );
        assert!(
            !e.moves_for(&login("sam"), noon(2026, 12, 22))
                .contains(&MoveKind::Miss)
        );
        assert!(
            e.moves_for(&login("sam"), noon(2026, 12, 23))
                .contains(&MoveKind::Miss)
        );
        go(&mut e, "sam", 23, Move::Miss { note: None }).unwrap();
        assert_eq!(e.state, State::NotMet);
        assert!(!e.is_open());
        assert_eq!(e.days_late(day(2027, 1, 30)), Some(1));
        // Final for whoever expected it; the other side can still say why.
        assert!(e.moves_for(&login("sam"), noon(2026, 12, 24)).is_empty());
        assert_eq!(
            e.moves_for(&login("bruno"), noon(2026, 12, 24)),
            [MoveKind::Explain]
        );
    }

    #[test]
    fn should_have_nothing_to_say_why_about_once_it_was_met_in_time() {
        let mut e = agreed(1, day(2026, 12, 22));
        go(&mut e, "bruno", 21, Move::Deliver { note: None }).unwrap();
        go(&mut e, "sam", 21, Move::Confirm).unwrap();
        assert!(e.moves_for(&login("bruno"), noon(2026, 12, 23)).is_empty());
        let refused = go(
            &mut e,
            "bruno",
            23,
            Move::Explain {
                note: "It went fine.".to_owned(),
                because: None,
            },
        )
        .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "\"Say why\" is not possible for an expectation that is met in time"
        );

        // Met late: whoever it was expected of can still say why.
        let mut late = agreed(2, day(2026, 12, 22));
        go(&mut late, "bruno", 24, Move::Deliver { note: None }).unwrap();
        go(&mut late, "sam", 24, Move::Confirm).unwrap();
        assert_eq!(
            late.moves_for(&login("bruno"), noon(2026, 12, 25)),
            [MoveKind::Explain]
        );
    }

    #[test]
    fn should_keep_an_explanation_and_the_sub_expectation_it_names() {
        let mut parent = agreed(1, day(2026, 12, 22));
        let child = sub(&parent, 2, "berenice", day(2026, 12, 20));
        let stranger = expectation(3, "sam", "berenice", day(2026, 12, 20));
        let explain = |of: &Expectation| Move::Explain {
            note: "The signer was not ready.".to_owned(),
            because: Some(Cause::Expectation {
                expectation: of.id.clone(),
            }),
        };
        let version = parent.version;
        let at = noon(2026, 12, 23);
        let bruno = login("bruno");

        // Unknown to the store, then not a sub-expectation of this one.
        let refused = parent.apply(explain(&child), &bruno, version, &NONE, at);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "because: There is no expectation E-2."
        );
        let with = |found| MoveContext {
            cause: Some(found),
            decision_exists: false,
        };
        let refused = parent.apply(explain(&stranger), &bruno, version, &with(&stranger), at);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "because: E-3 is not a sub-expectation of E-1."
        );

        parent
            .apply(explain(&child), &bruno, version, &with(&child), at)
            .unwrap();
        // Saying why changes no state.
        assert_eq!(parent.state, State::Agreed);
        assert_eq!(parent.version, version + 1);
        let said: Vec<_> = parent.explanations().collect();
        assert_eq!(said.len(), 1);
        assert_eq!(
            said[0].because,
            Some(Cause::Expectation {
                expectation: child.id.clone()
            })
        );
    }

    #[test]
    fn should_refuse_an_explanation_that_names_a_decision_the_store_lacks() {
        let mut e = agreed(1, day(2026, 12, 22));
        let explain = Move::Explain {
            note: "We waited for the key choice.".to_owned(),
            because: Some(Cause::Decision {
                decision: DecisionId::service(15),
            }),
        };
        let version = e.version;
        let at = noon(2026, 12, 23);
        let refused = e.apply(explain.clone(), &login("bruno"), version, &NONE, at);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "because: There is no decision D-15."
        );
        let known = MoveContext {
            cause: None,
            decision_exists: true,
        };
        e.apply(explain, &login("bruno"), version, &known, at)
            .unwrap();
    }

    #[test]
    fn should_refuse_a_move_by_the_wrong_side_and_by_anyone_else() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let before = e.clone();
        let refused = go(&mut e, "sam", 18, Move::Agree).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "only bruno, whom it is expected of, can do this"
        );
        let refused = go(&mut e, "petra", 18, Move::Withdraw { reason: None }).unwrap_err();
        assert_eq!(refused.to_string(), "only sam, who expects it, can do this");
        assert_eq!(e, before);
        // Letter case aside, it is the same person.
        go(&mut e, "Bruno", 18, Move::Agree).unwrap();
        assert_eq!(e.exchange[1].by.as_str(), "bruno");
    }

    #[test]
    fn should_refuse_a_move_the_state_does_not_take() {
        let mut e = agreed(1, day(2027, 1, 15));
        let refused = go(
            &mut e,
            "bruno",
            19,
            Move::Decline {
                reason: "No.".to_owned(),
            },
        )
        .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "\"Decline\" is not possible for an expectation that is agreed"
        );
        go(&mut e, "sam", 19, Move::Withdraw { reason: None }).unwrap();
        for movement in [
            Move::Confirm,
            Move::Withdraw { reason: None },
            Move::Propose {
                due: day(2027, 2, 1),
                note: None,
            },
        ] {
            assert!(matches!(
                go(&mut e, "sam", 20, movement),
                Err(MoveError::NotNow { .. })
            ));
        }
    }

    #[test]
    fn should_refuse_a_move_made_against_an_old_version() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        go(&mut e, "bruno", 18, Move::Agree).unwrap();
        let refused = e.apply(
            Move::Withdraw { reason: None },
            &login("sam"),
            1,
            &NONE,
            noon(2026, 12, 19),
        );
        assert_eq!(
            refused,
            Err(MoveError::VersionConflict {
                expected: 1,
                actual: 2
            })
        );
    }

    #[test]
    fn should_refuse_empty_text_and_dates_that_do_not_work() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let before = e.clone();
        let problem = |result: Result<(), MoveError>| match result {
            Err(MoveError::Invalid(problems)) => problems[0].to_string(),
            other => panic!("expected problems, got {other:?}"),
        };
        assert_eq!(
            problem(go(
                &mut e,
                "bruno",
                18,
                Move::Decline {
                    reason: " ".to_owned()
                }
            )),
            "reason: The reason is empty."
        );
        assert_eq!(
            problem(go(
                &mut e,
                "bruno",
                18,
                Move::Counter {
                    due: day(2027, 1, 15),
                    reason: None
                }
            )),
            "due: That is the date already in force."
        );
        assert_eq!(
            problem(go(
                &mut e,
                "bruno",
                18,
                Move::Counter {
                    due: day(2026, 12, 1),
                    reason: None
                }
            )),
            "due: The date has already passed."
        );
        assert_eq!(
            problem(go(
                &mut e,
                "sam",
                18,
                Move::Propose {
                    due: day(2026, 12, 1),
                    note: None
                }
            )),
            "due: The date has already passed."
        );
        assert_eq!(e, before);
    }

    #[test]
    fn should_stop_taking_steps_at_the_limit() {
        let mut e = agreed(1, day(2027, 1, 15));
        let filler = e.exchange[1].clone();
        e.exchange.resize(MAX_EXPECTATION_STEPS, filler);
        let refused = go(&mut e, "sam", 19, Move::Withdraw { reason: None }).unwrap_err();
        assert!(
            refused
                .to_string()
                .starts_with("exchange: This expectation already has 200")
        );
    }

    #[test]
    fn should_offer_each_side_only_its_own_moves() {
        let e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let now = noon(2026, 12, 18);
        assert_eq!(
            e.moves_for(&login("bruno"), now),
            [
                MoveKind::Agree,
                MoveKind::Counter,
                MoveKind::Ask,
                MoveKind::Decline
            ]
        );
        assert_eq!(
            e.moves_for(&login("sam"), now),
            [MoveKind::Propose, MoveKind::Withdraw]
        );
        assert!(e.moves_for(&login("petra"), now).is_empty());
    }

    #[test]
    fn should_give_every_kind_a_side_and_at_least_one_state() {
        let states = [
            State::Proposed,
            State::Asked,
            State::Countered {
                due: day(2027, 1, 20),
                agreed: false,
            },
            State::Countered {
                due: day(2027, 1, 20),
                agreed: true,
            },
            State::Agreed,
            State::Delivered,
            State::Met {
                on: day(2027, 1, 15),
            },
            State::NotMet,
            State::Declined,
            State::Withdrawn,
        ];
        for kind in MoveKind::ALL {
            assert!(states.iter().any(|state| kind.fits(state)), "{kind:?}");
            assert!(!kind.label().is_empty());
        }
        // Nothing but an explanation is taken once it is final.
        for state in &states[6..8] {
            let taken: Vec<_> = MoveKind::ALL
                .into_iter()
                .filter(|k| k.fits(state))
                .collect();
            assert_eq!(taken, [MoveKind::Explain]);
        }
        assert!(
            MoveKind::ALL
                .into_iter()
                .all(|k| !k.fits(&State::Withdrawn))
        );
    }

    #[test]
    fn should_write_a_move_tagged_by_its_name() {
        assert_eq!(
            serde_json::to_string(&Move::Counter {
                due: day(2027, 1, 20),
                reason: None
            })
            .unwrap(),
            r#"{"move":"counter","due":"2027-01-20","reason":null}"#
        );
        assert_eq!(
            serde_json::from_str::<Move>(r#"{"move":"notYet","reason":"x"}"#).unwrap(),
            Move::NotYet {
                reason: "x".to_owned()
            }
        );
        assert_eq!(
            serde_json::to_string(&Move::Agree).unwrap(),
            r#"{"move":"agree"}"#
        );
    }

    #[test]
    fn should_mark_the_step_of_every_move_an_agent_makes() {
        let due = day(2027, 1, 20);
        let counter = || Move::Counter { due, reason: None };
        for kind in MoveKind::ALL {
            let mut e = expectation(1, "sam", "bruno", day(2026, 12, 20));
            if !kind.fits(&e.state) {
                let first = match kind {
                    MoveKind::Accept | MoveKind::Hold => counter(),
                    MoveKind::Answer => Move::Ask {
                        question: "Where?".into(),
                    },
                    _ => Move::Agree,
                };
                go(&mut e, "bruno", 18, first).unwrap();
                if kind == MoveKind::NotYet {
                    go(&mut e, "bruno", 19, Move::Deliver { note: None }).unwrap();
                }
            }
            let movement = match kind {
                MoveKind::Agree => Move::Agree,
                MoveKind::Counter => counter(),
                MoveKind::Ask => Move::Ask {
                    question: "Where?".into(),
                },
                MoveKind::Decline => Move::Decline {
                    reason: "Too late".into(),
                },
                MoveKind::Answer => Move::Answer {
                    text: "Here".into(),
                },
                MoveKind::Accept => Move::Accept,
                MoveKind::Hold => Move::Hold { reason: None },
                MoveKind::Propose => Move::Propose { due, note: None },
                MoveKind::Deliver => Move::Deliver { note: None },
                MoveKind::Confirm => Move::Confirm,
                MoveKind::NotYet => Move::NotYet {
                    reason: "Missing tests".into(),
                },
                MoveKind::Miss => Move::Miss { note: None },
                MoveKind::Explain => Move::Explain {
                    note: "Waiting".into(),
                    because: None,
                },
                MoveKind::Withdraw => Move::Withdraw { reason: None },
            };
            let agent = SetByAgent {
                computer: Some("decide".into()),
                thread: None,
            };
            let who = e.person(kind.role()).clone();
            let now = noon(2026, 12, 21);
            let mut person = e.clone();
            person
                .apply(movement.clone(), &who, e.version, &NONE, now)
                .unwrap();
            e.apply_by_agent(movement, &who, agent.clone(), e.version, &NONE, now)
                .unwrap();
            assert_eq!(e.agent_at(e.exchange.len() - 1), Some(&agent));
            assert_eq!(
                e.exchange.last_mut().unwrap().set_by_agent.take(),
                Some(agent)
            );
            assert_eq!(e, person);
        }
    }

    #[test]
    fn should_change_nothing_when_an_agents_move_is_refused() {
        let mut e = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let before = e.clone();
        for (movement, who, v) in [
            (Move::Agree, "bruno", 2),
            (Move::Agree, "sam", 1),
            (Move::Confirm, "sam", 1),
            (
                Move::Ask {
                    question: " ".into(),
                },
                "bruno",
                1,
            ),
        ] {
            let agent = SetByAgent {
                computer: None,
                thread: None,
            };
            assert!(
                e.apply_by_agent(movement, &login(who), agent, v, &NONE, noon(2026, 12, 18))
                    .is_err()
            );
            assert_eq!(e, before);
        }
    }
}
