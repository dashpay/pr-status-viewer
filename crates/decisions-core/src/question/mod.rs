//! Questions: one person asks another a plain question, and it reaches
//! them at once.
//!
//! "Are we using ML-DSA-44 for voting keys?" Whoever is asked answers yes,
//! no, or in their own words. There are no options written out in full and
//! nothing is graded: a question is the short way to ask, where a decision
//! is the careful one.
//!
//! - This module: the record ([`Question`]), where it stands ([`State`]),
//!   the answer ([`Answer`]) and how one is asked ([`NewQuestion`]). Who it
//!   is asked of and what waits on it reuse an expectation's [`Party`] and
//!   [`About`].
//! - [`moves`]: every way a question changes, and who may make each move.
//!   Nothing changes one except [`Question::apply`].
//! - [`notice`]: telling the T3 Code threads a question names once it is
//!   answered, and how one computer takes that so no thread is told twice.
//!
//! Like an expectation, a question is never restricted to one computer: it
//! is always between two people, so it lives only in the team's service.
//! Only a person asks or answers one.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::expectation::{About, NewParty, Party, Team};
use crate::ids::{DeviceId, Login, QuestionId, Repo, ThreadId};
use crate::limits::{
    MAX_EXPECTATION_ABOUT, MAX_QUESTION_CHOICE_CHARS, MAX_QUESTION_CHOICES,
    MAX_QUESTION_TEXT_CHARS, MAX_QUESTION_THREADS, QUESTION_RESPONSE_DAYS,
};
use crate::validate::{Problem, Problems};

pub mod moves;
pub mod notice;
#[cfg(test)]
mod wire;

pub use moves::{CHANGE_ANSWER_LABEL, Move, MoveError, MoveKind, Role};
pub use notice::NoticeError;

/// One plain question a person asks another person or a team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// `Q-<number>`, given by the team's service.
    pub id: QuestionId,
    /// The question, as one line that ends in a question mark.
    pub question: String,
    /// What whoever is asked needs to know to answer. May be empty.
    pub context: String,
    /// Who asks.
    pub asked_by: Login,
    /// Who is asked. A question for a team goes to the team's lead when it
    /// is asked, and stays with that person.
    pub asked_of: Party,
    /// Short answers to pick from, such as "Yes" and "No". May be empty:
    /// the answer is then in the answerer's own words.
    #[serde(default)]
    pub choices: Vec<String>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
    /// What waits on the answer: roadmap epics, issues, pull requests and
    /// decisions.
    #[serde(default)]
    pub blocks: Vec<About>,
    /// The T3 Code threads to tell when it is answered. A computer of the
    /// asker sends each one message with the answer.
    #[serde(default)]
    pub threads: Vec<ThreadId>,
    /// Where it stands between the two.
    pub state: State,
    /// Everything the two have said about it, oldest first. The first step
    /// is always the asking.
    pub exchange: Vec<Step>,
    /// How many times it has been answered: 0 until the first answer, and
    /// one more each time the answer is changed.
    pub answers: u32,
    /// Which answer the threads were told of, and by which computer.
    /// `None` until a computer takes that on.
    pub told: Option<Told>,
    /// Goes up by one with every move. A move names the version it was
    /// made against, so two moves cannot overwrite each other.
    pub version: u64,
    /// When it was asked.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// Where a question stands between the two. In JSON it is an object tagged
/// by `state`, for example `{"state":"asked"}` or
/// `{"state":"answered","answer":{...}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum State {
    /// Asked, and waiting for whoever is asked to answer.
    Asked,
    /// Whoever is asked asked something back. It waits for the asker to
    /// reply.
    Clarifying,
    /// Answered. Whoever answered can still change the answer.
    Answered {
        /// The answer in force.
        answer: Answer,
    },
    /// Taken back by the asker. Final.
    Withdrawn,
}

