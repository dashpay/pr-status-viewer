//! Moves: every way a question changes after it is asked, and who may
//! make each. [`Question::apply`] is the only thing that changes one.
//!
//! | Move | Who | From | To |
//! | --- | --- | --- | --- |
//! | answer | asked | asked, answered (a changed answer) | answered |
//! | ask back | asked | asked | clarifying |
//! | clarify | asker | clarifying | asked |
//! | add context | asker | asked, clarifying | unchanged |
//! | withdraw | asker | asked, clarifying | withdrawn |
//!
//! "Asked" is the person who answers: the person themselves, or the lead
//! of the team when the question was asked.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Answer, Question, State, Step, StepKind};
use crate::ids::Login;
use crate::limits::{MAX_QUESTION_ANSWER_CHARS, MAX_QUESTION_STEPS, MAX_QUESTION_TEXT_CHARS};
use crate::validate::{Problem, Problems};

/// One move on a question. In JSON it is an object tagged by `move`, for
/// example `{"move":"answer","choice":0,"text":null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "move",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Move {
    /// Answer it, or change the answer already given.
    Answer {
        /// The choice picked, as its place in the question's `choices`: 0
        /// for the first. Leave it out to answer in your own words.
        choice: Option<u32>,
        /// The answer in your own words, or a note beside the choice.
        /// Needed when the question offers no choices.
        text: Option<String>,
    },
    /// Ask something back before answering. It then waits on the asker.
    AskBack {
        /// What you need to know first. Needed.
        question: String,
    },
    /// Reply to what was asked back. It then waits for an answer again.
    Clarify {
        /// The reply. Needed.
        text: String,
    },
    /// Add something whoever is asked should know. It changes nothing
    /// else about the question.
    AddContext {
        /// What to add. Needed.
        text: String,
    },
    /// Take the question back.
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
    Answer,
    AskBack,
    Clarify,
    AddContext,
    Withdraw,
}

/// The words on the button of [`MoveKind::Answer`] once the question has
/// an answer.
pub const CHANGE_ANSWER_LABEL: &str = "Change the answer";

impl MoveKind {
    /// Every kind, in the order a screen offers them.
    pub const ALL: [MoveKind; 5] = [
        MoveKind::Answer,
        MoveKind::AskBack,
        MoveKind::Clarify,
        MoveKind::AddContext,
        MoveKind::Withdraw,
    ];

    /// The move as the words on its button.
    pub fn label(self) -> &'static str {
        match self {
            MoveKind::Answer => "Answer",
            MoveKind::AskBack => "Ask back",
            MoveKind::Clarify => "Reply",
            MoveKind::AddContext => "Add context",
            MoveKind::Withdraw => "Withdraw",
        }
    }

    /// The words on its button for a question in `state`: answering one
    /// that already has an answer changes it.
    pub fn label_in(self, state: &State) -> &'static str {
        match (self, state) {
            (Self::Answer, State::Answered { .. }) => CHANGE_ANSWER_LABEL,
            _ => self.label(),
        }
    }

    /// Whose move it is.
    pub fn role(self) -> Role {
        match self {
            Self::Answer | Self::AskBack => Role::Asked,
            Self::Clarify | Self::AddContext | Self::Withdraw => Role::Asker,
        }
    }

    /// True when a question in `state` takes this move at all, whoever
    /// asks for it.
    pub fn fits(self, state: &State) -> bool {
        match self {
            Self::Answer => matches!(state, State::Asked | State::Answered { .. }),
            Self::AskBack => matches!(state, State::Asked),
            Self::Clarify => matches!(state, State::Clarifying),
            Self::AddContext | Self::Withdraw => {
                matches!(state, State::Asked | State::Clarifying)
            }
        }
    }
}

impl Move {
    /// Which kind of move this is.
    pub fn kind(&self) -> MoveKind {
        match self {
            Move::Answer { .. } => MoveKind::Answer,
            Move::AskBack { .. } => MoveKind::AskBack,
            Move::Clarify { .. } => MoveKind::Clarify,
            Move::AddContext { .. } => MoveKind::AddContext,
            Move::Withdraw { .. } => MoveKind::Withdraw,
        }
    }
}

