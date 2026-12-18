//! The call that reads the feed: the team's open and recently closed
//! decisions, questions and expectations, for other tools. Its answer is
//! [`crate::feed::FeedPage`].

use serde::{Deserialize, Serialize};

use crate::feed::FeedKind;

/// Which part of the feed to read. Sent as a query string; every field may
/// be left out.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFeedQuery {
    /// Only this kind: `decision`, `question` or `expectation`. All three
    /// when not given.
    pub kind: Option<FeedKind>,
    /// Only those that this issue or pull request waits on, written as
    /// `owner/name#123`: they name it in `blocks`, or concern a roadmap
    /// epic whose GitHub issue it is.
    pub blocks: Option<String>,
    /// How many days a closed one stays in the feed after it closed: 14
    /// when not given, 90 at most. `0` keeps only the open ones.
    pub closed_within_days: Option<u32>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many items to return: 50 when not given, 200 at most.
    pub limit: Option<u32>,
}