impl State {
    /// The words shown to people, on the pill beside a question.
    pub fn label(&self) -> &'static str {
        match self {
            State::Asked => "Asked",
            State::Clarifying => "Asked back",
            State::Answered { .. } => "Answered",
            State::Withdrawn => "Withdrawn",
        }
    }

    /// The state inside a sentence, as in "the question is answered".
    pub fn in_words(&self) -> &'static str {
        match self {
            Self::Asked => "waiting for an answer",
            Self::Clarifying => "waiting for a reply to what was asked back",
            Self::Answered { .. } => "answered",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// The answer to a question: one of its choices, the answerer's own words,
/// or a choice with a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// The choice picked, as its place in the question's `choices`: 0 for
    /// the first. `None` for an answer in the answerer's own words.
    pub choice: Option<u32>,
    /// The answer in the answerer's own words, or a note beside the choice
    /// picked. `None` for a choice alone.
    pub text: Option<String>,
    /// Who answered.
    pub by: Login,
    /// When they answered.
    pub at: DateTime<Utc>,
}

impl Answer {
    /// The choice picked, in the words the question offers it in.
    pub fn choice_text<'a>(&self, choices: &'a [String]) -> Option<&'a str> {
        let at = usize::try_from(self.choice?).ok()?;
        choices.get(at).map(String::as_str)
    }

    /// The answer on one line: the choice, the words, or the choice with
    /// its note after a colon.
    pub fn describe(&self, choices: &[String]) -> String {
        match (self.choice_text(choices), self.text.as_deref()) {
            (Some(choice), Some(note)) => format!("{choice}: {note}"),
            (Some(choice), None) => choice.to_owned(),
            (None, Some(text)) => text.to_owned(),
            (None, None) => String::new(),
        }
    }
}

/// Which answer the threads of a question were told of. A computer of the
/// asker takes an answer before it sends anything, so two computers never
/// both send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    /// The answer the threads are told of: the question's `answers` count
    /// when it was taken.
    pub answer: u32,
    /// The computer that took it.
    pub by: DeviceId,
    /// When it took it.
    pub at: DateTime<Utc>,
    /// What was told before this, kept so that a computer whose sending
    /// failed can give the answer back to be tried again.
    pub before: Option<ToldBefore>,
}

/// An earlier telling, as [`Told`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToldBefore {
    /// The answer the threads were told of then.
    pub answer: u32,
    /// The computer that told them.
    pub by: DeviceId,
    /// When it took that answer.
    pub at: DateTime<Utc>,
}

/// One thing either of the two said or did, kept in the exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// What was done.
    pub kind: StepKind,
    /// Who did it.
    pub by: Login,
    /// When it was done.
    pub at: DateTime<Utc>,
    /// The choice an answer picked, as its place in `choices`: 0 for the
    /// first. `None` for every other step.
    pub choice: Option<u32>,
    /// What they wrote: an answer in their own words, a note beside a
    /// choice, what was asked back, a reply, added context or a reason.
    pub text: Option<String>,
}

/// What a step of the exchange was.
// No doc comments on the variants: see `Level`. Each is the record of the
// move of the same name in `moves::Move`; `Asked` is the asking itself.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Asked,
    Answered,
    AskedBack,
    Clarified,
    Context,
    Withdrawn,
}

/// A question as it is asked: what the asker knows, and nothing a store
/// gives (the id, who asked, the state, the times).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewQuestion {
    /// The question, as one line that ends in a question mark.
    pub question: String,
    /// What whoever is asked needs to know to answer. May be left out.
    #[serde(default)]
    pub context: String,
    /// Who is asked: a person, or a team, whose lead it then goes to.
    pub asked_of: NewParty,
    /// Short answers to pick from, such as "Yes" and "No". At most eight,
    /// each one line. Leave it out for an answer in their own words.
    #[serde(default)]
    pub choices: Vec<String>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
    /// What waits on the answer: roadmap epics, issues, pull requests and
    /// decisions.
    #[serde(default)]
    pub blocks: Vec<About>,
    /// The T3 Code threads to tell when it is answered. At most five.
    #[serde(default)]
    pub threads: Vec<ThreadId>,
}

/// What a store looked up for a new question before it asks whether the
/// question is good: the team it is for, when it names one and the store
/// has it.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilingContext<'a> {
    /// The team the question is for, when the store has it.
    pub team: Option<&'a Team>,
}

