//! Identifiers. Each is a string newtype that can only be built through its
//! parser, so a value of the type is always well formed. They are written to
//! JSON as plain strings and checked again when JSON is read.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::decision::Visibility;

/// A string that is not a valid identifier of the named kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("\"{value}\" is not a valid {what}")]
pub struct IdError {
    /// What was expected, for example "decision id".
    pub what: &'static str,
    /// The start of the text that was refused (at most 60 characters).
    pub value: String,
}

impl IdError {
    fn new(what: &'static str, value: &str) -> Self {
        Self {
            what,
            value: value.chars().take(60).collect(),
        }
    }
}

/// Which store a decision lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StoreKind {
    /// The team's service. Its ids look like `D-12`, or `S-13` for a
    /// restricted decision.
    Service,
    /// The local store on one person's computer. Its ids look like `L-3`.
    Local,
}

/// Defines a checked string newtype: the type, its parser and its string
/// conversions, serde and JSON Schema. Equality is added separately.
macro_rules! text_id {
    (
        $(#[doc = $doc:literal])*
        $name:ident, $what:literal, $pattern:literal, $check:path
    ) => {
        $(#[doc = $doc])*
        #[derive(Debug, Clone, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Parses the text, refusing anything that is not well formed.
            pub fn parse(text: &str) -> Result<Self, IdError> {
                if $check(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(IdError::new($what, text))
                }
            }

            /// The text as it was given.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, IdError> {
                Self::parse(text)
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;

            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn schema_id() -> Cow<'static, str> {
                concat!("decisions_core::ids::", stringify!($name)).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                // The type's own doc comment, as one line.
                let description = [$($doc),*]
                    .iter()
                    .map(|line| line.trim())
                    .collect::<Vec<_>>()
                    .join(" ");
                json_schema!({
                    "type": "string",
                    "description": description,
                    "pattern": $pattern,
                })
            }
        }
    };
}

/// Compares the newtype exactly, character by character.
macro_rules! exact_eq {
    ($name:ident) => {
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.0 == other.0
            }
        }

        impl Eq for $name {}

        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.0.hash(state);
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $name {
            fn cmp(&self, other: &Self) -> Ordering {
                self.0.cmp(&other.0)
            }
        }
    };
}

/// Compares the newtype without regard to ASCII letter case, as GitHub does
/// for logins and repository names. The original casing is kept for display.
macro_rules! caseless_eq {
    ($name:ident) => {
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.0.eq_ignore_ascii_case(&other.0)
            }
        }

        impl Eq for $name {}

        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) {
                for byte in self.0.bytes() {
                    state.write_u8(byte.to_ascii_lowercase());
                }
                state.write_u8(0xff);
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $name {
            fn cmp(&self, other: &Self) -> Ordering {
                let left = self.0.bytes().map(|b| b.to_ascii_lowercase());
                let right = other.0.bytes().map(|b| b.to_ascii_lowercase());
                left.cmp(right)
            }
        }
    };
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn is_token(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.chars().all(is_token_char)
}

fn is_plain_token(text: &str) -> bool {
    is_token(text, 64)
}

fn is_option_id(text: &str) -> bool {
    is_token(text, 12)
}

fn is_idempotency_key(text: &str) -> bool {
    (8..=128).contains(&text.len())
        && text
            .chars()
            .all(|c| is_token_char(c) || c == '.' || c == ':')
}

fn is_opaque(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 200
        && text
            .chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '/')
}

