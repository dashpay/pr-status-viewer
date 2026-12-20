//! Why a step inside the engine stopped. Every public call turns this into
//! the contract's one error body at its edge.

use decisions_core::action::ActionError;
use decisions_core::api::{ApiError, ErrorCode};
use decisions_core::claim::ClaimError;
use decisions_core::edit::RuleError;
use decisions_core::expectation::MoveError;
use decisions_core::ids::IdError;
use decisions_core::inbox::DraftSettled;
use decisions_core::meeting::MeetingError;
use decisions_core::question;
use decisions_core::roadmap::runs::RunError;
use decisions_core::roadmap::{EpicError, GroupingError};
use decisions_core::status::TransitionError;
use decisions_core::validate::Problem;

/// A failure inside the engine.
#[derive(Debug)]
pub(crate) enum Fail {
    /// A refusal the caller is told about as it is.
    Api(ApiError),
    /// SQLite failed.
    Db(rusqlite::Error),
    /// A stored row could not be read back as the type it was written as.
    Corrupt(String),
}

/// The result of a step inside the engine.
pub(crate) type Run<T> = Result<T, Fail>;

impl Fail {
    /// "There is no such thing": `what` names it, as in "decision D-9".
    pub(crate) fn not_found(what: impl std::fmt::Display) -> Self {
        Fail::Api(ApiError::not_found(what))
    }

    /// One thing wrong with what was sent.
    pub(crate) fn invalid(field: &str, message: impl Into<String>) -> Self {
        Fail::Api(ApiError::invalid(vec![Problem::new(field, message)]))
    }

    /// A refusal with a code and one plain sentence.
    pub(crate) fn refused(code: ErrorCode, message: impl Into<String>) -> Self {
        Fail::Api(ApiError::new(code, message))
    }
}

impl From<Fail> for ApiError {
    fn from(fail: Fail) -> Self {
        match fail {
            Fail::Api(error) => error,
            Fail::Db(error) => ApiError::new(
                ErrorCode::Unavailable,
                format!("The register's database failed: {error}."),
            ),
            Fail::Corrupt(what) => ApiError::new(
                ErrorCode::Unavailable,
                format!("The register holds a record it cannot read: {what}."),
            ),
        }
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(error: rusqlite::Error) -> Self {
        Fail::Db(error)
    }
}

impl From<ApiError> for Fail {
    fn from(error: ApiError) -> Self {
        Fail::Api(error)
    }
}

/// The refusals core words itself: each already knows its error body.
macro_rules! from_core {
    ($($error:ty),* $(,)?) => {
        $(
            impl From<$error> for Fail {
                fn from(error: $error) -> Self {
                    Fail::Api(error.into())
                }
            }
        )*
    };
}

from_core!(
    RuleError,
    TransitionError,
    ClaimError,
    ActionError,
    DraftSettled,
    IdError,
    MoveError,
    question::MoveError,
    question::NoticeError,
    EpicError,
    GroupingError,
    RunError,
    MeetingError
);
