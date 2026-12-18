//! Calls about a person's own Slack nudges.

use serde::{Deserialize, Serialize};

use crate::nudge::{NudgeChange, NudgeRecord, NudgeSettings};

/// A person's nudge settings, whether the service sends nudges at all, and
/// what it last set out to send them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NudgeSettingsView {
    /// Their settings, or the defaults when they never set any.
    pub settings: NudgeSettings,
    /// True when the team's service is set up to send Slack messages.
    /// While it is false nothing is sent, whatever the settings say.
    pub delivery: bool,
    /// The nudges set out for them lately, newest first. Records only:
    /// the text of a message is never kept.
    pub recent: Vec<NudgeRecord>,
}

/// Changes the caller's own settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutNudgeSettingsRequest {
    /// The version of the settings the change was made against: 0 when
    /// none were ever set.
    pub expected_version: u64,
    /// The settings as they should be.
    #[serde(flatten)]
    pub change: NudgeChange,
}