fn is_login(text: &str) -> bool {
    (1..=39).contains(&text.len())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

fn is_repo(text: &str) -> bool {
    let Some((owner, name)) = text.split_once('/') else {
        return false;
    };
    is_login(owner)
        && (1..=100).contains(&name.len())
        && name.chars().all(|c| is_token_char(c) || c == '.')
        && name != "."
        && name != ".."
}

fn is_commit(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// A branch name as a person types it for git: 1 to 100 letters, digits,
/// `.`, `_`, `-` or `/`, starting with a letter or a digit, with no `..`,
/// no `//`, and not ending in `/`, `.` or `.lock`. Narrower than git's own
/// rule, so that it can never be read as a flag, a range or a path out of
/// the repository.
fn is_branch(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        && !text.contains("..")
        && !text.contains("//")
        && !text.contains("/.")
        && !text.ends_with('/')
        && !text.ends_with('.')
        && !text.ends_with(".lock")
}

fn decision_number(text: &str) -> Option<(StoreKind, u64)> {
    let (store, digits) = match text.split_at_checked(2)? {
        ("D-" | "S-", rest) => (StoreKind::Service, rest),
        ("L-", rest) => (StoreKind::Local, rest),
        _ => return None,
    };
    // Canonical decimal only, so one decision has exactly one spelling.
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok().map(|number| (store, number))
}

fn is_decision_id(text: &str) -> bool {
    decision_number(text).is_some()
}

text_id!(
    /// The id of a decision. The letter says who can read it: `D-<number>`
    /// is a team decision and `S-<number>` a restricted one, both kept in
    /// the team's service, and `L-<number>` is kept in a local store on one
    /// person's computer. The number starts at 1 and has no leading zeros.
    /// The service numbers its decisions in one row, whatever their type,
    /// so `D-57` and `S-57` name the same decision.
    DecisionId,
    "decision id",
    "^[DSL]-[1-9][0-9]*$",
    is_decision_id
);

/// Two ids are equal when they name the same decision: the same number in
/// the same store. The letter of a service id is left out, because a
/// decision keeps its number when its type changes, and what was written
/// about it before still says the old letter.
impl PartialEq for DecisionId {
    fn eq(&self, other: &Self) -> bool {
        self.place() == other.place()
    }
}

impl Eq for DecisionId {}

impl Hash for DecisionId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.place().hash(state);
    }
}

impl PartialOrd for DecisionId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The service's before a local store's, and by number within each.
impl Ord for DecisionId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.place().cmp(&other.place())
    }
}

impl DecisionId {
    fn place(&self) -> (bool, u64) {
        (self.store() == StoreKind::Local, self.number())
    }

    /// The same decision, with the letter its type has. A local id stays
    /// as it is: its number is another store's.
    pub fn typed(&self, visibility: Visibility) -> Self {
        match (self.store(), visibility) {
            (StoreKind::Service, Visibility::Team) => Self::service(self.number()),
            (StoreKind::Service, Visibility::Restricted) => Self::restricted(self.number()),
            _ => self.clone(),
        }
    }

    /// The one spelling a store files the decision's rows under, whatever
    /// its type is now: `D-<number>` in the service, `L-<number>` in a
    /// local store.
    pub fn key(&self) -> String {
        self.typed(Visibility::Team).0
    }

    /// The id the team's service gives its `number`th decision when it is a
    /// restricted one. Zero is treated as one.
    pub fn restricted(number: u64) -> Self {
        Self(format!("S-{}", number.max(1)))
    }

    /// True when the id is written as a restricted decision's. One written
    /// as a team decision's may have become restricted since.
    pub fn says_restricted(&self) -> bool {
        self.0.starts_with("S-")
    }

    /// The id the team's service gives its `number`th decision when it is a
    /// team decision. Zero is treated as one.
    pub fn service(number: u64) -> Self {
        Self(format!("D-{}", number.max(1)))
    }

    /// The id a local store gives its `number`th decision. Zero
    /// is treated as one.
    pub fn local(number: u64) -> Self {
        Self(format!("L-{}", number.max(1)))
    }

    /// Which store the decision belongs to.
    pub fn store(&self) -> StoreKind {
        if self.0.starts_with("L-") {
            StoreKind::Local
        } else {
            StoreKind::Service
        }
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        decision_number(&self.0).map_or(1, |(_, number)| number)
    }
}

fn expectation_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("E-")?;
    // Canonical decimal only, as for a decision id.
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn is_expectation_id(text: &str) -> bool {
    expectation_number(text).is_some()
}

text_id!(
    /// The id of an expectation: `E-<number>`. The number starts at 1 and
    /// has no leading zeros. An expectation is always between two parties,
    /// so it lives only in the team's service and has no local form.
    ExpectationId,
    "expectation id",
    "^E-[1-9][0-9]*$",
    is_expectation_id
);
exact_eq!(ExpectationId);

impl ExpectationId {
    /// The id the team's service gives its `number`th expectation. Zero is
    /// treated as one.
    pub fn numbered(number: u64) -> Self {
        Self(format!("E-{}", number.max(1)))
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        expectation_number(&self.0).unwrap_or(1)
    }
}

fn question_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("Q-")?;
    // Canonical decimal only, as for a decision id.
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn is_question_id(text: &str) -> bool {
    question_number(text).is_some()
}