/// One of the two sides of a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// Whoever asked.
    Asker,
    /// Whoever answers: the person asked, or the lead of the team.
    Asked,
}

/// Why a move was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    /// Someone else moved first.
    #[error(
        "the question has changed since it was read: it is at version {actual}, not {expected}"
    )]
    VersionConflict {
        /// The version the move was made against.
        expected: u64,
        /// The version the question has now.
        actual: u64,
    },
    /// The move belongs to the other side, or to neither of them.
    #[error("only {who}, {}, can do this", match .role {
        Role::Asker => "who asked",
        Role::Asked => "who was asked",
    })]
    NotYours {
        /// The side the move belongs to.
        role: Role,
        /// Who that is.
        who: Login,
    },
    /// The question is not in a state that takes this move.
    #[error("\"{}\" is not possible for a question that is {state}", .kind.label())]
    NotNow {
        /// The move asked for.
        kind: MoveKind,
        /// The state it is in, in words.
        state: &'static str,
    },
    /// What the move carries is not usable.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
}

fn needed(problems: &mut Problems, field: &str, what: &str, text: &str) -> Option<String> {
    problems.text(field, what, text, MAX_QUESTION_TEXT_CHARS);
    Some(text.trim().to_owned())
}

fn optional(
    problems: &mut Problems,
    field: &str,
    what: &str,
    text: Option<&String>,
    max: usize,
) -> Option<String> {
    let text = text
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())?;
    problems.at_most(field, what, text, max);
    Some(text.to_owned())
}

impl Question {
    /// The person a side of this question is.
    pub fn person(&self, role: Role) -> &Login {
        match role {
            Role::Asker => &self.asked_by,
            Role::Asked => self.asked_of.answers(),
        }
    }

    /// The moves `who` can make now, in the order a screen offers them.
    /// The time plays no part yet; it is a parameter so that a store asks
    /// this the way it asks an expectation.
    pub fn moves_for(&self, who: &Login, _now: DateTime<Utc>) -> Vec<MoveKind> {
        MoveKind::ALL
            .into_iter()
            .filter(|kind| self.person(kind.role()) == who && kind.fits(&self.state))
            .collect()
    }

