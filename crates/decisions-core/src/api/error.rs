//! The one error body every call answers with when it fails.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::action::ActionError;
use crate::claim::ClaimError;
use crate::edit::RuleError;
use crate::expectation::MoveError;
use crate::ids::IdError;
use crate::inbox::DraftSettled;
use crate::meeting::MeetingError;
use crate::nudge::NudgeError;
use crate::question;
use crate::roadmap::runs::RunError;
use crate::roadmap::{EpicError, GroupingError};
use crate::status::TransitionError;
use crate::together::TogetherError;
use crate::validate::Problem;

/// Why a call failed, as a code that never changes its spelling. Callers
/// branch on the code and show the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// There is no such decision, option, link, action, job, draft, person
    /// or device, or the caller may not know that there is.
    NotFound,
    /// The decision changed since the caller read it. Read it again.
    VersionConflict,
    /// The caller is signed in but may not do this.
    NotAllowed,
    /// Only the decision's decider may do this.
    NotTheDecider,
    /// The thing is not in a state that allows this.
    InvalidTransition,
    /// What was sent is not acceptable. `problems` says what and where.
    InvalidInput,
    /// Too many calls. Try again after `retryAfterSeconds`.
    RateLimited,
    /// The caller is not signed in, or its token is no longer good.
    Unauthorized,
    /// The service cannot answer right now.
    Unavailable,
}

impl ErrorCode {
    /// Every code.
    pub const ALL: [ErrorCode; 9] = [
        ErrorCode::NotFound,
        ErrorCode::VersionConflict,
        ErrorCode::NotAllowed,
        ErrorCode::NotTheDecider,
        ErrorCode::InvalidTransition,
        ErrorCode::InvalidInput,
        ErrorCode::RateLimited,
        ErrorCode::Unauthorized,
        ErrorCode::Unavailable,
    ];

    /// The code as it is written in JSON, such as `version_conflict`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::NotFound => "not_found",
            ErrorCode::VersionConflict => "version_conflict",
            ErrorCode::NotAllowed => "not_allowed",
            ErrorCode::NotTheDecider => "not_the_decider",
            ErrorCode::InvalidTransition => "invalid_transition",
            ErrorCode::InvalidInput => "invalid_input",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::Unauthorized => "unauthorized",
            ErrorCode::Unavailable => "unavailable",
        }
    }

    /// The HTTP status a service answers with for this code.
    pub fn http_status(self) -> u16 {
        match self {
            ErrorCode::NotFound => 404,
            ErrorCode::VersionConflict | ErrorCode::InvalidTransition => 409,
            ErrorCode::NotAllowed | ErrorCode::NotTheDecider => 403,
            ErrorCode::InvalidInput => 422,
            ErrorCode::RateLimited => 429,
            ErrorCode::Unauthorized => 401,
            ErrorCode::Unavailable => 503,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The body of every failed call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    /// What kind of failure it is.
    pub code: ErrorCode,
    /// One plain sentence for a person. Never holds a token.
    pub message: String,
    /// For `invalid_input`, and for a decision that is not ready: every
    /// problem found.
    #[serde(default)]
    pub problems: Vec<Problem>,
    /// For `version_conflict`: the version the decision has now.
    pub current_version: Option<u64>,
    /// For `rate_limited`: how long to wait.
    pub retry_after_seconds: Option<u32>,
}

impl ApiError {
    /// An error with a code and a message.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            problems: Vec::new(),
            current_version: None,
            retry_after_seconds: None,
        }
    }

    /// "There is no such thing": `what` names it, as in "decision D-9".
    pub fn not_found(what: impl fmt::Display) -> Self {
        Self::new(ErrorCode::NotFound, format!("There is no {what}."))
    }

    /// What was sent has these problems.
    pub fn invalid(problems: Vec<Problem>) -> Self {
        let message = match problems.len() {
            0 => "What was sent is not acceptable.".to_owned(),
            1 => problems[0].to_string(),
            count => format!("{count} things need fixing. The first: {}", problems[0]),
        };
        Self {
            problems,
            ..Self::new(ErrorCode::InvalidInput, message)
        }
    }

    /// What was sent could not be read as JSON of the expected shape.
    /// `detail` is the parser's message.
    pub fn unreadable(detail: impl fmt::Display) -> Self {
        Self::new(
            ErrorCode::InvalidInput,
            format!("The request could not be read: {detail}"),
        )
    }

    /// Too many calls; try again after `seconds`.
    pub fn rate_limited(seconds: u32) -> Self {
        Self {
            retry_after_seconds: Some(seconds),
            ..Self::new(
                ErrorCode::RateLimited,
                format!("Too many requests. Try again in {seconds} seconds."),
            )
        }
    }
}

