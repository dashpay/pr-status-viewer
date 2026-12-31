//! Deciding together: a decision whose decider involved colleagues.
//!
//! The decider and the colleagues are its *parties*. Each records a choice
//! of their own, which runs nothing and which they may change, until one of
//! them makes the final decision:
//!
//! - When every party has chosen and they all chose the same, any party may
//!   make it final.
//! - As soon as two of them chose differently, it is a deadlock, also while
//!   somebody has not chosen: a colleague who never answers must not be able
//!   to hold it up. A party can then ask for an override, which makes one of the chosen options final over the
//!   others. It takes a grading that is not out of date and that picked that
//!   option, and the agreement of enough people of the override group
//!   ([`Person::overrides`]): [`OVERRIDE_NEEDS`], or
//!   [`OVERRIDE_NEEDS_FOR_CTO`] when the CTO ([`Person::cto`]) is a party and
//!   did not choose that option. Neither whoever asks nor a party it goes
//!   against counts as one of them: that party can change their choice.
//!
//! What was agreed to is what final means, so an override that was asked for
//! is dropped, with the agreements it had, when a choice, the parties, an
//! option, the question, who can read it, or the grader's pick changes
//! ([`Decision::settle_together`], which every edit goes through).
//!
//! [`Decision::decide_together`] is the one way any of this changes. Where a
//! decision stands ([`Decision::together_state`]) is worked out, never
//! stored. A decision without colleagues has none of it
//! ([`Decision::together`] is `None`) and is answered by its decider alone
//! ([`Decision::record_outcome`]).

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::api::Person;
use crate::decision::{Decision, DecisionOption};
use crate::edit::RuleError;
use crate::ids::{Login, OptionId, StoreKind};
use crate::importance::Register;
use crate::limits::{
    MAX_COLLEAGUES, MAX_NOTE_CHARS, MAX_OPTION_TEXT_CHARS, OVERRIDE_NEEDS, OVERRIDE_NEEDS_FOR_CTO,
};
use crate::outcome::{Answer, Outcome};
use crate::status::{Status, StatusKind};
use crate::validate::{Problem, Problems, answer_problems};

/// The colleagues who decide with the decider, and what each party chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Together {
    /// Who was involved, in the order they were. Never empty, and never
    /// the decider.
    pub colleagues: Vec<Colleague>,
    /// What each party chose, one entry a party, in the order they first
    /// chose.
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// The override that was asked for, when one was and nothing it rests
    /// on has changed since. On an answered decision, the one that made
    /// it final.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_asked: Option<OverrideAsked>,
    /// When the question, why it matters or an option last changed, or when
    /// the first colleague was involved if nothing did since. A grading from
    /// before that may not have read what the parties are choosing from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_changed_at: Option<DateTime<Utc>>,
}

/// Someone the decider involved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Colleague {
    /// Their GitHub login.
    pub login: Login,
    /// When they were involved.
    pub involved_at: DateTime<Utc>,
}

/// What one party would decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// Whose choice it is.
    pub by: Login,
    /// The option they chose, or an answer in their own words.
    pub answer: Answer,
    /// Why, when they said.
    pub note: Option<String>,
    /// When they made it, or last changed it.
    pub at: DateTime<Utc>,
}

/// A request to make one of the chosen options final over the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OverrideAsked {
    /// The option it would make final: the grader's pick, and the choice of
    /// at least one party.
    pub option: OptionId,
    /// The party who asked. They do not count among those who agree.
    pub by: Login,
    /// Why, in their words.
    pub reason: String,
    /// When.
    pub at: DateTime<Utc>,
    /// How many of `asked` have to agree.
    pub needs: u8,
    /// Who may agree: the override group as it was then, without whoever
    /// asked, the parties it goes against, and anyone who may not read the
    /// decision.
    pub asked: Vec<Login>,
    /// What those who answered said.
    #[serde(default)]
    pub answers: Vec<OverrideAnswer>,
}

/// What one person of the override group said to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OverrideAnswer {
    /// Who.
    pub by: Login,
    /// True when they agree to the override.
    pub agrees: bool,
    /// Why, when they said.
    pub note: Option<String>,
    /// When.
    pub at: DateTime<Utc>,
}

/// Where a decision that is taken together stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TogetherState {
    /// Not every party has chosen, and those who have chose the same.
    Waiting,
    /// Every party chose the same. Any of them can make it final.
    Agreed,
    /// Two parties chose differently.
    Deadlock,
    /// A deadlock, with an override asked for that still needs people to
    /// agree.
    OverrideAsked,
    /// A deadlock, with an override that enough people agreed to. Any
    /// party can make it final.
    OverrideAgreed,
}

impl TogetherState {
    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            TogetherState::Waiting => "Waiting for a choice",
            TogetherState::Agreed => "Everyone agrees",
            TogetherState::Deadlock => "Deadlock",
            TogetherState::OverrideAsked => "Override asked for",
            TogetherState::OverrideAgreed => "Override agreed",
        }
    }

    /// True when a party can make the final decision now.
    pub fn is_ready(self) -> bool {
        matches!(self, TogetherState::Agreed | TogetherState::OverrideAgreed)
    }
}

/// One step of deciding together. In JSON it is tagged by `step`:
/// `{"step":"choose","answer":{"kind":"option","option":"B"},"note":null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "step",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TogetherStep {
    /// Involve a colleague. Only the decider may.
    Involve {
        /// Their GitHub login.
        login: Login,
    },
    /// Take a colleague out again. Only the decider may, and only one who
    /// has not chosen: nobody is taken out for disagreeing.
    Remove {
        /// Their GitHub login.
        login: Login,
    },
    /// Record the caller's own choice, or change it.
    Choose {
        /// An option, or an answer in their own words.
        answer: Answer,
        /// Why.
        #[serde(default)]
        note: Option<String>,
    },
    /// Ask the override group to make one option final.
    AskOverride {
        /// The option.
        option: OptionId,
        /// Why.
        reason: String,
    },
    /// Agree to the override that was asked for, or refuse it.
    AnswerOverride {
        /// True to agree.
        agrees: bool,
        /// Why.
        #[serde(default)]
        note: Option<String>,
    },
    /// Make the final decision: what every party chose, or the override
    /// that was agreed to.
    MakeFinal {
        /// A note that goes with the answer.
        #[serde(default)]
        note: Option<String>,
    },
}

