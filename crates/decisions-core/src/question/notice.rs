//! Telling threads the answer.
//!
//! A question can name T3 Code threads that wait on its answer. When it is
//! answered, and again when the answer changes, each of them gets one
//! message with the answer. Only a computer of the asker sends it, because
//! only a person's own computer acts in T3 Code.
//!
//! So that two computers of the same person never both send, a computer
//! takes the answer first ([`Question::claim_notice`]), which notes it in
//! [`Question::told`]. A second claim for the same answer is refused. A
//! computer whose sending failed gives the answer back
//! ([`Question::release_notice`]), and `told` is again what it was before.
//!
//! Taking and giving back are a computer's doing, not a move by either
//! person: they leave the question's version and its `updatedAt` alone.

use chrono::{DateTime, Utc};

use super::{Question, State, Told, ToldBefore};
use crate::ids::{DeviceId, Login};

/// Why an answer could not be taken for telling, or given back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoticeError {
    /// Only a computer of the asker tells the threads.
    #[error("only a computer of {asker}, who asked, tells its threads the answer")]
    NotTheAsker {
        /// Who asked.
        asker: Login,
    },
    /// There is no answer to tell.
    #[error("the question is {state}, so there is no answer to tell")]
    NotAnswered {
        /// The state it is in, in words.
        state: &'static str,
    },
    /// The question names no thread.
    #[error("the question names no thread to tell")]
    NoThreads,
    /// A computer has already taken this answer.
    #[error("its threads are already told of this answer, by {by}")]
    AlreadyTold {
        /// The computer that took it.
        by: DeviceId,
    },
    /// Nothing is held that could be given back.
    #[error(
        "no computer holds the current answer of this question, so there is nothing to give back"
    )]
    NothingHeld,
    /// Another computer took the answer.
    #[error("only {by}, the computer that took this answer, can give it back")]
    NotTheHolder {
        /// The computer that took it.
        by: DeviceId,
    },
}

impl Question {
    /// True when its threads have not been told of the answer in force:
    /// it is answered, names at least one thread, and no computer has
    /// taken this answer yet.
    pub fn needs_telling(&self) -> bool {
        matches!(self.state, State::Answered { .. })
            && !self.threads.is_empty()
            && self
                .told
                .as_ref()
                .is_none_or(|told| told.answer < self.answers)
    }

    /// The message each thread gets: the question's id, who answered, the
    /// question and the answer (the choice picked, their own words, or the
    /// choice with its note). `None` while there is no answer. Every
    /// sender words it this way.
    pub fn answer_message(&self) -> Option<String> {
        let answer = self.answer()?;
        let first = if self.answers > 1 {
            format!(
                "The answer to question {} was changed by {}.",
                self.id, answer.by
            )
        } else {
            format!("Question {} has been answered by {}.", self.id, answer.by)
        };
        let mut lines = vec![
            first,
            String::new(),
            format!("Question: {}", self.question.trim()),
        ];
        match (answer.choice_text(&self.choices), answer.text.as_deref()) {
            (Some(choice), note) => {
                lines.push(format!("Answer: {choice}"));
                if let Some(note) = note {
                    lines.push(format!("Note: {note}"));
                }
            }
            (None, text) => lines.push(format!("Answer: {}", text.unwrap_or_default())),
        }
        lines.push(String::new());
        lines.push(format!(
            "{} asked this and named this thread to be told the answer.",
            self.asked_by
        ));
        Some(lines.join("\n"))
    }