/// Starts a message with a capital letter and ends it with a full stop, as
/// every message a person sees is written.
pub(crate) fn sentence(error: &impl fmt::Display) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let mut sentence: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}

impl From<TransitionError> for ApiError {
    fn from(error: TransitionError) -> Self {
        let message = sentence(&error);
        match error {
            TransitionError::NotTheDecider { .. } => Self::new(ErrorCode::NotTheDecider, message),
            TransitionError::NotAnOwner { .. } => Self::new(ErrorCode::NotAllowed, message),
            _ => Self::new(ErrorCode::InvalidTransition, message),
        }
    }
}

impl From<MoveError> for ApiError {
    fn from(error: MoveError) -> Self {
        let message = sentence(&error);
        match error {
            MoveError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            MoveError::NotYours { .. } => Self::new(ErrorCode::NotAllowed, message),
            MoveError::NotNow { .. } | MoveError::TooEarly { .. } => {
                Self::new(ErrorCode::InvalidTransition, message)
            }
            MoveError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<NudgeError> for ApiError {
    fn from(error: NudgeError) -> Self {
        let message = sentence(&error);
        match error {
            NudgeError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            NudgeError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<question::MoveError> for ApiError {
    fn from(error: question::MoveError) -> Self {
        let message = sentence(&error);
        match error {
            question::MoveError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            question::MoveError::NotYours { .. } => Self::new(ErrorCode::NotAllowed, message),
            question::MoveError::NotNow { .. } => Self::new(ErrorCode::InvalidTransition, message),
            question::MoveError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<question::NoticeError> for ApiError {
    fn from(error: question::NoticeError) -> Self {
        let code = match error {
            question::NoticeError::NotTheAsker { .. }
            | question::NoticeError::NotTheHolder { .. } => ErrorCode::NotAllowed,
            question::NoticeError::NotAnswered { .. }
            | question::NoticeError::NoThreads
            | question::NoticeError::AlreadyTold { .. }
            | question::NoticeError::NothingHeld => ErrorCode::InvalidTransition,
        };
        Self::new(code, sentence(&error))
    }
}

impl From<GroupingError> for ApiError {
    fn from(error: GroupingError) -> Self {
        let message = sentence(&error);
        match error {
            GroupingError::Running { .. }
            | GroupingError::TooSoon { .. }
            | GroupingError::NothingToGroup
            | GroupingError::Finished => Self::new(ErrorCode::InvalidTransition, message),
            GroupingError::NotTheHolder { .. } => Self::new(ErrorCode::NotAllowed, message),
            GroupingError::NoSuchRun(_) => Self::new(ErrorCode::NotFound, message),
            GroupingError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<RunError> for ApiError {
    fn from(error: RunError) -> Self {
        let message = sentence(&error);
        match error {
            RunError::NoSuchEpic(_) | RunError::NoSuchCategory(_) | RunError::NoSuchRun(_) => {
                Self::new(ErrorCode::NotFound, message)
            }
            RunError::ClosedEpic(_)
            | RunError::NoOpenEpic(_)
            | RunError::NoOpenEpics
            | RunError::NoOpenEpicsIn(_)
            | RunError::NoProject(_)
            | RunError::NoProjectInCategory(_)
            | RunError::Running { .. }
            | RunError::Finished => Self::new(ErrorCode::InvalidTransition, message),
            RunError::NotYours { .. }
            | RunError::NotTheHolder { .. }
            | RunError::NotTheAsker { .. } => Self::new(ErrorCode::NotAllowed, message),
            RunError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<EpicError> for ApiError {
    fn from(error: EpicError) -> Self {
        let message = sentence(&error);
        match error {
            EpicError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            EpicError::Invalid(problems) => Self::invalid(problems),
            EpicError::AlreadyJoined { .. } | EpicError::NotJoined { .. } => {
                Self::invalid(vec![Problem::new("item", message)])
            }
            // The one refusal a caller can get past by asking again with
            // `move`: the problem's field says so.
            EpicError::InAnotherEpic { .. } => Self {
                problems: vec![Problem::new("move", message.clone())],
                ..Self::new(ErrorCode::InvalidTransition, message)
            },
            EpicError::AnchorTaken { .. } => Self::invalid(vec![Problem::new("anchor", message)]),
            EpicError::NoSuchEpic(_) => Self::new(ErrorCode::NotFound, message),
        }
    }
}

impl From<RuleError> for ApiError {
    fn from(error: RuleError) -> Self {
        let message = sentence(&error);
        match error {
            RuleError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            RuleError::Transition(transition) => transition.into(),
            RuleError::Invalid(problems) => Self::invalid(problems),
            RuleError::NotTheDecider { .. } => Self::new(ErrorCode::NotTheDecider, message),
            RuleError::NotTheAgentsPersons { .. }
            | RuleError::NotTheAgentsPersonsToAnswer { .. } => {
                Self::new(ErrorCode::NotTheDecider, message)
            }
            RuleError::NotAnOwner { .. }
            | RuleError::AnsweredAlready { .. }
            | RuleError::NotAnAgentsToAnswer { .. } => Self::new(ErrorCode::NotAllowed, message),
            RuleError::Closed { .. } => Self::new(ErrorCode::InvalidTransition, message),
            RuleError::Together(
                TogetherError::NotAParty { .. }
                | TogetherError::NotAsked { .. }
                | TogetherError::NotForAnAgent,
            ) => Self::new(ErrorCode::NotAllowed, message),
            RuleError::Together(_) => Self::new(ErrorCode::InvalidTransition, message),
            RuleError::NoSuchOption(_) | RuleError::NoSuchLink(_) => {
                Self::new(ErrorCode::NotFound, message)
            }
        }
    }
}

impl From<ClaimError> for ApiError {
    fn from(error: ClaimError) -> Self {
        let code = match error {
            ClaimError::NotTheHolder { .. } => ErrorCode::NotAllowed,
            _ => ErrorCode::InvalidTransition,
        };
        Self::new(code, sentence(&error))
    }
}

impl From<ActionError> for ApiError {
    fn from(error: ActionError) -> Self {
        match error {
            ActionError::Claim(claim) => claim.into(),
            ActionError::WrongResult { .. } => Self::new(ErrorCode::InvalidInput, sentence(&error)),
        }
    }
}

impl From<MeetingError> for ApiError {
    fn from(error: MeetingError) -> Self {
        let message = sentence(&error);
        match error {
            MeetingError::VersionConflict { actual, .. } => Self {
                current_version: Some(actual),
                ..Self::new(ErrorCode::VersionConflict, message)
            },
            MeetingError::NoSuchDraft(_) => Self::new(ErrorCode::NotFound, message),
            MeetingError::Settled { .. } => Self::new(ErrorCode::InvalidTransition, message),
            MeetingError::WrongKind { .. } => Self::invalid(vec![Problem::new("filing", message)]),
            MeetingError::Invalid(problems) => Self::invalid(problems),
        }
    }
}

impl From<DraftSettled> for ApiError {
    fn from(error: DraftSettled) -> Self {
        Self::new(ErrorCode::InvalidTransition, sentence(&error))
    }
}

impl From<IdError> for ApiError {
    fn from(error: IdError) -> Self {
        Self::new(ErrorCode::InvalidInput, sentence(&error))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::ids::DecisionId;
    use crate::status::StatusKind;
    use crate::testing::{at, login, option_id};

    #[test]
    fn should_spell_the_codes_in_snake_case_for_good() {
        let spelled: Vec<&str> = ErrorCode::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(
            spelled,
            vec![
                "not_found",
                "version_conflict",
                "not_allowed",
                "not_the_decider",
                "invalid_transition",
                "invalid_input",
                "rate_limited",
                "unauthorized",
                "unavailable"
            ]
        );
        for code in ErrorCode::ALL {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                serde_json::Value::String(code.as_str().to_owned())
            );
            assert_eq!(
                serde_json::from_value::<ErrorCode>(serde_json::json!(code.as_str())).unwrap(),
                code
            );
        }
    }

    #[test]
    fn should_give_every_code_an_http_status() {
        let statuses: Vec<u16> = ErrorCode::ALL
            .iter()
            .map(|code| code.http_status())
            .collect();
        assert_eq!(statuses, vec![404, 409, 403, 403, 409, 422, 429, 401, 503]);
    }

    #[test]
    fn should_write_the_error_body_in_camel_case() {
        let error = ApiError::rate_limited(30);
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            serde_json::json!({
                "code": "rate_limited",
                "message": "Too many requests. Try again in 30 seconds.",
                "problems": [],
                "currentVersion": null,
                "retryAfterSeconds": 30
            })
        );
        let read: ApiError =
            serde_json::from_str(r#"{"code":"not_found","message":"There is no decision D-9."}"#)
                .unwrap();
        assert_eq!(read, ApiError::not_found("decision D-9"));
    }

    #[test]
    fn should_carry_the_current_version_on_a_conflict() {
        let error: ApiError = RuleError::VersionConflict {
            expected: 3,
            actual: 5,
        }
        .into();
        assert_eq!(error.code, ErrorCode::VersionConflict);
        assert_eq!(error.current_version, Some(5));
        assert_eq!(
            error.message,
            "The decision has changed since it was read: it is at version 5, not 3."
        );
    }

    #[test]
    fn should_tell_the_decider_only_errors_apart() {
        let decider = login("sam");
        let not_decider: ApiError = RuleError::Transition(TransitionError::NotTheDecider {
            decider: decider.clone(),
        })
        .into();
        assert_eq!(not_decider.code, ErrorCode::NotTheDecider);
        assert_eq!(not_decider.message, "Only the decider, sam, may do this.");
        let also: ApiError = RuleError::NotTheDecider {
            decider: decider.clone(),
        }
        .into();
        assert_eq!(also.code, ErrorCode::NotTheDecider);
        let agents: ApiError = RuleError::NotTheAgentsPersons {
            decider: decider.clone(),
        }
        .into();
        assert_eq!(agents.code, ErrorCode::NotTheDecider);
        let answered: ApiError = RuleError::AnsweredAlready {
            status: StatusKind::Decided,
        }
        .into();
        assert_eq!(answered.code, ErrorCode::NotAllowed);
        assert_eq!(
            answered.message,
            "An agent cannot close a decision that has been answered: this one is \"Decided\"."
        );
        let not_owner: ApiError = RuleError::NotAnOwner { decider }.into();
        assert_eq!(not_owner.code, ErrorCode::NotAllowed);
    }

    #[test]
    fn should_carry_every_problem_of_an_invalid_input() {
        let problems = vec![
            Problem::new("question", "The question is empty."),
            Problem::new("decider", "There is no decider."),
        ];
        let error: ApiError = RuleError::Invalid(problems.clone()).into();
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(error.problems, problems);
        assert_eq!(
            error.message,
            "2 things need fixing. The first: question: The question is empty."
        );
        assert_eq!(
            ApiError::invalid(problems[..1].to_vec()).message,
            "question: The question is empty."
        );
    }

    #[test]
    fn should_map_status_and_claim_refusals() {
        let closed: ApiError = TransitionError::Closed {
            from: StatusKind::Withdrawn,
        }
        .into();
        assert_eq!(closed.code, ErrorCode::InvalidTransition);

        let held: ApiError = ClaimError::Held {
            computer: "Mac".to_owned(),
            until: at(10),
        }
        .into();
        assert_eq!(held.code, ErrorCode::InvalidTransition);
        let not_holder: ApiError = ActionError::Claim(ClaimError::NotTheHolder {
            computer: "Mac".to_owned(),
        })
        .into();
        assert_eq!(not_holder.code, ErrorCode::NotAllowed);
        let wrong: ApiError = ActionError::WrongResult {
            action: "message a thread",
        }
        .into();
        assert_eq!(wrong.code, ErrorCode::InvalidInput);
        let settled: ApiError = DraftSettled.into();
        assert_eq!(settled.code, ErrorCode::InvalidTransition);
    }

    #[test]
    fn should_map_the_refusals_of_a_question() {
        use crate::question::{MoveError, MoveKind, NoticeError, Role};

        let conflict: ApiError = MoveError::VersionConflict {
            expected: 1,
            actual: 3,
        }
        .into();
        assert_eq!(conflict.code, ErrorCode::VersionConflict);
        assert_eq!(conflict.current_version, Some(3));
        assert_eq!(
            conflict.message,
            "The question has changed since it was read: it is at version 3, not 1."
        );
        let not_yours: ApiError = MoveError::NotYours {
            role: Role::Asked,
            who: crate::testing::login("petra"),
        }
        .into();
        assert_eq!(not_yours.code, ErrorCode::NotAllowed);
        assert_eq!(not_yours.message, "Only petra, who was asked, can do this.");
        let not_now: ApiError = MoveError::NotNow {
            kind: MoveKind::AskBack,
            state: "answered",
        }
        .into();
        assert_eq!(not_now.code, ErrorCode::InvalidTransition);
        let invalid: ApiError =
            MoveError::Invalid(vec![Problem::new("text", "The answer is empty.")]).into();
        assert_eq!(invalid.code, ErrorCode::InvalidInput);
        assert_eq!(invalid.problems.len(), 1);

        let not_the_asker: ApiError = NoticeError::NotTheAsker {
            asker: crate::testing::login("sam"),
        }
        .into();
        assert_eq!(not_the_asker.code, ErrorCode::NotAllowed);
        let told: ApiError = NoticeError::AlreadyTold {
            by: crate::testing::device("mac"),
        }
        .into();
        assert_eq!(told.code, ErrorCode::InvalidTransition);
        assert_eq!(
            told.message,
            "Its threads are already told of this answer, by mac."
        );
        for refusal in [
            NoticeError::NoThreads,
            NoticeError::NothingHeld,
            NoticeError::NotAnswered { state: "withdrawn" },
        ] {
            assert_eq!(ApiError::from(refusal).code, ErrorCode::InvalidTransition);
        }
        let other: ApiError = NoticeError::NotTheHolder {
            by: crate::testing::device("mac"),
        }
        .into();
        assert_eq!(other.code, ErrorCode::NotAllowed);
    }

    #[test]
    fn should_map_the_refusals_of_an_epic() {
        use crate::ids::EpicId;
        use crate::roadmap::{IssueRef, Item};

        let issue = Item::Issue {
            repo: crate::testing::repo("dashpay/platform"),
            number: 7100,
        };
        let conflict: ApiError = EpicError::VersionConflict {
            expected: 1,
            actual: 3,
        }
        .into();
        assert_eq!(conflict.code, ErrorCode::VersionConflict);
        assert_eq!(conflict.current_version, Some(3));
        assert_eq!(
            conflict.message,
            "The epic has changed since it was read: it is at version 3, not 1."
        );
        let invalid: ApiError =
            EpicError::Invalid(vec![Problem::new("title", "The title is empty.")]).into();
        assert_eq!(invalid.code, ErrorCode::InvalidInput);
        assert_eq!(invalid.problems.len(), 1);

        let twice: ApiError = EpicError::AlreadyJoined {
            item: issue.clone(),
        }
        .into();
        assert_eq!(twice.code, ErrorCode::InvalidInput);
        assert_eq!(twice.problems[0].field, "item");
        assert_eq!(
            twice.problems[0].message,
            "Issue dashpay/platform#7100 is already in this epic."
        );
        let absent: ApiError = EpicError::NotJoined {
            item: issue.clone(),
        }
        .into();
        assert_eq!(absent.code, ErrorCode::InvalidInput);

        // In another epic: refused, with the way past it named.
        let elsewhere: ApiError = EpicError::InAnotherEpic {
            item: issue,
            other: EpicId::numbered(2),
        }
        .into();
        assert_eq!(elsewhere.code, ErrorCode::InvalidTransition);
        assert_eq!(elsewhere.problems.len(), 1);
        assert_eq!(elsewhere.problems[0].field, "move");
        assert_eq!(
            elsewhere.message,
            "Issue dashpay/platform#7100 is already in epic R-2. An issue or a pull request belongs to one epic. Move it here to take it out of R-2."
        );
        let taken: ApiError = EpicError::AnchorTaken {
            anchor: IssueRef {
                repo: crate::testing::repo("dashpay/platform"),
                number: 7005,
            },
            other: EpicId::numbered(4),
        }
        .into();
        let missing: ApiError = EpicError::NoSuchEpic(EpicId::numbered(9)).into();
        assert_eq!(missing.code, ErrorCode::NotFound);
        assert_eq!(missing.message, "There is no epic R-9.");
        assert_eq!(taken.code, ErrorCode::InvalidInput);
        assert_eq!(taken.problems[0].field, "anchor");
        assert_eq!(
            taken.message,
            "anchor: Epic R-4 is already the GitHub issue dashpay/platform#7005."
        );
    }

    #[test]
    fn should_map_missing_parts_and_bad_ids() {
        let missing: ApiError = RuleError::NoSuchOption(option_id("Z")).into();
        assert_eq!(missing.code, ErrorCode::NotFound);
        assert_eq!(missing.message, "The decision has no option Z.");
        let bad: ApiError = DecisionId::parse("nope").unwrap_err().into();
        assert_eq!(bad.code, ErrorCode::InvalidInput);
        assert_eq!(bad.message, "\"nope\" is not a valid decision id.");
    }
}