impl NewQuestion {
    /// Everything wrong with the new question, not only the first thing:
    /// it must be one line that ends in a question mark, be for someone
    /// other than `by`, name a team the register has, and offer choices and
    /// threads that are well formed and not listed twice.
    pub fn problems(&self, by: &Login, context: &FilingContext<'_>) -> Vec<Problem> {
        let mut problems = Problems::default();

        problems.question("question", &self.question);
        problems.at_most(
            "context",
            "The context",
            &self.context,
            MAX_QUESTION_TEXT_CHARS,
        );

        match (&self.asked_of, context.team) {
            (NewParty::Person { login }, _) if login == by => {
                problems.add(
                    "askedOf",
                    "A question is for someone else. Name another person or a team.",
                );
            }
            (NewParty::Person { .. }, _) => {}
            (NewParty::Team { team }, Some(found)) if &found.name == team => {
                if &found.lead == by {
                    problems.add(
                        "askedOf",
                        format!(
                            "You answer for the {team} team yourself. Name the person you are \
                             asking."
                        ),
                    );
                }
            }
            (NewParty::Team { team }, _) => {
                problems.add("askedOf", format!("There is no team named {team}."));
            }
        }

        problems.count(
            "choices",
            "answers to pick from",
            self.choices.len(),
            MAX_QUESTION_CHOICES,
        );
        for (index, choice) in self.choices.iter().enumerate() {
            let field = format!("choices[{index}]");
            let text = choice.trim();
            if text.is_empty() {
                problems.add(&field, "The answer to pick is empty.");
                continue;
            }
            if text.contains('\n') {
                problems.add(&field, "An answer to pick must be one line.");
            }
            problems.at_most(
                &field,
                "The answer to pick",
                text,
                MAX_QUESTION_CHOICE_CHARS,
            );
            let twice = self.choices[..index]
                .iter()
                .any(|earlier| earlier.trim().to_lowercase() == text.to_lowercase());
            if twice {
                problems.add(&field, format!("\"{text}\" is listed twice."));
            }
        }

        About::check_list(
            &self.blocks,
            "blocks",
            "things that wait on it",
            MAX_EXPECTATION_ABOUT,
            &mut problems,
        );

        problems.count(
            "threads",
            "threads to tell",
            self.threads.len(),
            MAX_QUESTION_THREADS,
        );
        for (index, thread) in self.threads.iter().enumerate() {
            if self.threads[..index].contains(thread) {
                problems.add(
                    format!("threads[{index}]"),
                    format!("Thread {thread} is listed twice."),
                );
            }
        }

        problems.into_vec()
    }
}

impl Question {
    /// Makes the stored question from a new one asked by `by`.
    ///
    /// It starts as asked at version 1, with the asking as the first step
    /// of its exchange. A question for a team is addressed to the team's
    /// lead. Every problem is returned, not only the first.
    pub fn from_filing(
        filing: NewQuestion,
        id: QuestionId,
        by: Login,
        context: &FilingContext<'_>,
        now: DateTime<Utc>,
    ) -> Result<Question, Vec<Problem>> {
        let problems = filing.problems(&by, context);
        if !problems.is_empty() {
            return Err(problems);
        }
        let asked_of = match (filing.asked_of, context.team) {
            (NewParty::Person { login }, _) => Party::Person { login },
            (NewParty::Team { team }, Some(found)) => Party::Team {
                team,
                answers: found.lead.clone(),
            },
            // `problems` has already refused a team the store does not have.
            (NewParty::Team { team }, None) => {
                return Err(vec![Problem::new(
                    "askedOf",
                    format!("There is no team named {team}."),
                )]);
            }
        };
        Ok(Question {
            id,
            question: filing.question.trim().to_owned(),
            context: filing.context.trim().to_owned(),
            asked_by: by.clone(),
            asked_of,
            choices: filing
                .choices
                .iter()
                .map(|choice| choice.trim().to_owned())
                .collect(),
            project: filing.project,
            blocks: filing.blocks,
            threads: filing.threads,
            state: State::Asked,
            exchange: vec![Step {
                kind: StepKind::Asked,
                by,
                at: now,
                choice: None,
                text: None,
            }],
            answers: 0,
            told: None,
            version: 1,
            created_at: now,
            updated_at: now,
        })
    }

