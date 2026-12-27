//! What a command gives back: plain text and one JSON document on
//! success, or a failure with the exit code it stands for.
//!
//! Exit codes:
//!
//! | Code | Meaning |
//! | --- | --- |
//! | 0 | Done. |
//! | 1 | A register refused it. The refusal is the register's own error. |
//! | 2 | The service could not be reached, and nothing was queued. |
//! | 3 | What was given to the tool is not usable: an argument, a file, JSON. |
//! | 4 | The tool is not set up, or not signed in. |

use decisions_client::{ConnectionState, HubError, OpenError, PathsError, Unavailable};
use decisions_core::api::{ApiError, ErrorCode};
use serde_json::{Value, json};

/// The exit code of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exit {
    /// Done.
    Ok = 0,
    /// A register refused it.
    Refused = 1,
    /// The service could not be reached, and nothing was queued.
    Unreachable = 2,
    /// What was given to the tool is not usable.
    BadInput = 3,
    /// The tool is not set up, or not signed in.
    NotSetUp = 4,
}

impl Exit {
    /// The code as a number.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// What a command produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// What is printed without `--json`. No final line break.
    pub text: String,
    /// What is printed with `--json`: one document.
    pub json: Value,
}

impl Output {
    /// An output with this text and this document.
    pub fn new(text: impl Into<String>, json: Value) -> Self {
        Self {
            text: text.into(),
            json,
        }
    }
}

/// Why a command failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// The exit code.
    pub exit: Exit,
    /// What kind of failure it is, as one word: `refused`, `unreachable`,
    /// `failed`, `badInput`, `notSetUp`, `signedOut`.
    pub kind: &'static str,
    /// One or two plain sentences.
    pub message: String,
    /// The register's own refusal, for exit code 1. Boxed, so that a
    /// failure stays small to hand around.
    pub api: Option<Box<ApiError>>,
    /// What came of each thing the command was asked to do, when it was
    /// asked for several and not all of them were done. It is printed as an
    /// output is, beside the failure.
    pub report: Option<Box<Output>>,
}

impl Failure {
    /// What was given to the tool is not usable.
    pub fn bad_input(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::BadInput,
            kind: "badInput",
            message: message.into(),
            api: None,
            report: None,
        }
    }

    /// The tool is not set up.
    pub fn not_set_up(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::NotSetUp,
            kind: "notSetUp",
            message: message.into(),
            api: None,
            report: None,
        }
    }

    /// A register refused the call.
    pub fn refused(error: ApiError) -> Self {
        Self {
            exit: Exit::Refused,
            kind: "refused",
            message: error.message.clone(),
            api: Some(Box::new(error)),
            report: None,
        }
    }

    /// The service could not be reached.
    pub fn unreachable(message: impl Into<String>) -> Self {
        Self {
            exit: Exit::Unreachable,
            kind: "unreachable",
            message: message.into(),
            api: None,
            report: None,
        }
    }

    /// The failure as the one JSON document `--json` prints:
    /// `{"error": {...}}`. A refusal carries the register's error body
    /// whole (`code`, `message`, `problems`, `currentVersion`,
    /// `retryAfterSeconds`). A command that did part of what it was asked
    /// has its report beside `error`.
    pub fn json(&self) -> Value {
        let error = self.error_json();
        let mut document = match self.report.as_deref() {
            Some(Output {
                json: Value::Object(report),
                ..
            }) => report.clone(),
            _ => serde_json::Map::new(),
        };
        document.insert("error".to_owned(), error);
        Value::Object(document)
    }

    /// The failure alone, as the value of `error`.
    pub(crate) fn error_json(&self) -> Value {
        let mut error = match &self.api {
            Some(api) => serde_json::to_value(api).unwrap_or_else(|_| json!({})),
            None => json!({}),
        };
        if let Some(object) = error.as_object_mut() {
            object.insert("exit".to_owned(), json!(self.exit.code()));
            object.insert("kind".to_owned(), json!(self.kind));
            object.insert("message".to_owned(), json!(self.message));
        }
        error
    }

    /// The failure as plain text, for standard error: the message, and
    /// every problem a refusal lists.
    pub fn text(&self) -> String {
        let mut text = format!("error: {}", self.message);
        if let Some(api) = &self.api
            && api.problems.len() > 1
        {
            for problem in &api.problems {
                text.push_str(&format!("\n  {}: {}", problem.field, problem.message));
            }
        }
        text
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        Failure::refused(error)
    }
}

impl From<Unavailable> for Failure {
    fn from(unavailable: Unavailable) -> Self {
        match unavailable.state {
            ConnectionState::NotSetUp => Failure::not_set_up(format!(
                "{} To use the team's register, run `decide setup --url <address> --login <login>`.",
                unavailable.message
            )),
            ConnectionState::SignedOut => Failure {
                exit: Exit::NotSetUp,
                kind: "signedOut",
                message: format!(
                    "{} Give the tool an agent token with `decide setup`.",
                    unavailable.message
                ),
                api: None,
                report: None,
            },
            ConnectionState::Unreachable | ConnectionState::Connected => {
                Failure::unreachable(unavailable.message)
            }
        }
    }
}