/// Why a step was refused, or an edit that would get around deciding
/// together.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TogetherError {
    /// A local decision is on one person's computer.
    #[error(
        "a local decision is on one computer only, so nobody else can choose. Change who can read it first"
    )]
    Local,
    /// It is not waiting for its answer.
    #[error("the decision is \"{status}\", so nothing can be chosen now")]
    NotWaiting {
        /// The status it has.
        status: StatusKind,
    },
    /// Nobody was involved.
    #[error("no colleague is involved in this decision, so its decider answers it alone")]
    NobodyInvolved,
    /// One person's answer to a decision taken together.
    #[error(
        "this is decided together with {colleagues}, so one answer is not final. Record your choice and make the final decision together. An app that does not offer that is too old: update it"
    )]
    NotAlone {
        /// The colleagues, in words.
        colleagues: String,
    },
    /// The caller is no party.
    #[error("only {parties} decide this")]
    NotAParty {
        /// The parties, in words.
        parties: String,
    },
    /// They chose already, so they stay.
    #[error("{who} has already chosen, so they cannot be taken out")]
    HasChosen {
        /// The colleague.
        who: Login,
    },
    /// Not every party has chosen.
    #[error("it still waits for the choice of {who}")]
    StillWaiting {
        /// Who has not, in words.
        who: String,
    },
    /// The parties chose differently.
    #[error(
        "it is a deadlock: not everyone chose the same. Someone changes their choice, or the override group agrees to an override"
    )]
    Deadlock,
    /// There is nothing to override.
    #[error("there is no deadlock, so there is nothing to override")]
    NoDeadlock,
    /// An override is being asked for already.
    #[error("{by} has already asked for an override, and it still waits for answers")]
    AlreadyAsked {
        /// Who asked.
        by: Login,
    },
    /// Nobody asked for an override, or it was dropped.
    #[error("no override is asked for now")]
    NoOverride,
    /// Involving somebody, or taking them out, would drop the override that
    /// was asked for.
    #[error("an override is asked for, so nobody can be involved or taken out until it is settled")]
    OverrideComesFirst,
    /// Nobody chose the option.
    #[error("nobody chose option {option}, so it cannot win a deadlock")]
    NotChosen {
        /// The option.
        option: OptionId,
    },
    /// An override needs a grading.
    #[error("an override needs a grading that picks the option, and there is none. Ask for one")]
    NotGraded,
    /// The grading is from before something it rests on changed.
    #[error("the grading may be out of date, so it cannot support an override. Ask for another")]
    GradingIsStale,
    /// A choice in somebody's own words, which no grading reads.
    #[error(
        "{by} answered in their own words, which the grader has not weighed. Add those words as an option and ask for another grading"
    )]
    WordsNotWeighed {
        /// Whose words.
        by: Login,
    },
    /// The grader picked something else.
    #[error(
        "the grader picked option {picked}, not {asked}, so an override cannot make {asked} final"
    )]
    GraderPicked {
        /// What it picked.
        picked: OptionId,
        /// What was asked for.
        asked: OptionId,
    },
    /// Not enough people could agree.
    #[error(
        "this override needs {needs} people of the override group to agree, and only {can} can: not you, nor anyone it goes against. An admin says who is in the group, in Settings"
    )]
    TooFewPeople {
        /// How many are needed.
        needs: u8,
        /// How many there are.
        can: usize,
    },
    /// The caller was not asked.
    #[error("only {asked} can answer this override")]
    NotAsked {
        /// Who was asked, in words.
        asked: String,
    },
    /// The words someone chose by.
    #[error(
        "{by} chose option {option} as it is, so it cannot be changed. Add another option instead"
    )]
    OptionIsChosen {
        /// The option.
        option: OptionId,
        /// Who chose it.
        by: Login,
    },
    /// The question someone answered.
    #[error("{by} has already chosen an answer to this question, so it cannot be changed")]
    QuestionIsAnswered {
        /// Who has.
        by: Login,
    },
    /// The decider cannot step out.
    #[error(
        "colleagues are involved, so the decision cannot be handed to someone else. Involve them instead"
    )]
    CannotHandOver,
    /// It cannot leave where the colleagues can reach it.
    #[error("colleagues are involved, so the decision cannot be taken off the team's register")]
    CannotKeepLocally,
    /// An agent closes nothing for several people.
    #[error("colleagues are involved in this decision, so an agent cannot close it")]
    NotForAnAgent,
}