    /// True while the question still waits on one of the two: asked, or
    /// asked back. An answered question is not open, though its answer can
    /// still be changed.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Asked | State::Clarifying)
    }

    /// When it stopped being open: its first answer, or its withdrawal.
    /// Neither is ever undone, so a changed answer leaves this as it was.
    /// `None` while it is open.
    pub fn closed_at(&self) -> Option<DateTime<Utc>> {
        if self.is_open() {
            return None;
        }
        let closing = self
            .exchange
            .iter()
            .find(|step| matches!(step.kind, StepKind::Answered | StepKind::Withdrawn));
        Some(closing.map_or(self.updated_at, |step| step.at))
    }

    /// The answer in force, once there is one.
    pub fn answer(&self) -> Option<&Answer> {
        match &self.state {
            State::Answered { answer } => Some(answer),
            State::Asked | State::Clarifying | State::Withdrawn => None,
        }
    }

    /// Whose answer it waits on, when it waits on one: whoever is asked
    /// while it is asked, the asker after something was asked back.
    pub fn waits_on(&self) -> Option<&Login> {
        match self.state {
            State::Asked => Some(self.asked_of.answers()),
            State::Clarifying => Some(&self.asked_by),
            State::Answered { .. } | State::Withdrawn => None,
        }
    }

    /// Since when it has waited on [`Question::waits_on`]: the time of the
    /// last step that passed it on. Context the asker adds later does not
    /// start the wait again.
    pub fn waiting_since(&self) -> DateTime<Utc> {
        self.exchange
            .iter()
            .rev()
            .find(|step| step.kind != StepKind::Context)
            .map_or(self.created_at, |step| step.at)
    }

    /// True when it waits on someone's answer and has for longer than
    /// [`QUESTION_RESPONSE_DAYS`].
    pub fn response_overdue(&self, now: DateTime<Utc>) -> bool {
        self.waits_on().is_some()
            && (now - self.waiting_since()).num_days() >= QUESTION_RESPONSE_DAYS
    }

    /// True when `who` should see it among what needs them: it waits on
    /// their answer. The time plays no part yet; it is a parameter so that
    /// a store asks this the way it asks an expectation.
    pub fn is_critical_for(&self, who: &Login, _now: DateTime<Utc>) -> bool {
        self.waits_on() == Some(who)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;
    use crate::testing::login;

    /// Noon UTC on that day.
    pub(crate) fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap()
    }

    pub(crate) fn id(number: u64) -> QuestionId {
        QuestionId::numbered(number)
    }

    /// A yes or no question for the person `of`.
    pub(crate) fn filing(of: &str) -> NewQuestion {
        NewQuestion {
            question: "Are we using ML-DSA-44 for voting keys?".to_owned(),
            context: String::new(),
            asked_of: NewParty::Person { login: login(of) },
            choices: vec!["Yes".to_owned(), "No".to_owned()],
            project: None,
            blocks: Vec::new(),
            threads: Vec::new(),
        }
    }

    /// `Q-<number>`, asked by `by` of the person `of` at noon on
    /// 2026-12-17, with the choices Yes and No.
    pub(crate) fn question(number: u64, by: &str, of: &str) -> Question {
        Question::from_filing(
            filing(of),
            id(number),
            login(by),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::{filing, id, noon, question};
    use super::*;
    use crate::ids::TeamName;
    use crate::testing::{login, repo, thread};

    fn fields(problems: &[Problem]) -> Vec<&str> {
        problems.iter().map(|p| p.field.as_str()).collect()
    }

    fn team(name: &str, lead: &str) -> Team {
        Team {
            name: TeamName::parse(name).unwrap(),
            title: name.to_owned(),
            lead: login(lead),
            members: Vec::new(),
        }
    }

    #[test]
    fn should_start_asked_with_the_asking_as_its_first_step() {
        let made = question(3, "sam", "petra");
        assert_eq!(made.id.as_str(), "Q-3");
        assert_eq!(made.state, State::Asked);
        assert_eq!(made.version, 1);
        assert_eq!(made.answers, 0);
        assert_eq!(made.told, None);
        assert_eq!(made.choices, ["Yes", "No"]);
        assert_eq!(made.exchange.len(), 1);
        assert_eq!(made.exchange[0].kind, StepKind::Asked);
        assert_eq!(made.exchange[0].by, login("sam"));
        assert_eq!(made.waits_on(), Some(&login("petra")));
        assert!(made.is_open());
        assert_eq!(made.answer(), None);
    }

    #[test]
    fn should_trim_what_was_typed() {
        let mut typed = filing("petra");
        typed.question = "  Are we using ML-DSA-44 for voting keys?  ".to_owned();
        typed.context = "  The wallet team asks.\n".to_owned();
        typed.choices = vec![" Yes ".to_owned(), "No".to_owned()];
        let made = Question::from_filing(
            typed,
            id(1),
            login("sam"),
            &FilingContext::default(),
            noon(2026, 12, 17),
        )
        .unwrap();
        assert_eq!(made.question, "Are we using ML-DSA-44 for voting keys?");
        assert_eq!(made.context, "The wallet team asks.");
        assert_eq!(made.choices, ["Yes", "No"]);
    }

    #[test]
    fn should_address_a_team_question_to_its_lead() {
        let mobile = team("mobile", "bruno");
        let mut for_team = filing("bruno");
        for_team.asked_of = NewParty::Team {
            team: mobile.name.clone(),
        };
        let context = FilingContext {
            team: Some(&mobile),
        };
        let made =
            Question::from_filing(for_team, id(1), login("sam"), &context, noon(2026, 12, 17))
                .unwrap();
        assert_eq!(made.asked_of.answers(), &login("bruno"));
        assert_eq!(made.asked_of.describe(), "the mobile team (bruno)");
        assert_eq!(made.waits_on(), Some(&login("bruno")));
    }

    #[test]
    fn should_refuse_a_new_question_and_name_every_problem() {
        let mut bad = filing("sam");
        bad.question = "Use ML-DSA-44".to_owned();
        bad.context = "x".repeat(MAX_QUESTION_TEXT_CHARS + 1);
        bad.choices = vec![
            "Yes".to_owned(),
            " ".to_owned(),
            "yes".to_owned(),
            "No\nreally".to_owned(),
            "x".repeat(MAX_QUESTION_CHOICE_CHARS + 1),
        ];
        bad.blocks = vec![
            About::Issue {
                repo: repo("dashpay/platform"),
                number: 0,
            },
            About::PullRequest {
                repo: repo("dashpay/platform"),
                number: 7,
            },
            About::PullRequest {
                repo: repo("DashPay/Platform"),
                number: 7,
            },
        ];
        bad.threads = vec![thread("thr_1"), thread("thr_1")];
        let problems = bad.problems(&login("Sam"), &FilingContext::default());
        assert_eq!(
            fields(&problems),
            [
                "question",
                "context",
                "askedOf",
                "choices[1]",
                "choices[2]",
                "choices[3]",
                "choices[4]",
                "blocks[0].number",
                "blocks[2]",
                "threads[1]",
            ]
        );
        assert_eq!(
            problems[0].message,
            "The question must end in a question mark."
        );
        assert_eq!(
            problems[2].message,
            "A question is for someone else. Name another person or a team."
        );
        assert_eq!(problems[4].message, "\"yes\" is listed twice.");
        assert_eq!(problems[9].message, "Thread thr_1 is listed twice.");
    }

    #[test]
    fn should_hold_a_question_to_what_a_decisions_question_is_held_to() {
        let context = FilingContext::default();
        let sam = login("sam");
        let mut asked = filing("petra");
        asked.question = " ".to_owned();
        assert_eq!(
            asked.problems(&sam, &context)[0].message,
            "The question is empty."
        );
        asked.question = "Is it\nthis one?".to_owned();
        assert_eq!(
            asked.problems(&sam, &context)[0].message,
            "The question must be one line."
        );
        asked.question = format!("{}?", "x".repeat(300));
        assert_eq!(
            asked.problems(&sam, &context)[0].message,
            "The question is 301 characters long; the most is 300."
        );
    }

    #[test]
    fn should_take_at_most_eight_choices_and_five_threads() {
        let context = FilingContext::default();
        let mut many = filing("petra");
        many.choices = (1..=9).map(|n| format!("Answer {n}")).collect();
        many.threads = (1..=6).map(|n| thread(&format!("thr_{n}"))).collect();
        let problems = many.problems(&login("sam"), &context);
        assert_eq!(fields(&problems), ["choices", "threads"]);
        assert_eq!(
            problems[0].message,
            "There are 9 answers to pick from; the most is 8."
        );
        assert_eq!(
            problems[1].message,
            "There are 6 threads to tell; the most is 5."
        );
        many.choices.truncate(8);
        many.threads.truncate(5);
        assert!(many.problems(&login("sam"), &context).is_empty());
        // No choices at all is a question answered in their own words.
        many.choices.clear();
        assert!(many.problems(&login("sam"), &context).is_empty());
    }

    #[test]
    fn should_refuse_a_team_the_register_does_not_have_and_one_the_asker_leads() {
        let mobile = team("mobile", "bruno");
        let mut for_team = filing("bruno");
        for_team.asked_of = NewParty::Team {
            team: TeamName::parse("core").unwrap(),
        };
        let with_mobile = FilingContext {
            team: Some(&mobile),
        };
        assert_eq!(
            for_team.problems(&login("sam"), &with_mobile)[0].message,
            "There is no team named core."
        );
        for_team.asked_of = NewParty::Team {
            team: mobile.name.clone(),
        };
        assert!(for_team.problems(&login("sam"), &with_mobile).is_empty());
        assert_eq!(
            for_team.problems(&login("bruno"), &with_mobile)[0].message,
            "You answer for the mobile team yourself. Name the person you are asking."
        );
        // Without the team handed in, making the record is refused too.
        assert!(
            Question::from_filing(
                for_team,
                id(1),
                login("sam"),
                &FilingContext::default(),
                noon(2026, 12, 17),
            )
            .is_err()
        );
    }

    #[test]
    fn should_wait_on_whoever_is_asked_and_be_overdue_after_two_days() {
        let made = question(1, "sam", "petra");
        let asked = noon(2026, 12, 17);
        assert!(made.is_critical_for(&login("petra"), asked));
        assert!(made.is_critical_for(&login("Petra"), asked));
        assert!(!made.is_critical_for(&login("sam"), asked));
        assert!(!made.response_overdue(noon(2026, 12, 18)));
        assert!(made.response_overdue(noon(2026, 12, 19)));
        assert_eq!(made.waiting_since(), asked);
    }

    #[test]
    fn should_describe_an_answer_by_its_choice_and_its_words() {
        let choices = vec!["Yes".to_owned(), "No".to_owned()];
        let answer = |choice, text: Option<&str>| Answer {
            choice,
            text: text.map(str::to_owned),
            by: login("petra"),
            at: noon(2026, 12, 18),
        };
        assert_eq!(answer(Some(0), None).describe(&choices), "Yes");
        assert_eq!(
            answer(Some(1), Some("Falcon is smaller.")).describe(&choices),
            "No: Falcon is smaller."
        );
        assert_eq!(
            answer(None, Some("Only for masternodes.")).describe(&choices),
            "Only for masternodes."
        );
        // A choice the question does not have names nothing.
        assert_eq!(answer(Some(9), None).choice_text(&choices), None);
    }

    #[test]
    fn should_say_each_state_in_words() {
        let answered = State::Answered {
            answer: Answer {
                choice: Some(0),
                text: None,
                by: login("petra"),
                at: noon(2026, 12, 18),
            },
        };
        let labels: Vec<&str> = [State::Asked, State::Clarifying, answered, State::Withdrawn]
            .iter()
            .map(State::label)
            .collect();
        assert_eq!(labels, ["Asked", "Asked back", "Answered", "Withdrawn"]);
        assert_eq!(
            State::Clarifying.in_words(),
            "waiting for a reply to what was asked back"
        );
    }
}
