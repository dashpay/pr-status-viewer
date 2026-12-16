//! Inbox drafts: decisions a sweeper found written as prose at the end of a
//! thread's turn. A person confirms each into a decision or dismisses it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::filing::NewDecision;
use crate::ids::{DecisionId, DraftId, Login, ThreadId};
use crate::limits::{MAX_QUOTE_CHARS, MAX_SHORT_REASON_CHARS};
use crate::validate::{Problem, Problems};

/// A decision a sweeper thinks it found, waiting for a person to look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxDraft {
    /// Its id, given by the store.
    pub id: DraftId,
    /// The filing the sweeper proposes. It may be incomplete: it is checked
    /// in full only when it is confirmed.
    pub filing: NewDecision,
    /// The thread whose message the decision was found in.
    pub source_thread: ThreadId,
    /// The text it was found in, quoted as written.
    pub quote: String,
    /// Whose inbox it is in: the person the thread works for.
    pub owner: Login,
    /// When the sweeper found it.
    pub found_at: DateTime<Utc>,
    /// Where it stands.
    pub state: DraftState,
}

/// Where a draft stands. In JSON it is an object tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DraftState {
    /// Nobody has looked at it yet.
    New,
    /// A person confirmed it and it became a decision.
    Confirmed {
        /// The decision it became.
        decision: DecisionId,
        /// When.
        at: DateTime<Utc>,
    },
    /// A person said it is not a decision to file. The reason is kept as
    /// guidance for the next sweep.
    Dismissed {
        /// Why, in the person's words.
        reason: String,
        /// When.
        at: DateTime<Utc>,
    },
}

/// A draft that has already been confirmed or dismissed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("this draft has already been confirmed or dismissed")]
pub struct DraftSettled;

impl InboxDraft {
    /// True while nobody has confirmed or dismissed it.
    pub fn is_new(&self) -> bool {
        self.state == DraftState::New
    }

    /// Marks the draft as confirmed into `decision`.
    pub fn confirm(
        &mut self,
        decision: DecisionId,
        now: DateTime<Utc>,
    ) -> Result<(), DraftSettled> {
        if !self.is_new() {
            return Err(DraftSettled);
        }
        self.state = DraftState::Confirmed { decision, at: now };
        Ok(())
    }

    /// Marks the draft as dismissed. The reason is trimmed and cut to its
    /// size limit.
    pub fn dismiss(&mut self, reason: &str, now: DateTime<Utc>) -> Result<(), DraftSettled> {
        if !self.is_new() {
            return Err(DraftSettled);
        }
        self.state = DraftState::Dismissed {
            reason: reason.trim().chars().take(MAX_SHORT_REASON_CHARS).collect(),
            at: now,
        };
        Ok(())
    }
}

/// Checks what a sweeper sends with a draft: a quote that says something
/// and fits its limit, and a proposed question. The proposed filing is not
/// checked further here, because a person completes it before confirming.
pub fn draft_problems(filing: &NewDecision, quote: &str) -> Vec<Problem> {
    let mut problems = Problems::default();
    problems.text("quote", "The quote", quote, MAX_QUOTE_CHARS);
    if filing.question.trim().is_empty() {
        problems.add("filing.question", "The question is empty.");
    }
    problems.into_vec()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::{at, filing, login, thread};

    fn draft() -> InboxDraft {
        InboxDraft {
            id: DraftId::parse("i1").unwrap(),
            filing: filing(),
            source_thread: thread("t1"),
            quote: "Should I use the plain server or the container host?".to_owned(),
            owner: login("sam"),
            found_at: at(0),
            state: DraftState::New,
        }
    }

    #[test]
    fn should_confirm_a_new_draft_into_a_decision_once() {
        let mut draft = draft();
        assert!(draft.is_new());
        assert_eq!(draft.confirm(DecisionId::service(5), at(1)), Ok(()));
        assert_eq!(
            draft.state,
            DraftState::Confirmed {
                decision: DecisionId::service(5),
                at: at(1)
            }
        );
        assert_eq!(
            draft.confirm(DecisionId::service(6), at(2)),
            Err(DraftSettled)
        );
        assert_eq!(draft.dismiss("Changed my mind.", at(2)), Err(DraftSettled));
    }

    #[test]
    fn should_dismiss_a_new_draft_with_its_reason() {
        let mut draft = draft();
        assert_eq!(
            draft.dismiss("  The agent can choose this itself. ", at(1)),
            Ok(())
        );
        assert_eq!(
            draft.state,
            DraftState::Dismissed {
                reason: "The agent can choose this itself.".to_owned(),
                at: at(1)
            }
        );
        assert_eq!(
            draft.confirm(DecisionId::service(5), at(2)),
            Err(DraftSettled)
        );
    }

    #[test]
    fn should_ask_a_draft_for_a_quote_and_a_question() {
        assert_eq!(draft_problems(&filing(), "Found here."), Vec::new());
        let mut empty = filing();
        empty.question = " ".to_owned();
        empty.options.clear();
        let problems = draft_problems(&empty, "");
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        // The missing options are not this check's business.
        assert_eq!(fields, vec!["quote", "filing.question"]);
    }

    #[test]
    fn should_write_draft_states_tagged_by_state() {
        let json = serde_json::to_value(draft()).unwrap();
        assert_eq!(json["state"], serde_json::json!({"state": "new"}));
        assert_eq!(json["sourceThread"], "t1");
        assert_eq!(serde_json::from_value::<InboxDraft>(json).unwrap(), draft());
    }
}