/// Names in a sentence: "ana", "ana and bob", "ana, bob and eve".
pub fn names<'l>(who: impl IntoIterator<Item = &'l Login>) -> String {
    let all: Vec<&str> = who.into_iter().map(Login::as_str).collect();
    match all.split_last() {
        None => "nobody".to_owned(),
        Some((only, [])) => (*only).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

impl Together {
    /// What `who` chose, if they did.
    pub fn choice_of(&self, who: &Login) -> Option<&Choice> {
        self.choices.iter().find(|choice| &choice.by == who)
    }

    /// True when `who` is one of the colleagues.
    pub fn involves(&self, who: &Login) -> bool {
        self.colleagues
            .iter()
            .any(|colleague| &colleague.login == who)
    }
}

impl OverrideAsked {
    /// Who agreed.
    pub fn agreed(&self) -> impl Iterator<Item = &Login> {
        self.answers
            .iter()
            .filter(|answer| answer.agrees)
            .map(|answer| &answer.by)
    }

    /// Who was asked and has not answered.
    pub fn unanswered(&self) -> impl Iterator<Item = &Login> {
        self.asked
            .iter()
            .filter(|who| !self.answers.iter().any(|answer| &answer.by == *who))
    }

    /// True once enough people agreed.
    pub fn is_agreed(&self) -> bool {
        self.agreed().count() >= usize::from(self.needs)
    }

    /// True when so many refused that enough can no longer agree. Another
    /// can then be asked for.
    pub fn is_refused(&self) -> bool {
        self.agreed().count() + self.unanswered().count() < usize::from(self.needs)
    }
}

/// True when an option that both lists hold reads differently, or one is
/// gone. An option that was added changes no text a grading read.
fn texts_differ(before: &[DecisionOption], after: &[DecisionOption]) -> bool {
    before
        .iter()
        .any(|old| after.iter().find(|new| new.id == old.id) != Some(old))
}

fn kept_note(note: Option<&str>) -> Option<String> {
    note.map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_owned)
}

impl Decision {
    /// Everyone who decides: the decider first, then the colleagues.
    pub fn parties(&self) -> Vec<&Login> {
        let colleagues = self
            .together
            .iter()
            .flat_map(|together| together.colleagues.iter().map(|one| &one.login));
        std::iter::once(&self.decider).chain(colleagues).collect()
    }

    /// True when `who` is the decider or a colleague who was involved.
    pub fn is_party(&self, who: &Login) -> bool {
        self.is_decider(who)
            || self
                .together
                .as_ref()
                .is_some_and(|together| together.involves(who))
    }

    /// The parties who have not chosen.
    pub fn still_to_choose(&self) -> Vec<&Login> {
        let Some(together) = &self.together else {
            return Vec::new();
        };
        self.parties()
            .into_iter()
            .filter(|party| together.choice_of(party).is_none())
            .collect()
    }

    /// The parties whose choice is not `answer`.
    pub fn chose_otherwise(&self, answer: &Answer) -> Vec<&Login> {
        self.together
            .iter()
            .flat_map(|together| &together.choices)
            .filter(|choice| &choice.answer != answer)
            .map(|choice| &choice.by)
            .collect()
    }

    /// The parties an override to `option` goes against: everyone who did
    /// not choose it, those who have not chosen at all among them.
    pub fn overruled_by(&self, option: &OptionId) -> Vec<&Login> {
        let Some(together) = &self.together else {
            return Vec::new();
        };
        let wins = Answer::option(option.clone());
        self.parties()
            .into_iter()
            .filter(|party| {
                together
                    .choice_of(party)
                    .is_none_or(|choice| choice.answer != wins)
            })
            .collect()
    }

    /// Where deciding together stands, or `None` when no colleague is
    /// involved or the decision does not wait for its answer.
    /// `grading_holds` is false when the grading is out of date for a
    /// reason only a register can see (an answer to a linked decision).
    ///
    /// The same option is the same choice. So are the same words, exactly:
    /// that is what choosing "the same as" somebody records. Anything else
    /// in people's own words is not agreement, because nobody has said it is.
    pub fn together_state(&self, grading_holds: bool) -> Option<TogetherState> {
        let together = self.together.as_ref()?;
        if self.status != Status::NeedsYou {
            return None;
        }
        let mut answers = together.choices.iter().map(|choice| &choice.answer);
        let first = answers.next();
        if answers.all(|answer| Some(answer) == first) {
            return Some(if self.still_to_choose().is_empty() {
                TogetherState::Agreed
            } else {
                TogetherState::Waiting
            });
        }
        Some(match &together.override_asked {
            Some(asked) if grading_holds && self.check_grading_for(&asked.option).is_ok() => {
                if asked.is_agreed() {
                    TogetherState::OverrideAgreed
                } else if asked.is_refused() {
                    TogetherState::Deadlock
                } else {
                    TogetherState::OverrideAsked
                }
            }
            _ => TogetherState::Deadlock,
        })
    }

    /// The answer that making the final decision would record in `state`.
    pub fn final_answer(&self, state: TogetherState) -> Option<Answer> {
        let together = self.together.as_ref()?;
        match state {
            TogetherState::Agreed => together.choices.first().map(|one| one.answer.clone()),
            TogetherState::OverrideAgreed => together
                .override_asked
                .as_ref()
                .map(|asked| Answer::option(asked.option.clone())),
            _ => None,
        }
    }

    /// Whether the grading supports making `option` final over other
    /// choices, as far as the decision itself shows.
    pub fn check_grading_for(&self, option: &OptionId) -> Result<(), TogetherError> {
        let Some(grading) = &self.grading else {
            return Err(TogetherError::NotGraded);
        };
        let text_changed_at = self
            .together
            .as_ref()
            .and_then(|together| together.text_changed_at);
        // One that was being made while the text changed may have read the
        // text from before.
        let read_at = grading.asked_at.unwrap_or(grading.graded_at);
        if self.grading_is_stale() || text_changed_at.is_some_and(|at| at >= read_at) {
            return Err(TogetherError::GradingIsStale);
        }
        let picked = &grading.report.pick.option;
        if picked != option {
            return Err(TogetherError::GraderPicked {
                picked: picked.clone(),
                asked: option.clone(),
            });
        }
        Ok(())
    }

    /// Everything an override has to have besides people who agree: a
    /// deadlock, an option a party chose, and a grading that picks it and
    /// holds. `register` shows whether a linked decision was answered since.
    pub fn check_override(
        &self,
        option: &OptionId,
        register: &Register<'_>,
    ) -> Result<(), TogetherError> {
        let together = self
            .together
            .as_ref()
            .ok_or(TogetherError::NobodyInvolved)?;
        match self.together_state(true) {
            None => {
                return Err(TogetherError::NotWaiting {
                    status: self.status.kind(),
                });
            }
            Some(TogetherState::Waiting) => {
                return Err(TogetherError::StillWaiting {
                    who: names(self.still_to_choose()),
                });
            }
            Some(TogetherState::Agreed) => return Err(TogetherError::NoDeadlock),
            Some(_) => {}
        }
        let answer = Answer::option(option.clone());
        if !together.choices.iter().any(|one| one.answer == answer) {
            return Err(TogetherError::NotChosen {
                option: option.clone(),
            });
        }
        if let Some(choice) = together
            .choices
            .iter()
            .find(|one| !self.is_an_option(&one.answer))
        {
            return Err(TogetherError::WordsNotWeighed {
                by: choice.by.clone(),
            });
        }
        self.check_grading_for(option)?;
        if !self.grading_holds(register) {
            return Err(TogetherError::GradingIsStale);
        }
        Ok(())
    }

    /// True when a grader weighs `answer`: it is an option, or an option's
    /// "what it means" is exactly those words.
    fn is_an_option(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Option { option } => self.option(option).is_some(),
            Answer::Other { text } => self
                .options
                .iter()
                .any(|option| option.what_it_means.trim() == text.trim()),
        }
    }

    /// False when a decision this one must agree with was answered after
    /// its grading.
    pub fn grading_holds(&self, register: &Register<'_>) -> bool {
        self.grading
            .as_ref()
            .is_none_or(|grading| grading.linked_answers_since(self, register).is_empty())
    }

    /// Makes one step of deciding together, for `who`. `people` is
    /// everyone who may sign in, with what an admin said of each;
    /// `register` is the decisions around this one.
    pub fn decide_together(
        &mut self,
        step: TogetherStep,
        who: &Login,
        people: &[Person],
        register: &Register<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        if self.store() == StoreKind::Local {
            return Err(TogetherError::Local.into());
        }
        if self.status != Status::NeedsYou {
            return Err(TogetherError::NotWaiting {
                status: self.status.kind(),
            }
            .into());
        }
        match step {
            TogetherStep::Involve { login } => self.involve(login, who, people, now),
            TogetherStep::Remove { login } => self.take_out(&login, who, now),
            TogetherStep::Choose { answer, note } => self.choose(answer, note, who, now),
            TogetherStep::AskOverride { option, reason } => {
                self.ask_override(option, &reason, who, people, register, now)
            }
            TogetherStep::AnswerOverride { agrees, note } => {
                self.answer_override(agrees, note, who, people, register, now)
            }
            TogetherStep::MakeFinal { note } => self.make_final(note, who, register, now),
        }
    }

    fn require_decider(&self, who: &Login) -> Result<(), RuleError> {
        if self.is_decider(who) {
            Ok(())
        } else {
            Err(RuleError::NotTheDecider {
                decider: self.decider.clone(),
            })
        }
    }

    fn require_party(&self, who: &Login) -> Result<&Together, RuleError> {
        let together = self
            .together
            .as_ref()
            .ok_or(TogetherError::NobodyInvolved)?;
        if self.is_party(who) {
            Ok(together)
        } else {
            Err(TogetherError::NotAParty {
                parties: names(self.parties()),
            }
            .into())
        }
    }

    /// Who decides stays as it is while an override is asked for: a change
    /// would void what people agreed to, and the decider makes it alone.
    fn check_no_override_runs(&self) -> Result<(), TogetherError> {
        match self.together_state(true) {
            Some(TogetherState::OverrideAsked | TogetherState::OverrideAgreed) => {
                Err(TogetherError::OverrideComesFirst)
            }
            _ => Ok(()),
        }
    }

    fn involve(
        &mut self,
        login: Login,
        who: &Login,
        people: &[Person],
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_decider(who)?;
        let refused =
            |message: String| Err(RuleError::Invalid(vec![Problem::new("login", message)]));
        if self.is_decider(&login) {
            return refused(format!("{login} decides this already."));
        }
        if self.is_party(&login) {
            return refused(format!("{login} is involved already."));
        }
        let Some(person) = people.iter().find(|person| person.login == login) else {
            return refused(format!(
                "{login} is not on the list of people who may sign in, so could not choose."
            ));
        };
        self.check_no_override_runs()?;
        let mut changed = self.clone();
        let together = changed.together.get_or_insert_with(|| Together {
            colleagues: Vec::new(),
            choices: Vec::new(),
            override_asked: None,
            // What changed before anybody was involved is not known, so a
            // grading from before then supports no override.
            text_changed_at: Some(now),
        });
        if together.colleagues.len() >= MAX_COLLEAGUES {
            return refused(format!(
                "{MAX_COLLEAGUES} colleagues are involved already, which is the most."
            ));
        }
        together.colleagues.push(Colleague {
            // As the list of people spells it.
            login: person.login.clone(),
            involved_at: now,
        });
        self.commit(changed, now)
    }

    fn take_out(
        &mut self,
        login: &Login,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_decider(who)?;
        self.check_no_override_runs()?;
        let mut changed = self.clone();
        let Some(together) = changed
            .together
            .as_mut()
            .filter(|together| together.involves(login))
        else {
            return Err(RuleError::Invalid(vec![Problem::new(
                "login",
                format!("{login} is not involved."),
            )]));
        };
        if together.choice_of(login).is_some() {
            return Err(TogetherError::HasChosen { who: login.clone() }.into());
        }
        together.colleagues.retain(|one| &one.login != login);
        if together.colleagues.is_empty() {
            // Nobody is left to decide with: it is its decider's alone
            // again, as it was before anyone was involved.
            changed.together = None;
        }
        self.commit(changed, now)
    }

    fn choose(
        &mut self,
        answer: Answer,
        note: Option<String>,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_party(who)?;
        let mut problems = Problems::default();
        problems.extend(answer_problems(self, &answer, note.as_deref()));
        if let Answer::Other { text } = &answer {
            // Short enough to become an option, for a grader to weigh.
            problems.at_most("answer.text", "The answer", text, MAX_OPTION_TEXT_CHARS);
        }
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let choice = Choice {
            by: self
                .parties()
                .into_iter()
                .find(|party| *party == who)
                .unwrap_or(who)
                .clone(),
            answer: answer.trimmed(),
            note: kept_note(note.as_deref()),
            at: now,
        };
        let mut changed = self.clone();
        if let Some(together) = &mut changed.together {
            match together.choices.iter_mut().find(|held| &held.by == who) {
                Some(held) => *held = choice,
                None => together.choices.push(choice),
            }
        }
        self.commit(changed, now)
    }

    fn ask_override(
        &mut self,
        option: OptionId,
        reason: &str,
        who: &Login,
        people: &[Person],
        register: &Register<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_party(who)?;
        self.check_override(&option, register)?;
        let state = self.together_state(true);
        if let Some(asked) = self
            .together
            .as_ref()
            .and_then(|together| together.override_asked.as_ref())
            && matches!(
                state,
                Some(TogetherState::OverrideAsked | TogetherState::OverrideAgreed)
            )
        {
            return Err(TogetherError::AlreadyAsked {
                by: asked.by.clone(),
            }
            .into());
        }
        let reason = reason.trim();
        let mut problems = Problems::default();
        problems.text("reason", "The reason", reason, MAX_NOTE_CHARS);
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let overruled = self.overruled_by(&option);
        let over_the_cto = people
            .iter()
            .any(|person| person.cto && overruled.contains(&&person.login));
        let needs = if over_the_cto {
            OVERRIDE_NEEDS_FOR_CTO
        } else {
            OVERRIDE_NEEDS
        };
        let asked: Vec<Login> = people
            .iter()
            .filter(|person| person.overrides && &person.login != who)
            .filter(|person| !overruled.contains(&&person.login))
            .filter(|person| self.may_read(&person.login, person.dcg))
            .map(|person| person.login.clone())
            .collect();
        if asked.len() < usize::from(needs) {
            return Err(TogetherError::TooFewPeople {
                needs,
                can: asked.len(),
            }
            .into());
        }
        let mut changed = self.clone();
        if let Some(together) = &mut changed.together {
            together.override_asked = Some(OverrideAsked {
                option,
                by: who.clone(),
                reason: reason.to_owned(),
                at: now,
                needs,
                asked,
                answers: Vec::new(),
            });
        }
        self.commit(changed, now)
    }

    fn answer_override(
        &mut self,
        agrees: bool,
        note: Option<String>,
        who: &Login,
        people: &[Person],
        register: &Register<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        let mut changed = self.clone();
        let Some(asked) = changed
            .together
            .as_mut()
            .and_then(|together| together.override_asked.as_mut())
        else {
            return Err(TogetherError::NoOverride.into());
        };
        let is_in_the_group = people
            .iter()
            .any(|person| person.overrides && &person.login == who);
        if !is_in_the_group || !asked.asked.contains(who) {
            return Err(TogetherError::NotAsked {
                asked: names(&asked.asked),
            }
            .into());
        }
        // Nobody agrees to something that could not be made final.
        self.check_override(&asked.option, register)?;
        let mut problems = Problems::default();
        if let Some(note) = &note {
            problems.at_most("note", "The note", note, MAX_NOTE_CHARS);
        }
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let answer = OverrideAnswer {
            by: who.clone(),
            agrees,
            note: kept_note(note.as_deref()),
            at: now,
        };
        match asked.answers.iter_mut().find(|held| &held.by == who) {
            Some(held) => *held = answer,
            None => asked.answers.push(answer),
        }
        self.commit(changed, now)
    }

    fn make_final(
        &mut self,
        note: Option<String>,
        who: &Login,
        register: &Register<'_>,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_party(who)?;
        let state = self.together_state(self.grading_holds(register));
        let Some(answer) = state.and_then(|state| self.final_answer(state)) else {
            return Err(if state == Some(TogetherState::Waiting) {
                TogetherError::StillWaiting {
                    who: names(self.still_to_choose()),
                }
            } else {
                TogetherError::Deadlock
            }
            .into());
        };
        let problems = answer_problems(self, &answer, note.as_deref());
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let decided_by = self
            .parties()
            .into_iter()
            .find(|party| *party == who)
            .unwrap_or(who)
            .clone();
        let mut changed = self.clone();
        changed.outcome = Some(Outcome {
            answer,
            note: kept_note(note.as_deref()),
            decided_by,
            decided_at: now,
            recorded_by_agent: None,
            trusted_grading: false,
        });
        changed.status = Status::Decided;
        self.commit(changed, now)
    }

    /// Brings what is kept about deciding together in line with an edit
    /// that turned `before` into this decision: notes that a text changed,
    /// and drops an override that was asked for when anything it rests on
    /// is different. Every edit goes through here.
    pub(crate) fn settle_together(&mut self, before: &Decision, now: DateTime<Utc>) {
        // Nothing can be voided before somebody was involved.
        let Some(held) = &before.together else {
            return;
        };
        let Some(mut together) = self.together.take() else {
            return;
        };
        if self.question != before.question
            || self.why_it_matters != before.why_it_matters
            || texts_differ(&before.options, &self.options)
        {
            together.text_changed_at = Some(now);
        }
        let answers = |of: &Together| -> Vec<(Login, Answer)> {
            of.choices
                .iter()
                .map(|choice| (choice.by.clone(), choice.answer.clone()))
                .collect()
        };
        let same_request = |a: &OverrideAsked, b: &OverrideAsked| a.at == b.at && a.by == b.by;
        if let (Some(old), Some(new)) = (&held.override_asked, &together.override_asked)
            && same_request(old, new)
        {
            let picked_otherwise = self
                .grading
                .as_ref()
                .is_none_or(|grading| grading.report.pick.option != new.option);
            if picked_otherwise
                || answers(held) != answers(&together)
                || held.colleagues != together.colleagues
                || self.options != before.options
                || self.question != before.question
                || self.visibility != before.visibility
            {
                together.override_asked = None;
            }
        }
        self.together = Some(together);
    }

    /// True when an edit that turned `before` into this decision dropped
    /// the override that was asked for.
    pub fn dropped_override_of(&self, before: &Decision) -> bool {
        let asked = |decision: &Decision| {
            decision
                .together
                .as_ref()
                .is_some_and(|together| together.override_asked.is_some())
        };
        asked(before) && !asked(self)
    }

    /// Refuses to change an option that somebody other than `who` chose:
    /// their choice was of what it says now.
    pub(crate) fn check_option_is_free(
        &self,
        option: &OptionId,
        who: &Login,
    ) -> Result<(), TogetherError> {
        let chosen = Answer::option(option.clone());
        match self
            .together
            .iter()
            .flat_map(|together| &together.choices)
            .find(|choice| choice.answer == chosen && &choice.by != who)
        {
            None => Ok(()),
            Some(choice) => Err(TogetherError::OptionIsChosen {
                option: option.clone(),
                by: choice.by.clone(),
            }),
        }
    }

    /// True when a party's choice names this option.
    pub(crate) fn choice_names(&self, option: &OptionId) -> bool {
        self.together
            .iter()
            .flat_map(|together| &together.choices)
            .any(|choice| choice.answer.option_id() == Some(option))
    }

    /// Refuses to change the question once somebody other than `who` chose
    /// an answer to it.
    pub(crate) fn check_question_is_free(&self, who: &Login) -> Result<(), TogetherError> {
        match self
            .together
            .iter()
            .flat_map(|together| &together.choices)
            .find(|choice| &choice.by != who)
        {
            None => Ok(()),
            Some(choice) => Err(TogetherError::QuestionIsAnswered {
                by: choice.by.clone(),
            }),
        }
    }

    /// Refuses to close a decision taken together without a word on why.
    /// Closing is still its decider's (or its filer's, to withdraw it),
    /// but it ends what others are deciding, or undoes what they decided,
    /// so they have to be able to read the reason. A store asks this before
    /// it withdraws or replaces one, or marks it "not a decision".
    pub fn check_close_reason(&self, reason: Option<&str>) -> Result<(), RuleError> {
        if self.together.is_none() || reason.is_some_and(|reason| !reason.trim().is_empty()) {
            return Ok(());
        }
        Err(RuleError::Invalid(vec![Problem::new(
            "reason",
            format!(
                "Say why: it is decided together with {}, and they will read it.",
                names(self.parties().into_iter().skip(1))
            ),
        )]))
    }

    /// Who the answer came from, for a sentence: the decider, or everyone
    /// who agreed, or whose choice won over whose.
    pub fn answered_by(&self) -> String {
        let (Some(_), Some(outcome)) = (&self.together, &self.outcome) else {
            return self.decider.to_string();
        };
        let against = self.chose_otherwise(&outcome.answer);
        if against.is_empty() {
            return format!("{} together", names(self.parties()));
        }
        let lost = outcome
            .answer
            .option_id()
            .map_or_else(Vec::new, |option| self.overruled_by(option));
        let with = self
            .parties()
            .into_iter()
            .filter(|party| !lost.contains(party));
        format!("{}, over {}'s choice", names(with), names(against))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::Visibility;
    use crate::edit::FieldChange;
    use crate::moving::check_keep_locally;
    use crate::status::{DeferUntil, ResumeStatus};
    use crate::testing::{at, decision, grading_for, login, option, option_id};

    /// `sam` decides and is the CTO. `ana`, `bob`, `eve` and `max` may agree
    /// to an override, and so may `sam`; `joe` may not.
    fn people() -> Vec<Person> {
        ["sam", "ana", "bob", "eve", "max", "joe", "kim"]
            .into_iter()
            .map(|name| Person {
                login: login(name),
                admin: false,
                dcg: false,
                overrides: !matches!(name, "joe" | "kim"),
                cto: name == "sam",
                added_by: None,
                added_at: at(0),
            })
            .collect()
    }

    fn waiting() -> Decision {
        let mut record = decision(1);
        record.status = Status::NeedsYou;
        record
    }

    fn step(
        record: &mut Decision,
        who: &str,
        step: TogetherStep,
        minute: i64,
    ) -> Result<(), RuleError> {
        let all = [record.clone()];
        record.decide_together(
            step,
            &login(who),
            &people(),
            &Register::new(&all),
            at(minute),
        )
    }

    fn involve(who: &str) -> TogetherStep {
        TogetherStep::Involve { login: login(who) }
    }

    fn remove(who: &str) -> TogetherStep {
        TogetherStep::Remove { login: login(who) }
    }

    fn choose(option: &str) -> TogetherStep {
        TogetherStep::Choose {
            answer: Answer::option(option_id(option)),
            note: None,
        }
    }

    fn words(text: &str) -> TogetherStep {
        TogetherStep::Choose {
            answer: Answer::Other {
                text: text.to_owned(),
            },
            note: None,
        }
    }

    fn ask(option: &str) -> TogetherStep {
        TogetherStep::AskOverride {
            option: option_id(option),
            reason: "It holds up the release.".to_owned(),
        }
    }

    fn answer(agrees: bool) -> TogetherStep {
        TogetherStep::AnswerOverride { agrees, note: None }
    }

    const FINAL: TogetherStep = TogetherStep::MakeFinal { note: None };

    fn refused(result: Result<(), RuleError>) -> TogetherError {
        match result {
            Err(RuleError::Together(error)) => error,
            other => panic!("not refused by these rules: {other:?}"),
        }
    }

    fn state(record: &Decision) -> Option<TogetherState> {
        record.together_state(true)
    }

    /// Decided by `decider` with `others`, each having chosen as named.
    fn chosen(decider: &str, picks: &[(&str, &str)]) -> Decision {
        let mut record = waiting();
        record.decider = login(decider);
        for (who, _) in picks.iter().filter(|(who, _)| *who != decider) {
            step(&mut record, decider, involve(who), 1).unwrap();
        }
        for (who, pick) in picks {
            step(&mut record, who, choose(pick), 2).unwrap();
        }
        record
    }

    /// The same, graded: the grader picks B.
    fn graded_deadlock(decider: &str, picks: &[(&str, &str)]) -> Decision {
        let mut record = chosen(decider, picks);
        let grading = grading_for(&record);
        record.accept_grading(grading, at(10)).unwrap();
        record
    }

    #[test]
    fn should_leave_a_decision_without_colleagues_as_it_was() {
        let mut record = waiting();
        assert_eq!(state(&record), None);
        assert_eq!(record.waits_on(), [&login("sam")]);
        let json = serde_json::to_value(&record).unwrap();
        assert!(json.get("together").is_none(), "{json}");
        assert_eq!(serde_json::from_value::<Decision>(json).unwrap(), record);
        for one in [choose("A"), ask("A"), FINAL] {
            assert_eq!(
                refused(step(&mut record, "sam", one, 1)),
                TogetherError::NobodyInvolved
            );
        }
        record
            .record_outcome(Answer::option(option_id("A")), None, &login("sam"), at(1))
            .unwrap();
        assert_eq!(record.outcome.as_ref().unwrap().decided_by, login("sam"));
        assert_eq!(record.answered_by(), "sam");
    }

    #[test]
    fn should_let_only_the_decider_involve_someone_who_can_choose() {
        let mut record = waiting();
        assert!(matches!(
            step(&mut record, "ana", involve("bob"), 1),
            Err(RuleError::NotTheDecider { .. })
        ));
        for nobody in ["sam", "stranger"] {
            assert!(matches!(
                step(&mut record, "sam", involve(nobody), 1),
                Err(RuleError::Invalid(_))
            ));
        }
        step(&mut record, "sam", involve("ANA"), 1).unwrap();
        // As the list of people spells it, and never twice.
        assert_eq!(record.parties(), [&login("sam"), &login("ana")]);
        assert_eq!(
            record.together.as_ref().unwrap().colleagues[0]
                .login
                .as_str(),
            "ana"
        );
        assert!(step(&mut record, "sam", involve("ana"), 1).is_err());
        assert_eq!(record.version, 2);
    }

    #[test]
    fn should_involve_nobody_in_a_local_decision_or_one_that_does_not_wait() {
        let mut local = waiting();
        local.id = crate::ids::DecisionId::local(1);
        local.visibility = Visibility::Local;
        assert_eq!(
            refused(step(&mut local, "sam", involve("ana"), 1)),
            TogetherError::Local
        );
        let mut answered = waiting();
        answered.status = Status::Decided;
        assert_eq!(
            refused(step(&mut answered, "sam", involve("ana"), 1)),
            TogetherError::NotWaiting {
                status: StatusKind::Decided
            }
        );
    }

    #[test]
    fn should_wait_for_every_party_then_let_any_of_them_make_it_final() {
        let mut record = waiting();
        step(&mut record, "sam", involve("ana"), 1).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Waiting));
        assert_eq!(record.waits_on(), [&login("sam"), &login("ana")]);
        step(&mut record, "sam", choose("B"), 2).unwrap();
        assert_eq!(record.waits_on(), [&login("ana")]);
        assert_eq!(
            refused(step(&mut record, "sam", FINAL, 3)),
            TogetherError::StillWaiting {
                who: "ana".to_owned()
            }
        );
        assert_eq!(record.status, Status::NeedsYou, "a choice answers nothing");
        step(&mut record, "ana", choose("B"), 3).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Agreed));
        assert!(matches!(
            refused(step(&mut record, "eve", FINAL, 4)),
            TogetherError::NotAParty { .. }
        ));
        step(
            &mut record,
            "ana",
            TogetherStep::MakeFinal {
                note: Some(" Go. ".to_owned()),
            },
            4,
        )
        .unwrap();
        let outcome = record.outcome.clone().unwrap();
        assert_eq!(outcome.answer, Answer::option(option_id("B")));
        assert_eq!(outcome.decided_by, login("ana"));
        assert_eq!(outcome.note.as_deref(), Some("Go."));
        assert_eq!(record.status, Status::Decided);
        assert_eq!(record.answered_by(), "sam and ana together");
    }

    #[test]
    fn should_refuse_one_persons_answer_once_a_colleague_is_involved() {
        // What an app from before this sends.
        let mut record = chosen("sam", &[("sam", "A"), ("ana", "A")]);
        let error = record
            .record_outcome(Answer::option(option_id("A")), None, &login("sam"), at(3))
            .unwrap_err();
        assert!(
            matches!(&error, RuleError::Together(TogetherError::NotAlone { colleagues }) if colleagues == "ana")
        );
        // Going with the grader is one person's answer too.
        let mut trusting = graded_deadlock("sam", &[("sam", "B"), ("ana", "B")]);
        assert!(matches!(
            refused(trusting.record_trusted_outcome(
                Answer::option(option_id("B")),
                None,
                &login("sam"),
                at(11)
            )),
            TogetherError::NotAlone { .. }
        ));
        assert_eq!(record.outcome, None);
    }

    #[test]
    fn should_let_a_party_change_their_choice_until_it_is_final() {
        let mut record = chosen("sam", &[("sam", "A"), ("ana", "B")]);
        assert_eq!(state(&record), Some(TogetherState::Deadlock));
        assert_eq!(
            refused(step(&mut record, "sam", FINAL, 3)),
            TogetherError::Deadlock
        );
        assert_eq!(record.waits_on(), [&login("sam"), &login("ana")]);
        step(&mut record, "sam", choose("B"), 3).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Agreed));
        assert_eq!(record.together.as_ref().unwrap().choices.len(), 2);
        step(&mut record, "sam", FINAL, 4).unwrap();
        assert!(matches!(
            refused(step(&mut record, "ana", choose("A"), 5)),
            TogetherError::NotWaiting { .. }
        ));
    }

    #[test]
    fn should_count_only_the_very_same_words_as_agreement() {
        let mut record = waiting();
        step(&mut record, "sam", involve("ana"), 1).unwrap();
        step(&mut record, "sam", words("Wait for 5.3."), 2).unwrap();
        step(&mut record, "ana", words("Hold it until 5.3."), 2).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Deadlock));
        step(&mut record, "ana", words(" Wait for 5.3. "), 3).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Agreed));
        assert!(step(&mut record, "ana", choose("Z"), 4).is_err());
        assert!(step(&mut record, "ana", words("  "), 4).is_err());
    }

    #[test]
    fn should_be_a_deadlock_as_soon_as_two_disagree() {
        // Otherwise whoever keeps silent could hold it up for good.
        let mut record = waiting();
        for who in ["ana", "bob"] {
            step(&mut record, "sam", involve(who), 1).unwrap();
        }
        step(&mut record, "ana", choose("A"), 2).unwrap();
        step(&mut record, "bob", choose("B"), 2).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Deadlock));
        assert_eq!(
            record.overruled_by(&option_id("B")),
            [&login("sam"), &login("ana")]
        );
    }

    #[test]
    fn should_not_take_out_a_colleague_who_has_chosen() {
        let mut record = waiting();
        for who in ["ana", "bob"] {
            step(&mut record, "sam", involve(who), 1).unwrap();
        }
        step(&mut record, "ana", choose("B"), 2).unwrap();
        assert_eq!(
            refused(step(&mut record, "sam", remove("ana"), 3)),
            TogetherError::HasChosen { who: login("ana") }
        );
        assert!(step(&mut record, "ana", remove("bob"), 3).is_err());
        step(&mut record, "sam", remove("bob"), 3).unwrap();
        assert_eq!(record.parties(), [&login("sam"), &login("ana")]);
        // With nobody left it is the decider's alone again.
        let mut alone = waiting();
        step(&mut alone, "sam", involve("ana"), 1).unwrap();
        step(&mut alone, "sam", remove("ana"), 2).unwrap();
        assert_eq!(alone.together, None);
    }

    #[test]
    fn should_ask_for_an_override_only_with_a_grading_that_picks_the_option() {
        let mut record = chosen("bob", &[("bob", "A"), ("ana", "B")]);
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 3)),
            TogetherError::NotGraded
        );
        let mut record = graded_deadlock("bob", &[("bob", "A"), ("ana", "B")]);
        assert_eq!(
            refused(step(&mut record, "bob", ask("A"), 11)),
            TogetherError::GraderPicked {
                picked: option_id("B"),
                asked: option_id("A")
            }
        );
        assert!(matches!(
            refused(step(&mut record, "eve", ask("B"), 11)),
            TogetherError::NotAParty { .. }
        ));
        let mut stale = record.clone();
        stale
            .add_option(option("C"), &login("joe"), at(11))
            .unwrap();
        assert_eq!(
            refused(step(&mut stale, "ana", ask("B"), 12)),
            TogetherError::GradingIsStale
        );
        // Nobody chose what the grader picked.
        let mut record = graded_deadlock("bob", &[("bob", "A"), ("ana", "A")]);
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 11)),
            TogetherError::NoDeadlock
        );
    }

    #[test]
    fn should_not_take_a_grading_from_before_anyone_was_involved() {
        // The decider could have reworded an option after it.
        let mut record = waiting();
        let grading = grading_for(&record);
        record.accept_grading(grading, at(10)).unwrap();
        let mut reworded = option("A");
        reworded.what_it_means = "Now with a pony.".to_owned();
        record.edit_option(reworded, &login("sam"), at(11)).unwrap();
        step(&mut record, "sam", involve("ana"), 12).unwrap();
        step(&mut record, "sam", choose("A"), 13).unwrap();
        step(&mut record, "ana", choose("B"), 13).unwrap();
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 14)),
            TogetherError::GradingIsStale
        );
        let mut again = grading_for(&record);
        again.graded_at = at(15);
        record.accept_grading(again, at(15)).unwrap();
        step(&mut record, "ana", ask("B"), 16).unwrap();
    }

    #[test]
    fn should_not_overrule_words_the_grader_never_weighed() {
        let mut record = waiting();
        step(&mut record, "sam", involve("ana"), 1).unwrap();
        step(&mut record, "sam", words("Wait for 5.3."), 2).unwrap();
        step(&mut record, "ana", choose("B"), 2).unwrap();
        let grading = grading_for(&record);
        record.accept_grading(grading, at(10)).unwrap();
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 11)),
            TogetherError::WordsNotWeighed { by: login("sam") }
        );
        // As an option they are weighed.
        let mut added = option("C");
        added.what_it_means = "Wait for 5.3.".to_owned();
        record.add_option(added, &login("ana"), at(12)).unwrap();
        let mut grading = grading_for(&record);
        grading.graded_at = at(13);
        record.accept_grading(grading, at(13)).unwrap();
        step(&mut record, "ana", ask("B"), 14).unwrap();
    }

    #[test]
    fn should_override_with_one_person_who_is_not_a_side_of_it() {
        let mut record = graded_deadlock("bob", &[("bob", "A"), ("ana", "B")]);
        step(&mut record, "ana", ask("B"), 11).unwrap();
        let asked = record
            .together
            .as_ref()
            .unwrap()
            .override_asked
            .clone()
            .unwrap();
        assert_eq!(asked.needs, 1);
        // Not ana, who asks, nor bob, whom it goes against, nor joe.
        assert_eq!(asked.asked, [login("sam"), login("eve"), login("max")]);
        assert_eq!(state(&record), Some(TogetherState::OverrideAsked));
        assert_eq!(
            record.waits_on(),
            [&login("sam"), &login("eve"), &login("max")]
        );
        for outsider in ["ana", "bob", "joe"] {
            assert!(matches!(
                refused(step(&mut record, outsider, answer(true), 12)),
                TogetherError::NotAsked { .. }
            ));
        }
        assert_eq!(
            refused(step(&mut record, "ana", FINAL, 12)),
            TogetherError::Deadlock
        );
        assert!(matches!(
            refused(step(&mut record, "bob", ask("B"), 12)),
            TogetherError::AlreadyAsked { .. }
        ));
        step(&mut record, "eve", answer(true), 12).unwrap();
        assert_eq!(state(&record), Some(TogetherState::OverrideAgreed));
        // Whoever agreed does not make it final: the parties do.
        assert!(step(&mut record, "eve", FINAL, 13).is_err());
        step(&mut record, "ana", FINAL, 13).unwrap();
        assert_eq!(
            record.outcome.as_ref().unwrap().answer,
            Answer::option(option_id("B"))
        );
        assert_eq!(record.answered_by(), "ana, over bob's choice");
        assert!(
            record.together.as_ref().unwrap().override_asked.is_some(),
            "kept as the record of it"
        );
    }

    #[test]
    fn should_need_three_people_against_the_cto() {
        let mut record = graded_deadlock("sam", &[("sam", "A"), ("joe", "B")]);
        step(&mut record, "joe", ask("B"), 11).unwrap();
        assert_eq!(
            record
                .together
                .as_ref()
                .unwrap()
                .override_asked
                .as_ref()
                .unwrap()
                .needs,
            3
        );
        for (who, left) in [("ana", true), ("bob", true), ("eve", false)] {
            assert_eq!(state(&record), Some(TogetherState::OverrideAsked));
            step(&mut record, who, answer(true), 12).unwrap();
            assert_eq!(
                state(&record) == Some(TogetherState::OverrideAsked),
                left,
                "{who}"
            );
        }
        step(&mut record, "joe", FINAL, 13).unwrap();
        // A CTO who has not chosen is overruled too, not passed over.
        let mut silent = waiting();
        for who in ["joe", "kim"] {
            step(&mut silent, "sam", involve(who), 1).unwrap();
        }
        step(&mut silent, "joe", choose("A"), 2).unwrap();
        step(&mut silent, "kim", choose("B"), 2).unwrap();
        let grading = grading_for(&silent);
        silent.accept_grading(grading, at(10)).unwrap();
        step(&mut silent, "kim", ask("B"), 11).unwrap();
        assert_eq!(silent.together.unwrap().override_asked.unwrap().needs, 3);
        // The CTO's own choice wins as anyone's does.
        let mut wins = graded_deadlock("sam", &[("sam", "B"), ("joe", "A")]);
        step(&mut wins, "sam", ask("B"), 11).unwrap();
        assert_eq!(wins.together.unwrap().override_asked.unwrap().needs, 1);
    }

    #[test]
    fn should_not_ask_when_too_few_people_could_agree() {
        // Two parties of the group are out: ana asks, and bob is overruled
        // with sam. Only eve and max are left, and three are needed.
        let mut record = graded_deadlock("sam", &[("sam", "A"), ("bob", "A"), ("ana", "B")]);
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 11)),
            TogetherError::TooFewPeople { needs: 3, can: 2 }
        );
    }

    #[test]
    fn should_end_an_override_that_enough_people_refused() {
        let mut record = graded_deadlock("sam", &[("sam", "A"), ("ana", "B")]);
        step(&mut record, "ana", ask("B"), 11).unwrap();
        // bob, eve and max are asked, and all three are needed.
        step(&mut record, "bob", answer(false), 12).unwrap();
        assert_eq!(state(&record), Some(TogetherState::Deadlock));
        // They may change their mind, and another may be asked for.
        step(&mut record, "bob", answer(true), 13).unwrap();
        assert_eq!(state(&record), Some(TogetherState::OverrideAsked));
        step(&mut record, "bob", answer(false), 14).unwrap();
        step(&mut record, "ana", ask("B"), 15).unwrap();
        assert!(
            record
                .together
                .unwrap()
                .override_asked
                .unwrap()
                .answers
                .is_empty()
        );
    }

    #[test]
    fn should_void_what_people_agreed_to_when_it_changes() {
        let agreed = || {
            let mut record = graded_deadlock("bob", &[("bob", "A"), ("ana", "B")]);
            step(&mut record, "ana", ask("B"), 11).unwrap();
            step(&mut record, "eve", answer(true), 12).unwrap();
            record
        };
        let voided = |change: &dyn Fn(&mut Decision)| {
            let before = agreed();
            let mut after = before.clone();
            change(&mut after);
            assert!(after.dropped_override_of(&before));
            assert_ne!(state(&after), Some(TogetherState::OverrideAgreed));
        };
        voided(&|d| step(d, "bob", words("Neither."), 13).unwrap());
        voided(&|d| d.add_option(option("C"), &login("joe"), at(13)).unwrap());
        voided(&|d| {
            d.change_type(Visibility::Restricted, &login("bob"), at(13))
                .unwrap()
        });
        voided(&|d| {
            let mut grading = grading_for(d);
            grading.report.pick.option = option_id("A");
            d.accept_grading(grading, at(13)).unwrap();
        });
        // The same pick again voids nothing, and neither does a comment's
        // worth of detail.
        let mut same = agreed();
        let grading = grading_for(&same);
        same.accept_grading(grading, at(13)).unwrap();
        same.apply_changes(&[FieldChange::DueAt(Some(at(99)))], &login("bob"), at(14))
            .unwrap();
        assert_eq!(state(&same), Some(TogetherState::OverrideAgreed));
        // Nor can the decider void it by changing who decides.
        for one in [involve("joe"), remove("ana")] {
            assert_eq!(
                refused(step(&mut same, "bob", one, 15)),
                TogetherError::OverrideComesFirst
            );
        }
    }

    #[test]
    fn should_not_let_a_text_change_under_a_choice_or_a_grading() {
        let mut record = graded_deadlock("bob", &[("bob", "A"), ("ana", "B")]);
        let owner = login("bob");
        let mut reworded = option("B");
        reworded.title = "Something else".to_owned();
        assert!(matches!(
            refused(record.edit_option(reworded, &owner, at(11))),
            TogetherError::OptionIsChosen { .. }
        ));
        assert!(
            record
                .remove_option(&option_id("B"), &owner, at(11))
                .is_err()
        );
        assert!(matches!(
            refused(record.apply_changes(
                &[FieldChange::Question("Another?".to_owned())],
                &owner,
                at(11)
            )),
            TogetherError::QuestionIsAnswered { .. }
        ));
        // Their own option they may reword, and the grading did not read it.
        let mut own = option("A");
        own.what_it_means = "Now with a pony.".to_owned();
        record.edit_option(own, &owner, at(11)).unwrap();
        assert_eq!(
            refused(step(&mut record, "ana", ask("B"), 12)),
            TogetherError::GradingIsStale
        );
    }

    #[test]
    fn should_leave_no_quiet_way_around_the_colleagues() {
        let mut record = chosen("sam", &[("sam", "A"), ("ana", "B")]);
        assert_eq!(
            refused(record.apply_changes(
                &[FieldChange::Decider(login("joe"))],
                &login("sam"),
                at(3)
            )),
            TogetherError::CannotHandOver
        );
        assert!(check_keep_locally(&record, &login("sam"), record.version).is_err());
        // Closing it is allowed, and says why.
        assert!(record.check_close_reason(None).is_err());
        assert!(record.check_close_reason(Some("  ")).is_err());
        assert_eq!(
            record.check_close_reason(Some("The release was cancelled.")),
            Ok(())
        );
        assert_eq!(waiting().check_close_reason(None), Ok(()));
        let agent = crate::decision::ClosedByAgent {
            computer: None,
            thread: None,
            reason: "Asked to.".to_owned(),
        };
        assert_eq!(
            record
                .clone()
                .close_by_agent(Status::Withdrawn, &login("sam"), agent, at(3)),
            Err(TogetherError::NotForAnAgent.into())
        );
        // Put aside, any party brings it back.
        let aside = Status::Deferred {
            until: DeferUntil::Event {
                name: "never".to_owned(),
            },
            return_to: ResumeStatus::NeedsYou,
        };
        assert!(record.move_to(aside.clone(), &login("ana"), at(3)).is_err());
        record.move_to(aside, &login("sam"), at(3)).unwrap();
        assert!(record.waits_on().is_empty());
        assert!(
            record
                .clone()
                .move_to(Status::NeedsYou, &login("eve"), at(4))
                .is_err()
        );
        record
            .move_to(Status::NeedsYou, &login("ana"), at(4))
            .unwrap();
        assert_eq!(state(&record), Some(TogetherState::Deadlock));
    }

    #[test]
    fn should_let_a_colleague_read_a_restricted_decision() {
        let mut record = waiting();
        record.visibility = Visibility::Restricted;
        record.id = record.id.typed(Visibility::Restricted);
        assert!(!record.may_read(&login("eve"), false));
        step(&mut record, "sam", involve("eve"), 1).unwrap();
        assert!(record.may_read(&login("eve"), false));
        // Only who may read it is asked to agree: ana filed it.
        step(&mut record, "sam", choose("A"), 2).unwrap();
        step(&mut record, "eve", choose("B"), 2).unwrap();
        let grading = grading_for(&record);
        record.accept_grading(grading, at(10)).unwrap();
        assert_eq!(
            refused(step(&mut record, "eve", ask("B"), 11)),
            TogetherError::TooFewPeople { needs: 3, can: 1 }
        );
    }

    #[test]
    fn should_write_a_step_with_its_own_fields_beside_its_name() {
        let json = serde_json::json!({"step": "choose", "answer": {"kind": "option", "option": "B"}, "note": null});
        assert_eq!(serde_json::to_value(choose("B")).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<TogetherStep>(json).unwrap(),
            choose("B")
        );
        assert_eq!(
            serde_json::to_value(TogetherState::OverrideAsked).unwrap(),
            "overrideAsked"
        );
    }
}