text_id!(
    /// The id of a question one person asks another: `Q-<number>`. The
    /// number starts at 1 and has no leading zeros. A question is always
    /// between two people, so it lives only in the team's service and has
    /// no local form.
    QuestionId,
    "question id",
    "^Q-[1-9][0-9]*$",
    is_question_id
);
exact_eq!(QuestionId);

impl QuestionId {
    /// The id the team's service gives its `number`th question. Zero is
    /// treated as one.
    pub fn numbered(number: u64) -> Self {
        Self(format!("Q-{}", number.max(1)))
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        question_number(&self.0).unwrap_or(1)
    }
}

fn is_team_name(text: &str) -> bool {
    (1..=39).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

text_id!(
    /// The short name of a team in the register, such as `mobile`: 1 to 39
    /// lower-case letters, digits or hyphens, not starting or ending with a
    /// hyphen.
    TeamName,
    "team name",
    "^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$",
    is_team_name
);
exact_eq!(TeamName);

fn epic_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("R-")?;
    // Canonical decimal only, as for a decision id.
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn is_epic_id(text: &str) -> bool {
    epic_number(text).is_some()
}

text_id!(
    /// The id of a roadmap epic: `R-<number>`. The number starts at 1 and
    /// has no leading zeros. The roadmap is the team's shared plan, so an
    /// epic lives only in the team's service and has no local form. `E-`
    /// is an expectation, so an epic takes `R-`, for roadmap.
    EpicId,
    "epic id",
    "^R-[1-9][0-9]*$",
    is_epic_id
);
exact_eq!(EpicId);

impl EpicId {
    /// The id the team's service gives its `number`th epic. Zero is
    /// treated as one.
    pub fn numbered(number: u64) -> Self {
        Self(format!("R-{}", number.max(1)))
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        epic_number(&self.0).unwrap_or(1)
    }
}

fn meeting_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("M-")?;
    // Canonical decimal only, as for a decision id.
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn is_meeting_id(text: &str) -> bool {
    meeting_number(text).is_some()
}

text_id!(
    /// The id of a meeting whose drafts wait for its owner: `M-<number>`.
    /// The number starts at 1 and has no leading zeros. A meeting lives
    /// only in the team's service and has no local form; only the person
    /// who brought it in sees it.
    MeetingId,
    "meeting id",
    "^M-[1-9][0-9]*$",
    is_meeting_id
);
exact_eq!(MeetingId);

impl MeetingId {
    /// The id the team's service gives its `number`th meeting. Zero is
    /// treated as one.
    pub fn numbered(number: u64) -> Self {
        Self(format!("M-{}", number.max(1)))
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        meeting_number(&self.0).unwrap_or(1)
    }
}

fn meeting_draft_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix('d')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn is_meeting_draft_id(text: &str) -> bool {
    meeting_draft_number(text).is_some_and(|number| number <= 999)
}

text_id!(
    /// The id of one draft within its meeting: `d<number>`, numbered from
    /// 1 in the order the drafting thread reported them.
    MeetingDraftId,
    "meeting draft id",
    "^d[1-9][0-9]{0,2}$",
    is_meeting_draft_id
);
exact_eq!(MeetingDraftId);

impl MeetingDraftId {
    /// The id of the `number`th draft of a meeting. Zero is treated as
    /// one, and a number above 999 as 999.
    pub fn numbered(number: u64) -> Self {
        Self(format!("d{}", number.clamp(1, 999)))
    }

    /// The number after the prefix.
    pub fn number(&self) -> u64 {
        meeting_draft_number(&self.0).unwrap_or(1)
    }
}

text_id!(
    /// The short name of a roadmap category, such as `pqai`: 1 to 39
    /// lower-case letters, digits or hyphens, not starting or ending with
    /// a hyphen. The same form as a team's name.
    CategoryName,
    "category name",
    "^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$",
    is_team_name
);
exact_eq!(CategoryName);

text_id!(
    /// A key the filer makes up once per filing and sends with every retry
    /// of it, so a filing sent twice (for example from an offline outbox)
    /// creates one decision. 8 to 128 characters: letters, digits, `.`,
    /// `_`, `:` and `-`. A UUID fits.
    IdempotencyKey,
    "idempotency key",
    "^[A-Za-z0-9._:-]{8,128}$",
    is_idempotency_key
);
exact_eq!(IdempotencyKey);

text_id!(
    /// The id of an option within its decision: short, such as `A`. 1 to 12
    /// letters, digits, `_` or `-`.
    OptionId,
    "option id",
    "^[A-Za-z0-9_-]{1,12}$",
    is_option_id
);
exact_eq!(OptionId);

text_id!(
    /// The id of a link within its decision. 1 to 64 letters, digits, `_`
    /// or `-`.
    LinkId,
    "link id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(LinkId);

impl LinkId {
    /// The link id that is just this number, as decisions number their
    /// links: `1`, `2` and so on.
    pub fn numbered(number: u64) -> Self {
        Self(number.to_string())
    }
}

text_id!(
    /// The id of an action. 1 to 64 letters, digits, `_` or `-`.
    ActionId,
    "action id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(ActionId);

text_id!(
    /// The id of a grading job. 1 to 64 letters, digits, `_` or `-`.
    JobId,
    "job id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(JobId);

text_id!(
    /// The id of one run of the roadmap's automatic grouping. 1 to 64
    /// letters, digits, `_` or `-`.
    GroupingRunId,
    "grouping run id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(GroupingRunId);

text_id!(
    /// The id of one run of a roadmap job, such as "What's left?" asked of
    /// an epic or a category. 1 to 64 letters, digits, `_` or `-`.
    RoadmapRunId,
    "roadmap run id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(RoadmapRunId);

text_id!(
    /// The id of a history event. 1 to 64 letters, digits, `_` or `-`.
    EventId,
    "event id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(EventId);

text_id!(
    /// The id of a device: one computer or phone that holds a token. 1 to
    /// 64 letters, digits, `_` or `-`.
    DeviceId,
    "device id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(DeviceId);

text_id!(
    /// The id of an inbox draft. 1 to 64 letters, digits, `_` or `-`.
    DraftId,
    "draft id",
    "^[A-Za-z0-9_-]{1,64}$",
    is_plain_token
);
exact_eq!(DraftId);

text_id!(
    /// The id of a T3 Code thread, as T3 Code gives it. Not ours to shape:
    /// any text of 1 to 200 characters without spaces, control characters
    /// or `/`.
    ThreadId,
    "thread id",
    "^[^\\s/]{1,200}$",
    is_opaque
);
exact_eq!(ThreadId);

text_id!(
    /// The id of a T3 Code question card (a pending request), as T3 Code
    /// gives it. Any text of 1 to 200 characters without spaces, control
    /// characters or `/`.
    CardId,
    "question card id",
    "^[^\\s/]{1,200}$",
    is_opaque
);
exact_eq!(CardId);

text_id!(
    /// A GitHub login: 1 to 39 letters, digits or hyphens, not starting or
    /// ending with a hyphen. Two logins are equal when they differ only in
    /// letter case, as on GitHub.
    Login,
    "GitHub login",
    "^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$",
    is_login
);
caseless_eq!(Login);

text_id!(
    /// A GitHub repository as `owner/name`, such as `dashpay/platform`.
    /// Equal without regard to letter case, as on GitHub.
    Repo,
    "repository (owner/name)",
    "^[A-Za-z0-9-]{1,39}/[A-Za-z0-9._-]{1,100}$",
    is_repo
);
caseless_eq!(Repo);

text_id!(
    /// A git commit id: 7 to 64 hexadecimal digits. Equal without regard to
    /// letter case. Use the full id whenever it is known: a short id is not
    /// equal to the full one.
    CommitSha,
    "commit id",
    "^[0-9A-Fa-f]{7,64}$",
    is_commit
);
caseless_eq!(CommitSha);

text_id!(
    /// A branch of a git repository, such as `v5.2-dev`: 1 to 100 letters,
    /// digits, `.`, `_`, `-` or `/`, starting with a letter or a digit, with
    /// no `..` or `//`, and not ending in `/`, `.` or `.lock`.
    BranchName,
    "branch name",
    "^[A-Za-z0-9][A-Za-z0-9._/-]{0,99}$",
    is_branch
);
exact_eq!(BranchName);

impl Repo {
    /// A repository written in the code, such as `dashpay/platform`. Only
    /// for names a test checks parse: the text is not checked here.
    pub(crate) fn from_static(text: &'static str) -> Self {
        Self(text.to_owned())
    }
}

fn is_slack_user(text: &str) -> bool {
    (text.starts_with('U') || text.starts_with('W'))
        && (3..=24).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

text_id!(
    /// A Slack member ID, as Slack shows it under a profile's "Copy member
    /// ID": `U` (or `W` in an Enterprise Grid) and then capital letters and
    /// digits, such as `U012AB3CD`. Not a name: a name can change, and
    /// anyone can take one that was given up.
    SlackUserId,
    "Slack member ID",
    "^[UW][A-Z0-9]{2,23}$",
    is_slack_user
);
exact_eq!(SlackUserId);

impl CommitSha {
    /// True when the two name the same commit as far as can be told: they
    /// are equal, or one is a shortened form of the other.
    pub fn same_commit(&self, other: &CommitSha) -> bool {
        let (short, long) = if self.0.len() <= other.0.len() {
            (&self.0, &other.0)
        } else {
            (&other.0, &self.0)
        };
        long.as_bytes()[..short.len()].eq_ignore_ascii_case(short.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn should_parse_service_and_local_decision_ids() {
        let service = DecisionId::parse("D-12").unwrap();
        let local = DecisionId::parse("L-12").unwrap();
        assert_eq!(service.store(), StoreKind::Service);
        assert_eq!(local.store(), StoreKind::Local);
        assert_eq!(service.number(), 12);
        assert_eq!(local.number(), 12);
        assert_ne!(service, local);
        assert_eq!(service, DecisionId::service(12));
        assert_eq!(local, DecisionId::local(12));
    }

    #[test]
    fn should_know_a_decision_by_its_number_whatever_its_type_is_now() {
        let team = DecisionId::parse("D-12").unwrap();
        let restricted = DecisionId::parse("S-12").unwrap();
        // One decision of the service, written before and after it changed.
        assert_eq!(team, restricted);
        assert_eq!(
            HashSet::from([team.clone()]),
            HashSet::from([restricted.clone()])
        );
        assert_eq!(team.cmp(&restricted), Ordering::Equal);
        assert_ne!(restricted, DecisionId::local(12));
        assert_ne!(restricted, DecisionId::restricted(13));
        // Each keeps its spelling, and is filed under one.
        assert_eq!(restricted.to_string(), "S-12");
        assert_eq!(restricted.key(), "D-12");
        assert_eq!(DecisionId::local(3).key(), "L-3");
        assert!(restricted.says_restricted() && !team.says_restricted());
        assert_eq!(team.typed(Visibility::Restricted).as_str(), "S-12");
        assert_eq!(restricted.typed(Visibility::Team).as_str(), "D-12");
        assert_eq!(DecisionId::local(3).typed(Visibility::Team).as_str(), "L-3");
        for bad in ["S-0", "S-012", "s-1", "R-1", "P-1", "S1", "é-1", "S"] {
            assert!(DecisionId::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_parse_expectation_ids_in_one_spelling_only() {
        let id = ExpectationId::parse("E-12").unwrap();
        assert_eq!(id.number(), 12);
        assert_eq!(id, ExpectationId::numbered(12));
        assert_eq!(ExpectationId::numbered(0).as_str(), "E-1");
        for bad in [
            "", "E-", "E-0", "E-012", "e-1", "E1", "D-1", "L-1", "E-1 ", "E--1",
        ] {
            assert!(ExpectationId::parse(bad).is_err(), "{bad:?} was accepted");
        }
        // A decision id is never an expectation id, and the other way round.
        assert!(DecisionId::parse("E-1").is_err());
    }

    #[test]
    fn should_take_a_branch_name_that_git_cannot_read_as_anything_else() {
        for good in [
            "v5.2-dev",
            "master",
            "feat/qa-runs",
            "release_1.0",
            "v6.0-dev",
        ] {
            assert!(BranchName::parse(good).is_ok(), "{good:?} was refused");
        }
        for bad in [
            "",
            "-x",
            "--upload-pack=evil",
            "a..b",
            "a//b",
            "a/",
            "a.",
            "a.lock",
            "a/.hidden",
            "/abs",
            ".hidden",
            "a b",
            "a~1",
            "a^",
            "a:b",
            "a@{1}",
            "origin\\main",
            &"x".repeat(101),
        ] {
            assert!(BranchName::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_take_a_slack_member_id_and_never_a_name() {
        for good in ["U012AB3CD", "W0123ABCDEF", "U07"] {
            assert!(SlackUserId::parse(good).is_ok(), "{good:?} was refused");
        }
        for bad in [
            "",
            "U",
            "U0",
            "u012ab3cd",
            "@sam",
            "sam",
            "C012AB3CD",
            "D012AB3CD",
            "U012 AB3CD",
            "U012AB3CD\n",
            "U0123456789ABCDEFGHIJKLMN",
        ] {
            assert!(SlackUserId::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_parse_question_ids_in_one_spelling_only() {
        let id = QuestionId::parse("Q-12").unwrap();
        assert_eq!(id.number(), 12);
        assert_eq!(id, QuestionId::numbered(12));
        assert_eq!(QuestionId::numbered(0).as_str(), "Q-1");
        assert_eq!(id.to_string(), "Q-12");
        for bad in [
            "", "Q-", "Q-0", "Q-012", "q-1", "Q1", "D-1", "E-1", "Q-1 ", "Q--1",
        ] {
            assert!(QuestionId::parse(bad).is_err(), "{bad:?} was accepted");
        }
        // A question id names neither a decision nor an expectation, and
        // the other way round.
        assert!(DecisionId::parse("Q-1").is_err());
        assert!(ExpectationId::parse("Q-1").is_err());
    }

    #[test]
    fn should_parse_epic_ids_in_one_spelling_only() {
        let id = EpicId::parse("R-12").unwrap();
        assert_eq!(id.number(), 12);
        assert_eq!(id, EpicId::numbered(12));
        assert_eq!(EpicId::numbered(0).as_str(), "R-1");
        assert_eq!(id.to_string(), "R-12");
        for bad in [
            "", "R-", "R-0", "R-012", "r-1", "R1", "D-1", "E-1", "Q-1", "R-1 ", "R--1",
        ] {
            assert!(EpicId::parse(bad).is_err(), "{bad:?} was accepted");
        }
        // An epic id names no decision, expectation or question, and the
        // other way round.
        assert!(DecisionId::parse("R-1").is_err());
        assert!(ExpectationId::parse("R-1").is_err());
        assert!(QuestionId::parse("R-1").is_err());
    }

    #[test]
    fn should_parse_meeting_and_meeting_draft_ids_in_one_spelling_only() {
        assert_eq!(MeetingId::parse("M-4").unwrap(), MeetingId::numbered(4));
        assert_eq!(MeetingId::numbered(0).as_str(), "M-1");
        assert_eq!(MeetingId::numbered(12).number(), 12);
        for bad in ["M-0", "M-04", "m-4", "M-", "M-4a", "D-4"] {
            assert!(MeetingId::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            MeetingDraftId::parse("d3").unwrap(),
            MeetingDraftId::numbered(3)
        );
        assert_eq!(MeetingDraftId::numbered(0).as_str(), "d1");
        assert_eq!(MeetingDraftId::numbered(5000).as_str(), "d999");
        for bad in ["d0", "d03", "D3", "d", "d1000", "3"] {
            assert!(MeetingDraftId::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn should_accept_only_short_lower_case_category_names() {
        for good in ["pqai", "core", "platform-sdk", "v3", "a"] {
            assert!(CategoryName::parse(good).is_ok(), "{good:?} was refused");
        }
        let long = "a".repeat(40);
        for bad in [
            "",
            "PQAI",
            "pq ai",
            "-pqai",
            "pqai-",
            "pq/ai",
            long.as_str(),
        ] {
            assert!(CategoryName::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_accept_only_short_lower_case_team_names() {
        for good in ["mobile", "core", "platform-sdk", "t3", "a"] {
            assert!(TeamName::parse(good).is_ok(), "{good:?} was refused");
        }
        let long = "a".repeat(40);
        for bad in [
            "",
            "Mobile",
            "mobile team",
            "-mobile",
            "mobile-",
            "mob/ile",
            long.as_str(),
        ] {
            assert!(TeamName::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_refuse_decision_ids_with_another_spelling() {
        for bad in [
            "",
            "D-",
            "D-0",
            "D-012",
            "d-1",
            "D1",
            "X-1",
            "D--1",
            "D-1 ",
            " D-1",
            "D-1a",
            "D-99999999999999999999999",
        ] {
            assert!(DecisionId::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_never_build_a_decision_id_numbered_zero() {
        assert_eq!(DecisionId::service(0).as_str(), "D-1");
        assert_eq!(DecisionId::local(0).as_str(), "L-1");
    }

    #[test]
    fn should_write_ids_as_plain_json_strings_and_check_them_on_read() {
        let id = DecisionId::service(7);
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"D-7\"");
        assert_eq!(serde_json::from_str::<DecisionId>("\"D-7\"").unwrap(), id);
        assert!(serde_json::from_str::<DecisionId>("\"7\"").is_err());
        assert!(serde_json::from_str::<OptionId>("\"\"").is_err());
        assert!(serde_json::from_str::<Login>("\"two words\"").is_err());
    }

    #[test]
    fn should_compare_logins_without_regard_to_case() {
        let a = Login::parse("QuantumExplorer").unwrap();
        let b = Login::parse("quantumexplorer").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.as_str(), "QuantumExplorer");
        let set: HashSet<Login> = [a, b].into_iter().collect();
        assert_eq!(set.len(), 1);
        assert_ne!(Login::parse("sam").unwrap(), Login::parse("sam-w").unwrap());
    }

    #[test]
    fn should_refuse_logins_github_would_refuse() {
        for bad in [
            "",
            "-sam",
            "sam-",
            "sam w",
            "sam_w",
            "sam/w",
            &"a".repeat(40),
        ] {
            assert!(Login::parse(bad).is_err(), "{bad:?} was accepted");
        }
        assert!(Login::parse(&"a".repeat(39)).is_ok());
    }

    #[test]
    fn should_parse_repositories_and_compare_them_without_regard_to_case() {
        let repo = Repo::parse("dashpay/platform").unwrap();
        assert_eq!(repo, Repo::parse("DashPay/Platform").unwrap());
        assert!(Repo::parse("dashpay/pr-status-viewer").is_ok());
        assert!(Repo::parse("dashpay/stale_prs.are.bad").is_ok());
        for bad in [
            "dashpay",
            "dashpay/",
            "/platform",
            "a/b/c",
            "dashpay/..",
            "dash pay/x",
        ] {
            assert!(Repo::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn should_parse_commit_ids() {
        let full = CommitSha::parse("5bb9691aa0b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5").unwrap();
        assert_eq!(
            full,
            CommitSha::parse("5BB9691AA0B1C2D3E4F5A6B7C8D9E0F1A2B3C4D5").unwrap()
        );
        assert!(CommitSha::parse("5bb9691").is_ok());
        assert!(CommitSha::parse("5bb969").is_err());
        assert!(CommitSha::parse("not-a-commit").is_err());
    }

    #[test]
    fn should_match_a_short_commit_id_with_its_full_form() {
        let full = CommitSha::parse("5bb9691aa0b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5").unwrap();
        let short = CommitSha::parse("5BB9691").unwrap();
        let other = CommitSha::parse("5bb9692").unwrap();
        assert!(full.same_commit(&short));
        assert!(short.same_commit(&full));
        assert!(full.same_commit(&full));
        assert!(!full.same_commit(&other));
        assert_ne!(full, short);
    }

    #[test]
    fn should_bound_idempotency_keys() {
        assert!(IdempotencyKey::parse("filing-2026-12-16-001").is_ok());
        assert!(IdempotencyKey::parse("thread:abc.1").is_ok());
        assert!(IdempotencyKey::parse("short").is_err());
        assert!(IdempotencyKey::parse("has a space in it").is_err());
        assert!(IdempotencyKey::parse(&"k".repeat(129)).is_err());
    }

    #[test]
    fn should_keep_option_ids_short() {
        assert!(OptionId::parse("A").is_ok());
        assert!(OptionId::parse("do-nothing").is_ok());
        assert!(OptionId::parse("").is_err());
        assert!(OptionId::parse("thirteen-char").is_err());
        assert!(OptionId::parse("A B").is_err());
    }

    #[test]
    fn should_accept_thread_ids_as_t3_gives_them() {
        assert!(ThreadId::parse("thr_01HZX4").is_ok());
        assert!(ThreadId::parse("afbe120f-5759-4af4-9140-ebeb1d632280").is_ok());
        assert!(ThreadId::parse("").is_err());
        assert!(ThreadId::parse("two words").is_err());
        assert!(ThreadId::parse("a/b").is_err());
    }

    #[test]
    fn should_cut_a_long_refused_value_in_the_error() {
        let error = ActionId::parse(&"!".repeat(500)).unwrap_err();
        assert_eq!(error.value.chars().count(), 60);
        assert_eq!(error.what, "action id");
    }
}