    /// Makes one move, if `who` may make it now. On success the state is
    /// the new one, the step is at the end of the exchange and the version
    /// is one higher. On a refusal nothing has changed.
    pub fn apply(
        &mut self,
        movement: Move,
        who: &Login,
        expected_version: u64,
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
                state: self.state.in_words(),
            });
        }

        let mut problems = Problems::default();
        if self.exchange.len() >= MAX_QUESTION_STEPS {
            problems.add(
                "exchange",
                format!(
                    "This question already has {MAX_QUESTION_STEPS} steps. Withdraw it and ask \
                     a new one."
                ),
            );
        }

        let mut step = Step {
            kind: StepKind::Answered,
            // As the question spells the login.
            by: owner.clone(),
            at: now,
            choice: None,
            text: None,
        };
        let mut answers = self.answers;
        let state = match movement {
            Move::Answer { choice, text } => {
                step.kind = StepKind::Answered;
                step.text = optional(
                    &mut problems,
                    "text",
                    "The answer",
                    text.as_ref(),
                    MAX_QUESTION_ANSWER_CHARS,
                );
                step.choice = choice;
                let offered = self.choices.len();
                match choice {
                    Some(_) if offered == 0 => problems.add(
                        "choice",
                        "This question has no answers to pick from. Answer in your own words.",
                    ),
                    Some(at) if !usize::try_from(at).is_ok_and(|at| at < offered) => problems.add(
                        "choice",
                        format!("That is not one of the {offered} answers this question offers."),
                    ),
                    Some(_) => {}
                    None if step.text.is_none() && offered == 0 => {
                        problems.add("text", "The answer is empty.");
                    }
                    None if step.text.is_none() => problems.add(
                        "text",
                        "Pick one of the answers, or answer in your own words.",
                    ),
                    None => {}
                }
                answers = answers.saturating_add(1);
                State::Answered {
                    answer: Answer {
                        choice,
                        text: step.text.clone(),
                        by: owner.clone(),
                        at: now,
                    },
                }
            }
            Move::AskBack { question } => {
                step.kind = StepKind::AskedBack;
                step.text = needed(&mut problems, "question", "What you ask back", &question);
                State::Clarifying
            }
            Move::Clarify { text } => {
                step.kind = StepKind::Clarified;
                step.text = needed(&mut problems, "text", "The reply", &text);
                State::Asked
            }
            Move::AddContext { text } => {
                step.kind = StepKind::Context;
                step.text = needed(&mut problems, "text", "The context", &text);
                self.state.clone()
            }
            Move::Withdraw { reason } => {
                step.kind = StepKind::Withdrawn;
                step.text = optional(
                    &mut problems,
                    "reason",
                    "The reason",
                    reason.as_ref(),
                    MAX_QUESTION_TEXT_CHARS,
                );
                State::Withdrawn
            }
        };

        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(MoveError::Invalid(problems));
        }
        self.state = state;
        self.answers = answers;
        self.exchange.push(step);
        self.version = self.version.saturating_add(1);
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::FilingContext;
    use super::super::testing::{filing, id, noon, question};
    use super::*;
    use crate::testing::login;

    /// Makes the move at the question's current version, at noon on a day
    /// of December 2026.
    fn go(q: &mut Question, who: &str, december: u32, movement: Move) -> Result<(), MoveError> {
        let version = q.version;
        q.apply(movement, &login(who), version, noon(2026, 12, december))
    }

    fn yes() -> Move {
        Move::Answer {
            choice: Some(0),
            text: None,
        }
    }

    /// A question with no answers to pick from.
    fn open_question() -> Question {
        let mut asked = filing("petra");
        asked.choices.clear();
        Question::from_filing(
            asked,
            id(2),
            login("sam"),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    fn problems(result: Result<(), MoveError>) -> Vec<String> {
        match result {
            Err(MoveError::Invalid(problems)) => problems.iter().map(ToString::to_string).collect(),
            other => panic!("expected problems, got {other:?}"),
        }
    }

    #[test]
    fn should_be_answered_by_a_choice() {
        let mut q = question(1, "sam", "petra");
        go(&mut q, "petra", 18, yes()).unwrap();
        let answer = q.answer().unwrap().clone();
        assert_eq!(answer.choice, Some(0));
        assert_eq!(answer.text, None);
        assert_eq!(answer.by, login("petra"));
        assert_eq!(answer.at, noon(2026, 12, 18));
        assert_eq!(answer.describe(&q.choices), "Yes");
        assert_eq!(q.answers, 1);
        assert_eq!(q.version, 2);
        assert_eq!(q.updated_at, noon(2026, 12, 18));
        assert_eq!(q.exchange.len(), 2);
        assert_eq!(q.exchange[1].kind, StepKind::Answered);
        assert_eq!(q.exchange[1].choice, Some(0));
        assert_eq!(q.waits_on(), None);
        assert!(!q.is_open());
        assert!(!q.response_overdue(noon(2027, 1, 30)));
    }

    #[test]
    fn should_be_answered_in_their_own_words_or_by_a_choice_with_a_note() {
        let mut q = question(1, "sam", "petra");
        go(
            &mut q,
            "petra",
            18,
            Move::Answer {
                choice: None,
                text: Some("  Only for masternode voting keys.  ".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(
            q.answer().unwrap().text.as_deref(),
            Some("Only for masternode voting keys.")
        );
        assert_eq!(q.answer().unwrap().choice, None);

        let mut noted = question(2, "sam", "petra");
        go(
            &mut noted,
            "petra",
            18,
            Move::Answer {
                choice: Some(1),
                text: Some("Falcon signatures are smaller.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(
            noted.answer().unwrap().describe(&noted.choices),
            "No: Falcon signatures are smaller."
        );
        // A note of spaces only is no note.
        let mut bare = question(3, "sam", "petra");
        go(
            &mut bare,
            "petra",
            18,
            Move::Answer {
                choice: Some(0),
                text: Some("  ".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(bare.answer().unwrap().text, None);
    }

    #[test]
    fn should_keep_the_earlier_answer_in_the_exchange_when_it_is_changed() {
        let mut q = question(1, "sam", "petra");
        go(&mut q, "petra", 18, yes()).unwrap();
        assert_eq!(
            q.moves_for(&login("petra"), noon(2026, 12, 18)),
            [MoveKind::Answer]
        );
        assert_eq!(MoveKind::Answer.label_in(&q.state), "Change the answer");
        go(
            &mut q,
            "petra",
            19,
            Move::Answer {
                choice: Some(1),
                text: Some("I checked: it is Falcon.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(q.answers, 2);
        assert_eq!(q.version, 3);
        assert_eq!(q.answer().unwrap().choice, Some(1));
        let answered: Vec<_> = q
            .exchange
            .iter()
            .filter(|step| step.kind == StepKind::Answered)
            .map(|step| step.choice)
            .collect();
        assert_eq!(answered, [Some(0), Some(1)]);
    }

    #[test]
    fn should_wait_on_the_asker_after_something_is_asked_back() {
        let mut q = question(1, "sam", "petra");
        go(
            &mut q,
            "petra",
            18,
            Move::AskBack {
                question: "For identity keys too, or only voting?".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(q.state, State::Clarifying);
        assert_eq!(q.waits_on(), Some(&login("sam")));
        assert!(q.is_critical_for(&login("sam"), noon(2026, 12, 18)));
        assert!(q.is_open());
        assert_eq!(
            q.moves_for(&login("sam"), noon(2026, 12, 18)),
            [MoveKind::Clarify, MoveKind::AddContext, MoveKind::Withdraw]
        );
        assert!(q.moves_for(&login("petra"), noon(2026, 12, 18)).is_empty());

        go(
            &mut q,
            "sam",
            19,
            Move::Clarify {
                text: "Only voting.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(q.state, State::Asked);
        assert_eq!(q.waits_on(), Some(&login("petra")));
        assert_eq!(q.exchange[2].kind, StepKind::Clarified);
        assert_eq!(q.exchange[2].text.as_deref(), Some("Only voting."));
        assert_eq!(q.answers, 0);
    }

    #[test]
    fn should_add_context_without_changing_where_it_stands() {
        let mut q = question(1, "sam", "petra");
        go(
            &mut q,
            "sam",
            19,
            Move::AddContext {
                text: "The audit starts on Monday.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(q.state, State::Asked);
        assert_eq!(q.version, 2);
        assert_eq!(q.exchange[1].kind, StepKind::Context);
        // It has still waited since it was asked, not since the note.
        assert_eq!(q.waiting_since(), noon(2026, 12, 17));
        assert!(q.response_overdue(noon(2026, 12, 19)));

        go(
            &mut q,
            "petra",
            20,
            Move::AskBack {
                question: "Which audit?".to_owned(),
            },
        )
        .unwrap();
        go(
            &mut q,
            "sam",
            20,
            Move::AddContext {
                text: "The one for 5.2.".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(q.state, State::Clarifying);
        assert_eq!(q.waiting_since(), noon(2026, 12, 20));
    }

    #[test]
    fn should_be_final_once_withdrawn() {
        let mut q = question(1, "sam", "petra");
        go(
            &mut q,
            "sam",
            18,
            Move::Withdraw {
                reason: Some("Found it in the spec.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(q.state, State::Withdrawn);
        assert_eq!(q.exchange[1].text.as_deref(), Some("Found it in the spec."));
        assert_eq!(q.waits_on(), None);
        assert!(!q.is_open());
        assert!(q.moves_for(&login("sam"), noon(2026, 12, 18)).is_empty());
        assert!(q.moves_for(&login("petra"), noon(2026, 12, 18)).is_empty());
        let refused = go(&mut q, "petra", 19, yes()).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "\"Answer\" is not possible for a question that is withdrawn"
        );
    }

    #[test]
    fn should_refuse_a_move_by_the_wrong_side_and_by_anyone_else() {
        let mut q = question(1, "sam", "petra");
        let before = q.clone();
        let refused = go(&mut q, "sam", 18, yes()).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "only petra, who was asked, can do this"
        );
        let refused = go(&mut q, "petra", 18, Move::Withdraw { reason: None }).unwrap_err();
        assert_eq!(refused.to_string(), "only sam, who asked, can do this");
        assert!(matches!(
            go(&mut q, "bruno", 18, yes()),
            Err(MoveError::NotYours { .. })
        ));
        assert_eq!(q, before);
        // Letter case aside, it is the same person.
        go(&mut q, "Petra", 18, yes()).unwrap();
        assert_eq!(q.exchange[1].by.as_str(), "petra");
        assert_eq!(q.answer().unwrap().by.as_str(), "petra");
    }

    #[test]
    fn should_refuse_a_move_the_state_does_not_take() {
        let mut q = question(1, "sam", "petra");
        let refused = go(
            &mut q,
            "sam",
            18,
            Move::Clarify {
                text: "Only voting.".to_owned(),
            },
        )
        .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "\"Reply\" is not possible for a question that is waiting for an answer"
        );
        go(&mut q, "petra", 18, yes()).unwrap();
        // Once answered, the asker has no move, and nothing is asked back.
        for (who, movement) in [
            ("sam", Move::Withdraw { reason: None }),
            (
                "sam",
                Move::AddContext {
                    text: "One more thing.".to_owned(),
                },
            ),
            (
                "petra",
                Move::AskBack {
                    question: "Which keys?".to_owned(),
                },
            ),
        ] {
            assert!(matches!(
                go(&mut q, who, 19, movement),
                Err(MoveError::NotNow { .. })
            ));
        }
        assert!(q.moves_for(&login("sam"), noon(2026, 12, 19)).is_empty());
    }

    #[test]
    fn should_refuse_a_move_made_against_an_old_version() {
        let mut q = question(1, "sam", "petra");
        go(
            &mut q,
            "sam",
            18,
            Move::AddContext {
                text: "The audit starts on Monday.".to_owned(),
            },
        )
        .unwrap();
        let refused = q.apply(yes(), &login("petra"), 1, noon(2026, 12, 19));
        assert_eq!(
            refused,
            Err(MoveError::VersionConflict {
                expected: 1,
                actual: 2
            })
        );
    }

    #[test]
    fn should_refuse_an_answer_that_says_nothing_or_picks_what_is_not_offered() {
        let mut q = question(1, "sam", "petra");
        let before = q.clone();
        assert_eq!(
            problems(go(
                &mut q,
                "petra",
                18,
                Move::Answer {
                    choice: None,
                    text: None
                }
            )),
            ["text: Pick one of the answers, or answer in your own words."]
        );
        assert_eq!(
            problems(go(
                &mut q,
                "petra",
                18,
                Move::Answer {
                    choice: Some(2),
                    text: None
                }
            )),
            ["choice: That is not one of the 2 answers this question offers."]
        );
        assert_eq!(q, before);

        let mut open = open_question();
        assert_eq!(
            problems(go(
                &mut open,
                "petra",
                18,
                Move::Answer {
                    choice: None,
                    text: Some(" ".to_owned())
                }
            )),
            ["text: The answer is empty."]
        );
        assert_eq!(
            problems(go(
                &mut open,
                "petra",
                18,
                Move::Answer {
                    choice: Some(0),
                    text: Some("Yes.".to_owned())
                }
            )),
            ["choice: This question has no answers to pick from. Answer in your own words."]
        );
        go(
            &mut open,
            "petra",
            18,
            Move::Answer {
                choice: None,
                text: Some("Yes, for voting keys only.".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(open.answers, 1);
    }

    #[test]
    fn should_report_every_problem_of_a_move_not_only_the_first() {
        let mut q = question(1, "sam", "petra");
        let filler = q.exchange[0].clone();
        q.exchange.resize(MAX_QUESTION_STEPS, filler);
        let before = q.clone();
        let found = problems(go(
            &mut q,
            "petra",
            18,
            Move::Answer {
                choice: Some(7),
                text: Some("x".repeat(MAX_QUESTION_ANSWER_CHARS + 1)),
            },
        ));
        assert_eq!(found.len(), 3);
        assert!(found[0].starts_with("exchange: This question already has 200 steps."));
        assert_eq!(
            found[1],
            "text: The answer is 4001 characters long; the most is 4000."
        );
        assert!(found[2].starts_with("choice: "));
        assert_eq!(q, before);
    }

    #[test]
    fn should_refuse_empty_text_where_it_is_needed() {
        let mut q = question(1, "sam", "petra");
        assert_eq!(
            problems(go(
                &mut q,
                "petra",
                18,
                Move::AskBack {
                    question: " ".to_owned()
                }
            )),
            ["question: What you ask back is empty."]
        );
        assert_eq!(
            problems(go(
                &mut q,
                "sam",
                18,
                Move::AddContext {
                    text: "x".repeat(MAX_QUESTION_TEXT_CHARS + 1)
                }
            )),
            ["text: The context is 2001 characters long; the most is 2000."]
        );
        go(
            &mut q,
            "petra",
            18,
            Move::AskBack {
                question: "Which keys?".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(
            problems(go(
                &mut q,
                "sam",
                18,
                Move::Clarify {
                    text: String::new()
                }
            )),
            ["text: The reply is empty."]
        );
    }

    #[test]
    fn should_offer_each_side_only_its_own_moves() {
        let q = question(1, "sam", "petra");
        let now = noon(2026, 12, 18);
        assert_eq!(
            q.moves_for(&login("petra"), now),
            [MoveKind::Answer, MoveKind::AskBack]
        );
        assert_eq!(
            q.moves_for(&login("sam"), now),
            [MoveKind::AddContext, MoveKind::Withdraw]
        );
        assert!(q.moves_for(&login("bruno"), now).is_empty());
    }

    #[test]
    fn should_give_every_kind_a_side_a_label_and_at_least_one_state() {
        let answered = {
            let mut q = question(1, "sam", "petra");
            go(&mut q, "petra", 18, yes()).unwrap();
            q.state
        };
        let states = [
            State::Asked,
            State::Clarifying,
            answered.clone(),
            State::Withdrawn,
        ];
        for kind in MoveKind::ALL {
            assert!(states.iter().any(|state| kind.fits(state)), "{kind:?}");
            assert!(!kind.label().is_empty());
            assert_eq!(kind.label_in(&State::Asked), kind.label());
        }
        let labels: Vec<&str> = MoveKind::ALL.into_iter().map(MoveKind::label).collect();
        assert_eq!(
            labels,
            ["Answer", "Ask back", "Reply", "Add context", "Withdraw"]
        );
        // Only the answer can change once there is one, and nothing is
        // taken once it is withdrawn.
        let taken: Vec<_> = MoveKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&answered))
            .collect();
        assert_eq!(taken, [MoveKind::Answer]);
        assert!(
            MoveKind::ALL
                .into_iter()
                .all(|kind| !kind.fits(&State::Withdrawn))
        );
    }

    #[test]
    fn should_write_a_move_tagged_by_its_name() {
        assert_eq!(
            serde_json::to_string(&yes()).unwrap(),
            r#"{"move":"answer","choice":0,"text":null}"#
        );
        assert_eq!(
            serde_json::from_str::<Move>(r#"{"move":"askBack","question":"Which keys?"}"#).unwrap(),
            Move::AskBack {
                question: "Which keys?".to_owned()
            }
        );
        assert_eq!(
            serde_json::from_str::<Move>(r#"{"move":"answer","text":"Yes."}"#).unwrap(),
            Move::Answer {
                choice: None,
                text: Some("Yes.".to_owned())
            }
        );
        assert_eq!(
            serde_json::to_string(&Move::AddContext {
                text: "x".to_owned()
            })
            .unwrap(),
            r#"{"move":"addContext","text":"x"}"#
        );
        assert_eq!(
            serde_json::from_str::<Move>(r#"{"move":"withdraw"}"#).unwrap(),
            Move::Withdraw { reason: None }
        );
    }
}