    /// Takes the answer in force for `device`, a computer of `who`, to
    /// tell the threads. Answers with the message to send. Refused unless
    /// `who` asked the question, it is answered, it names a thread, and no
    /// computer has taken this answer. On a refusal nothing has changed.
    pub fn claim_notice(
        &mut self,
        who: &Login,
        device: &DeviceId,
        now: DateTime<Utc>,
    ) -> Result<String, NoticeError> {
        if &self.asked_by != who {
            return Err(NoticeError::NotTheAsker {
                asker: self.asked_by.clone(),
            });
        }
        let Some(message) = self.answer_message() else {
            return Err(NoticeError::NotAnswered {
                state: self.state.in_words(),
            });
        };
        if self.threads.is_empty() {
            return Err(NoticeError::NoThreads);
        }
        if let Some(told) = self
            .told
            .as_ref()
            .filter(|told| told.answer >= self.answers)
        {
            return Err(NoticeError::AlreadyTold {
                by: told.by.clone(),
            });
        }
        self.told = Some(Told {
            answer: self.answers,
            by: device.clone(),
            at: now,
            before: self.told.take().map(|told| ToldBefore {
                answer: told.answer,
                by: told.by,
                at: told.at,
            }),
        });
        Ok(message)
    }

    /// Gives back the answer `device` took, because sending failed, so
    /// that it can be tried again. `told` is again what it was before the
    /// claim. Refused unless `who` asked the question and `device` holds
    /// the answer in force.
    pub fn release_notice(&mut self, who: &Login, device: &DeviceId) -> Result<(), NoticeError> {
        if &self.asked_by != who {
            return Err(NoticeError::NotTheAsker {
                asker: self.asked_by.clone(),
            });
        }
        let Some(told) = self
            .told
            .as_ref()
            .filter(|told| told.answer == self.answers)
        else {
            return Err(NoticeError::NothingHeld);
        };
        if &told.by != device {
            return Err(NoticeError::NotTheHolder {
                by: told.by.clone(),
            });
        }
        self.told = told.before.clone().map(|before| Told {
            answer: before.answer,
            by: before.by,
            at: before.at,
            before: None,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::{filing, id, noon};
    use super::super::{FilingContext, Move};
    use super::*;
    use crate::testing::{device, login, thread};

    /// Sam asks petra, naming two threads to tell.
    fn asked() -> Question {
        let mut new = filing("petra");
        new.threads = vec![thread("thr_wallet"), thread("thr_sdk")];
        Question::from_filing(
            new,
            id(3),
            login("sam"),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    fn answer(q: &mut Question, december: u32, choice: Option<u32>, text: Option<&str>) {
        let version = q.version;
        q.apply(
            Move::Answer {
                choice,
                text: text.map(str::to_owned),
            },
            &login("petra"),
            version,
            noon(2026, 12, december),
        )
        .unwrap();
    }

    #[test]
    fn should_word_the_message_with_the_id_who_answered_the_question_and_the_answer() {
        let mut q = asked();
        assert_eq!(q.answer_message(), None);
        answer(&mut q, 18, Some(1), None);
        assert_eq!(
            q.answer_message().unwrap(),
            "Question Q-3 has been answered by petra.\n\
             \n\
             Question: Are we using ML-DSA-44 for voting keys?\n\
             Answer: No\n\
             \n\
             sam asked this and named this thread to be told the answer."
        );
    }

    #[test]
    fn should_word_a_note_their_own_words_and_a_changed_answer() {
        let mut q = asked();
        answer(&mut q, 18, Some(0), Some("For voting keys only."));
        let message = q.answer_message().unwrap();
        assert!(message.contains("Answer: Yes\nNote: For voting keys only.\n"));

        answer(&mut q, 19, None, Some("No. We use Falcon-512."));
        let message = q.answer_message().unwrap();
        assert!(message.starts_with("The answer to question Q-3 was changed by petra.\n"));
        assert!(message.contains("\nAnswer: No. We use Falcon-512.\n"));
        assert!(!message.contains("Note:"));
    }

    #[test]
    fn should_let_one_computer_of_the_asker_take_an_answer_once() {
        let mut q = asked();
        let (sam, mac, laptop) = (login("sam"), device("mac"), device("laptop"));
        assert!(!q.needs_telling());
        assert_eq!(
            q.claim_notice(&sam, &mac, noon(2026, 12, 17)),
            Err(NoticeError::NotAnswered {
                state: "waiting for an answer"
            })
        );
        answer(&mut q, 18, Some(0), None);
        assert!(q.needs_telling());
        let version = q.version;
        let updated = q.updated_at;

        let message = q.claim_notice(&sam, &mac, noon(2026, 12, 18)).unwrap();
        assert_eq!(Some(message), q.answer_message());
        assert_eq!(
            q.told,
            Some(Told {
                answer: 1,
                by: mac.clone(),
                at: noon(2026, 12, 18),
                before: None,
            })
        );
        assert!(!q.needs_telling());
        // A computer's doing, not a move: the version stays.
        assert_eq!(q.version, version);
        assert_eq!(q.updated_at, updated);

        // Neither the other computer nor the same one takes it again.
        for second in [&laptop, &mac] {
            assert_eq!(
                q.claim_notice(&sam, second, noon(2026, 12, 18)),
                Err(NoticeError::AlreadyTold { by: mac.clone() })
            );
        }
    }

    #[test]
    fn should_refuse_anyone_but_the_asker_and_a_question_without_threads() {
        let mut q = asked();
        answer(&mut q, 18, Some(0), None);
        let before = q.clone();
        let refused = q
            .claim_notice(&login("petra"), &device("mac"), noon(2026, 12, 18))
            .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "only a computer of sam, who asked, tells its threads the answer"
        );
        assert_eq!(q, before);

        let mut bare = asked();
        bare.threads.clear();
        answer(&mut bare, 18, Some(0), None);
        assert!(!bare.needs_telling());
        assert_eq!(
            bare.claim_notice(&login("sam"), &device("mac"), noon(2026, 12, 18)),
            Err(NoticeError::NoThreads)
        );
    }

    #[test]
    fn should_be_taken_again_when_the_answer_changes() {
        let mut q = asked();
        let (sam, mac, laptop) = (login("sam"), device("mac"), device("laptop"));
        answer(&mut q, 18, Some(0), None);
        q.claim_notice(&sam, &mac, noon(2026, 12, 18)).unwrap();
        answer(&mut q, 19, Some(1), None);
        assert!(q.needs_telling());
        let message = q.claim_notice(&sam, &laptop, noon(2026, 12, 19)).unwrap();
        assert!(message.contains("Answer: No"));
        let told = q.told.clone().unwrap();
        assert_eq!(told.answer, 2);
        assert_eq!(told.by, laptop);
        assert_eq!(
            told.before,
            Some(ToldBefore {
                answer: 1,
                by: mac,
                at: noon(2026, 12, 18),
            })
        );
    }

    #[test]
    fn should_give_an_answer_back_to_what_was_told_before() {
        let mut q = asked();
        let (sam, mac, laptop) = (login("sam"), device("mac"), device("laptop"));
        answer(&mut q, 18, Some(0), None);
        assert_eq!(q.release_notice(&sam, &mac), Err(NoticeError::NothingHeld));

        // The first answer is taken and given back: nothing was told.
        q.claim_notice(&sam, &mac, noon(2026, 12, 18)).unwrap();
        assert_eq!(
            q.release_notice(&sam, &laptop),
            Err(NoticeError::NotTheHolder { by: mac.clone() })
        );
        assert!(matches!(
            q.release_notice(&login("petra"), &mac),
            Err(NoticeError::NotTheAsker { .. })
        ));
        q.release_notice(&sam, &mac).unwrap();
        assert_eq!(q.told, None);
        assert!(q.needs_telling());

        // Told of the first answer; the second is taken and given back.
        q.claim_notice(&sam, &mac, noon(2026, 12, 18)).unwrap();
        let first = q.told.clone();
        answer(&mut q, 19, Some(1), None);
        q.claim_notice(&sam, &laptop, noon(2026, 12, 19)).unwrap();
        q.release_notice(&sam, &laptop).unwrap();
        assert_eq!(q.told, first);
        assert!(q.needs_telling());
        // What was told of an earlier answer is not given back.
        assert_eq!(q.release_notice(&sam, &mac), Err(NoticeError::NothingHeld));
        // The other computer may now take the second answer.
        q.claim_notice(&sam, &mac, noon(2026, 12, 19)).unwrap();
        assert_eq!(q.told.as_ref().unwrap().answer, 2);
    }
}