impl From<HubError> for Failure {
    fn from(error: HubError) -> Self {
        match error {
            HubError::Api(error) if error.code == ErrorCode::Unavailable => Failure {
                exit: Exit::Unreachable,
                kind: "unreachable",
                message: error.message.clone(),
                api: Some(Box::new(error)),
                report: None,
            },
            HubError::Api(error) => Failure::refused(error),
            HubError::Unavailable(unavailable) => unavailable.into(),
            HubError::Failed(text) => Failure {
                exit: Exit::Unreachable,
                kind: "failed",
                message: format!("The call to the decisions register failed: {text}."),
                api: None,
                report: None,
            },
        }
    }
}

impl From<PathsError> for Failure {
    fn from(error: PathsError) -> Self {
        match error {
            PathsError::NoHome
            | PathsError::TokenExposed { .. }
            | PathsError::TokenUnreadable { .. } => Failure::not_set_up(sentence(&error)),
            PathsError::Io { .. } | PathsError::Settings { .. } => {
                Failure::bad_input(sentence(&error))
            }
        }
    }
}

impl From<OpenError> for Failure {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Paths(error) => error.into(),
            other => Failure::bad_input(sentence(&other)),
        }
    }
}

/// Starts a message with a capital letter and ends it with a full stop.
pub fn sentence(error: &impl std::fmt::Display) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let mut sentence: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !sentence.ends_with(['.', '?', '!', '"']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use decisions_core::validate::Problem;
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn should_number_the_exit_codes_as_documented() {
        assert_eq!(Exit::Ok.code(), 0);
        assert_eq!(Exit::Refused.code(), 1);
        assert_eq!(Exit::Unreachable.code(), 2);
        assert_eq!(Exit::BadInput.code(), 3);
        assert_eq!(Exit::NotSetUp.code(), 4);
    }

    #[test]
    fn should_pass_a_refusal_through_whole() {
        let refusal = ApiError::invalid(vec![
            Problem::new("question", "The question must end in a question mark."),
            Problem::new("decider", "There is no decider."),
        ]);
        let failure = Failure::from(HubError::Api(refusal.clone()));
        assert_eq!(failure.exit, Exit::Refused);
        assert_eq!(
            failure.json(),
            json!({
                "error": {
                    "exit": 1,
                    "kind": "refused",
                    "code": "invalid_input",
                    "message": refusal.message,
                    "problems": [
                        {"field": "question", "message": "The question must end in a question mark."},
                        {"field": "decider", "message": "There is no decider."}
                    ],
                    "currentVersion": null,
                    "retryAfterSeconds": null
                }
            })
        );
        let text = failure.text();
        assert!(text.starts_with("error: 2 things need fixing."), "{text}");
        assert!(text.contains("\n  decider: There is no decider."), "{text}");

        let not_allowed = Failure::from(HubError::Api(ApiError::new(
            ErrorCode::NotAllowed,
            "An agent's token cannot do this.",
        )));
        assert_eq!(not_allowed.exit, Exit::Refused);
        assert_eq!(not_allowed.json()["error"]["code"], "not_allowed");
        assert_eq!(
            not_allowed.text(),
            "error: An agent's token cannot do this."
        );
    }

    #[test]
    fn should_tell_unreachable_from_not_set_up() {
        let state = |state| Unavailable {
            state,
            message: "It cannot be used.".to_owned(),
        };
        let unreachable = Failure::from(HubError::Unavailable(state(ConnectionState::Unreachable)));
        assert_eq!(unreachable.exit, Exit::Unreachable);
        assert_eq!(
            unreachable.json(),
            json!({"error": {"exit": 2, "kind": "unreachable", "message": "It cannot be used."}})
        );
        let not_set_up = Failure::from(HubError::Unavailable(state(ConnectionState::NotSetUp)));
        assert_eq!(not_set_up.exit, Exit::NotSetUp);
        assert_eq!(not_set_up.kind, "notSetUp");
        assert!(not_set_up.message.contains("decide setup"));
        let signed_out = Failure::from(HubError::Unavailable(state(ConnectionState::SignedOut)));
        assert_eq!(signed_out.exit, Exit::NotSetUp);
        assert_eq!(signed_out.kind, "signedOut");
        assert_eq!(signed_out.json()["error"]["exit"], 4);

        // The service saying it cannot answer right now is not a refusal
        // of what was asked.
        let busy = Failure::from(HubError::Api(ApiError::new(
            ErrorCode::Unavailable,
            "The register cannot answer right now.",
        )));
        assert_eq!(busy.exit, Exit::Unreachable);
        let failed = Failure::from(HubError::Failed("the service answered 500".to_owned()));
        assert_eq!(failed.exit, Exit::Unreachable);
        assert_eq!(failed.kind, "failed");
    }

    #[test]
    fn should_say_how_to_fix_a_token_file_others_can_read() {
        let failure = Failure::from(PathsError::TokenExposed {
            path: "/home/sam/agent-token".to_owned(),
        });
        assert_eq!(failure.exit, Exit::NotSetUp);
        assert!(failure.message.contains("chmod 600"), "{}", failure.message);
        assert_eq!(Failure::bad_input("No.").json()["error"]["exit"], 3);
        assert_eq!(
            sentence(&"could not read x: denied"),
            "Could not read x: denied."
        );
        assert_eq!(sentence(&"Already a sentence."), "Already a sentence.");
    }
}
