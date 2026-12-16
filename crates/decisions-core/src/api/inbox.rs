//! Calls about the inbox of drafts a sweeper found.

use serde::{Deserialize, Serialize};

use crate::api::DecisionView;
use crate::filing::NewDecision;
use crate::ids::{IdempotencyKey, ThreadId};
use crate::inbox::{DraftState, InboxDraft};

/// Puts a draft in the caller's inbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDraftRequest {
    /// Made up once per draft and sent again with every retry, so a sweep
    /// that runs twice over the same message leaves one draft. A sweeper
    /// can build it from the thread and the message it read.
    pub key: IdempotencyKey,
    /// The decision the sweeper proposes. It may be incomplete.
    pub filing: NewDecision,
    /// The thread whose message it was found in.
    pub source_thread: ThreadId,
    /// The text it was found in, quoted as written.
    pub quote: String,
}

/// The answer to filing a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDraftResponse {
    /// The draft, or the one this key filed before.
    pub draft: InboxDraft,
    /// True when this key had already filed it.
    pub already_existed: bool,
}

/// Which drafts to list. Sent as a query string. Answers with a
/// [`crate::api::Page`] of [`InboxDraft`], newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDraftsQuery {
    /// Only drafts in this state. New ones when not given.
    pub state: Option<DraftFilter>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// A draft state to list by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DraftFilter {
    /// Drafts nobody has looked at.
    #[default]
    New,
    /// Drafts that became decisions.
    Confirmed,
    /// Drafts that were dismissed. A sweeper reads these as guidance.
    Dismissed,
}

impl DraftFilter {
    /// True when a draft in `state` passes the filter.
    pub fn allows(self, state: &DraftState) -> bool {
        matches!(
            (self, state),
            (DraftFilter::New, DraftState::New)
                | (DraftFilter::Confirmed, DraftState::Confirmed { .. })
                | (DraftFilter::Dismissed, DraftState::Dismissed { .. })
        )
    }
}

/// Confirms a draft: it is filed as a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmDraftRequest {
    /// The filing as the person completed it. The draft's own proposal is
    /// used when this is not given. Either must pass the checks every
    /// filing passes.
    pub filing: Option<NewDecision>,
}

/// The answer to confirming a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmDraftResponse {
    /// The draft, now confirmed.
    pub draft: InboxDraft,
    /// The decision it became.
    pub decision: DecisionView,
}

/// Dismisses a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DismissDraftRequest {
    /// Why it is not a decision to file.
    pub reason: String,
}

/// One draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftResponse {
    /// The draft as it is now.
    pub draft: InboxDraft,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::DecisionId;
    use crate::testing::at;

    #[test]
    fn should_filter_drafts_by_state() {
        let confirmed = DraftState::Confirmed {
            decision: DecisionId::service(1),
            at: at(0),
        };
        let dismissed = DraftState::Dismissed {
            reason: "Not mine.".to_owned(),
            at: at(0),
        };
        assert!(DraftFilter::New.allows(&DraftState::New));
        assert!(!DraftFilter::New.allows(&confirmed));
        assert!(DraftFilter::Confirmed.allows(&confirmed));
        assert!(DraftFilter::Dismissed.allows(&dismissed));
        assert!(!DraftFilter::Dismissed.allows(&DraftState::New));
        assert_eq!(DraftFilter::default(), DraftFilter::New);
    }

    #[test]
    fn should_confirm_a_draft_as_proposed_when_no_filing_is_sent() {
        let request: ConfirmDraftRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(request.filing, None);
    }
}
