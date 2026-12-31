//! The answer to a decision.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::decision::Decision;
use crate::ids::{Login, OptionId};

/// The answer the decider gave, or that everyone who decides together
/// ([`crate::together`]) came to. What was started because of it is kept as
/// actions ([`crate::action::Action`]), not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// The option chosen, or the decider's own answer.
    pub answer: Answer,
    /// The decider's note, when they left one.
    pub note: Option<String>,
    /// Who recorded it. The decision's decider, unless colleagues were
    /// involved: then the party who made the final decision.
    pub decided_by: Login,
    /// When.
    pub decided_at: DateTime<Utc>,
    /// True when the decider was not sure and went with the grading: they
    /// checked a little, and the answer is the option the grader picked.
    /// Left out when false, as in every answer recorded before this.
    #[serde(default, skip_serializing_if = "is_false")]
    pub trusted_grading: bool,
}

/// What follows an answer in words when the decider went with the grading.
pub const TRUSTED_GRADING_WORDS: &str = "not sure, trusting AI grading";

// Serde hands the field over by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl Outcome {
    /// The answer in words, as [`Answer::describe`] gives it, followed by
    /// "(not sure, trusting AI grading)" when that is how it was given.
    pub fn describe(&self, decision: &Decision) -> String {
        let answer = self.answer.describe(decision);
        if self.trusted_grading {
            format!("{answer} ({TRUSTED_GRADING_WORDS})")
        } else {
            answer
        }
    }
}

/// An answer: one of the options, or something else in the decider's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Answer {
    /// One of the decision's options.
    Option {
        /// The option chosen.
        option: OptionId,
    },
    /// An answer that is none of the options.
    Other {
        /// The answer, in the decider's words.
        text: String,
    },
}

impl Answer {
    /// The answer "option `id`".
    pub fn option(id: OptionId) -> Self {
        Answer::Option { option: id }
    }

    /// The option chosen, or `None` for an answer in the decider's words.
    pub fn option_id(&self) -> Option<&OptionId> {
        match self {
            Answer::Option { option } => Some(option),
            Answer::Other { .. } => None,
        }
    }

    /// The same answer with no spaces around its words.
    pub fn trimmed(self) -> Self {
        match self {
            Answer::Other { text } => Answer::Other {
                text: text.trim().to_owned(),
            },
            option => option,
        }
    }

    /// The answer in words, for messages: `option B, "Use a plain server"`
    /// for an option of `decision` (only `option B` if the decision has no
    /// such option), or the decider's own text.
    pub fn describe(&self, decision: &Decision) -> String {
        match self {
            Answer::Option { option } => match decision.option(option) {
                Some(found) => format!("option {option}, \"{}\"", found.title.trim()),
                None => format!("option {option}"),
            },
            Answer::Other { text } => text.trim().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{decision, option_id};

    #[test]
    fn should_write_answers_tagged_by_kind() {
        assert_eq!(
            serde_json::to_string(&Answer::option(option_id("B"))).unwrap(),
            r#"{"kind":"option","option":"B"}"#
        );
        assert_eq!(
            serde_json::to_string(&Answer::Other {
                text: "Neither.".to_owned()
            })
            .unwrap(),
            r#"{"kind":"other","text":"Neither."}"#
        );
    }

    #[test]
    fn should_describe_an_option_by_id_and_title() {
        let record = decision(1);
        assert_eq!(
            Answer::option(option_id("B")).describe(&record),
            "option B, \"Option B\""
        );
        assert_eq!(Answer::option(option_id("Z")).describe(&record), "option Z");
        assert_eq!(
            Answer::Other {
                text: "  Ask again in March. ".to_owned()
            }
            .describe(&record),
            "Ask again in March."
        );
    }

    #[test]
    fn should_leave_the_trust_in_the_grading_out_of_an_answer_given_without_it() {
        let outcome = Outcome {
            answer: Answer::option(option_id("B")),
            note: None,
            decided_by: "sam".parse().unwrap(),
            decided_at: chrono::DateTime::UNIX_EPOCH,
            trusted_grading: false,
        };
        let written = serde_json::to_value(&outcome).unwrap();
        assert_eq!(written.get("trustedGrading"), None);
        // An answer recorded before the field existed reads as one given without it.
        assert_eq!(serde_json::from_value::<Outcome>(written).unwrap(), outcome);

        let trusted = Outcome {
            trusted_grading: true,
            ..outcome
        };
        let written = serde_json::to_value(&trusted).unwrap();
        assert_eq!(written["trustedGrading"], serde_json::json!(true));
        assert_eq!(serde_json::from_value::<Outcome>(written).unwrap(), trusted);
    }

    #[test]
    fn should_say_that_an_answer_trusted_the_grading() {
        let record = decision(1);
        let mut outcome = Outcome {
            answer: Answer::option(option_id("B")),
            note: None,
            decided_by: "sam".parse().unwrap(),
            decided_at: chrono::DateTime::UNIX_EPOCH,
            trusted_grading: false,
        };
        assert_eq!(outcome.describe(&record), "option B, \"Option B\"");
        outcome.trusted_grading = true;
        assert_eq!(
            outcome.describe(&record),
            "option B, \"Option B\" (not sure, trusting AI grading)"
        );
    }

    #[test]
    fn should_tell_an_option_from_a_free_answer() {
        assert_eq!(
            Answer::option(option_id("A")).option_id(),
            Some(&option_id("A"))
        );
        assert_eq!(
            Answer::Other {
                text: "x".to_owned()
            }
            .option_id(),
            None
        );
    }
}
