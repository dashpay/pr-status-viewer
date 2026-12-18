//! Calls about meetings and the drafts a thread made of them. Every call
//! is the meeting owner's alone: nobody else learns that a meeting exists.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::DecisionView;
use crate::ids::IdempotencyKey;
use crate::meeting::{DraftFiling, DraftProposal, Meeting, NewMeeting, RecordRef};

/// A meeting as its owner sees it: the record with the drafts that ran
/// out of time shown expired, and what is worked out about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingView {
    /// The record. A draft left for too long is shown expired, with what
    /// it held erased, even before the store has written that down.
    pub meeting: Meeting,
    /// How many drafts still wait for the owner.
    pub new_drafts: u32,
    /// When the drafts still waiting expire.
    pub expires_at: DateTime<Utc>,
}

impl MeetingView {
    /// The view of `meeting` at `now`.
    pub fn of(meeting: &Meeting, now: DateTime<Utc>) -> Self {
        let mut meeting = meeting.clone();
        meeting.expire(now);
        Self {
            new_drafts: meeting.new_drafts(),
            expires_at: meeting.expires_at(),
            meeting,
        }
    }
}

/// Hands in a meeting with its drafts. The caller is its owner. Only the
/// app on the owner's own computer sends this, after its drafting thread
/// finished; the meeting text is never sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeetingRequest {
    /// Made up once per meeting and sent again with every retry, so a
    /// meeting handed in twice is kept once.
    pub key: IdempotencyKey,
    /// The meeting and its drafts.
    pub meeting: NewMeeting,
}

/// The answer to handing in a meeting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeetingResponse {
    /// The meeting, or the one this key handed in before.
    pub meeting: MeetingView,
    /// True when this key had already handed it in.
    pub already_existed: bool,
}

/// Which of the caller's meetings to list. Sent as a query string.
/// Answers with a [`crate::api::Page`] of [`MeetingView`], newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMeetingsQuery {
    /// Those with drafts that still wait when not given.
    pub show: Option<MeetingFilter>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// Which meetings a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingFilter {
    /// Those with a draft that still waits for the owner.
    #[default]
    Open,
    /// All of them.
    All,
}

impl MeetingFilter {
    /// True when `view` passes the filter.
    pub fn allows(self, view: &MeetingView) -> bool {
        match self {
            MeetingFilter::Open => view.new_drafts > 0,
            MeetingFilter::All => true,
        }
    }
}

/// The answer to reading or changing a meeting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingResponse {
    /// The meeting.
    pub meeting: MeetingView,
}

/// Replaces what a new draft proposes. Its kind stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditMeetingDraftRequest {
    /// The meeting's version the person was looking at.
    pub expected_version: u64,
    /// The proposal as the person changed it.
    pub proposal: DraftProposal,
}

/// Confirms a new draft: the record is filed by the caller, through the
/// same rules as any filing, and the draft is erased.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmMeetingDraftRequest {
    /// The meeting's version the person was looking at.
    pub expected_version: u64,
    /// The record as the person completed it, of the draft's kind. A
    /// decision is filed for the team. When left out, the draft's own
    /// proposal is filed as it stands, which an expectation or a question
    /// can be and a decision cannot.
    #[serde(default)]
    pub filing: Option<DraftFiling>,
}

/// The answer to confirming a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmMeetingDraftResponse {
    /// The meeting after the change.
    pub meeting: MeetingView,
    /// The record the draft became.
    pub record: RecordRef,
    /// The decision, when the record is one.
    pub decision: Option<DecisionView>,
}

/// Throws a new draft away. What it held is erased.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardMeetingDraftRequest {
    /// The meeting's version the person was looking at.
    pub expected_version: u64,
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::ids::MeetingId;
    use crate::meeting::MeetingDraftState;
    use crate::meeting::testing::{morning, new_meeting};
    use crate::testing::login;

    #[test]
    fn should_show_drafts_left_too_long_as_expired_without_what_they_held() {
        let meeting = Meeting::from_filing(
            new_meeting(),
            MeetingId::numbered(1),
            login("sam"),
            morning(2026, 12, 18),
        )
        .unwrap();
        let fresh = MeetingView::of(&meeting, morning(2026, 12, 19));
        assert_eq!(fresh.new_drafts, 3);
        assert_eq!(
            fresh.expires_at,
            morning(2026, 12, 18) + TimeDelta::days(14)
        );
        assert!(MeetingFilter::Open.allows(&fresh));

        let late = MeetingView::of(&meeting, morning(2027, 1, 2));
        assert_eq!(late.new_drafts, 0);
        assert!(
            late.meeting.drafts.iter().all(
                |d| d.content.is_none() && matches!(d.state, MeetingDraftState::Expired { .. })
            )
        );
        assert!(!MeetingFilter::Open.allows(&late));
        assert!(MeetingFilter::All.allows(&late));
    }

    #[test]
    fn should_read_a_confirmation_without_a_filing() {
        let request: ConfirmMeetingDraftRequest =
            serde_json::from_value(serde_json::json!({"expectedVersion": 3})).unwrap();
        assert_eq!(request.filing, None);
    }
}
