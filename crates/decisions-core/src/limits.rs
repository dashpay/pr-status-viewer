//! Size limits, all in one place. Text is measured in characters, not bytes.

/// Longest question.
pub const MAX_QUESTION_CHARS: usize = 300;
/// Longest "why it matters".
pub const MAX_WHY_CHARS: usize = 1_000;
/// Longest area name.
pub const MAX_AREA_CHARS: usize = 60;
/// Fewest options a decision can have.
pub const MIN_OPTIONS: usize = 2;
/// Most options a decision can have, counting the ones a grader added.
pub const MAX_OPTIONS: usize = 12;
/// Longest option title.
pub const MAX_OPTION_TITLE_CHARS: usize = 120;
/// Longest "what it means" or "what happens next" of an option.
pub const MAX_OPTION_TEXT_CHARS: usize = 2_000;
/// Most pros, and most cons, on one option or one grade.
pub const MAX_POINTS: usize = 20;
/// Longest single pro or con.
pub const MAX_POINT_CHARS: usize = 500;
/// Longest reason for a pick.
pub const MAX_REASON_CHARS: usize = 2_000;
/// Longest note on an outcome, and longest free answer.
pub const MAX_NOTE_CHARS: usize = 4_000;
/// Most links on one decision.
pub const MAX_LINKS: usize = 100;
/// Most decisions one decision must agree with.
pub const MAX_LINKED_DECISIONS: usize = 50;
/// Most "read at" references on one decision.
pub const MAX_READ_AT: usize = 50;
/// Longest prompt of a prepared brief.
pub const MAX_PROMPT_CHARS: usize = 20_000;
/// Longest title, T3 project, branch, provider or model name in a prepared
/// brief.
pub const MAX_BRIEF_FIELD_CHARS: usize = 200;
/// Longest text attached to one option of a link (an extra line for a
/// thread, the answer for a question card).
pub const MAX_EFFECT_TEXT_CHARS: usize = 2_000;
/// Most entries in each list of a grading report (verified facts, facts not
/// verified, what would change its mind, conflicts).
pub const MAX_REPORT_ITEMS: usize = 50;
/// Longest single entry in those lists.
pub const MAX_REPORT_ITEM_CHARS: usize = 1_000;
/// Most links on one verified fact.
pub const MAX_FACT_LINKS: usize = 10;
/// Longest link (URL).
pub const MAX_URL_CHARS: usize = 2_000;
/// Longest quote kept with an inbox draft.
pub const MAX_QUOTE_CHARS: usize = 4_000;
/// Longest reason for dismissing a draft, withdrawing, or "not a decision".
pub const MAX_SHORT_REASON_CHARS: usize = 500;
/// Longest text of a failure reported for an action or a job.
pub const MAX_FAILURE_CHARS: usize = 2_000;
/// Longest summary line of a history event.
pub const MAX_EVENT_SUMMARY_CHARS: usize = 300;
/// Longest name of a computer or of a deferral's event.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest search text.
pub const MAX_SEARCH_CHARS: usize = 200;
/// Longest comment on a decision.
pub const MAX_COMMENT_CHARS: usize = 4_000;
/// Most pull requests in one report of what an app saw.
pub const MAX_PULL_REQUEST_REPORTS: usize = 500;
/// Most devices one person can hold tokens for at a time, revoked ones
/// not counted.
pub const MAX_DEVICES_PER_PERSON: usize = 50;

/// Rows in a page when the caller does not say.
pub const DEFAULT_PAGE_SIZE: u32 = 50;
/// Most rows in a page.
pub const MAX_PAGE_SIZE: u32 = 200;
/// Matches returned by a search before filing, when the caller does not
/// say.
pub const DEFAULT_FIND_LIMIT: u32 = 10;

/// How long a computer holds an action it claimed, when it does not say.
pub const DEFAULT_ACTION_LEASE_SECONDS: u32 = 600;
/// How long a computer holds a grading job it claimed, when it does not
/// say. A grading takes far longer than an action.
pub const DEFAULT_JOB_LEASE_SECONDS: u32 = 3_600;
/// The longest lease a computer can ask for.
pub const MAX_LEASE_SECONDS: u32 = 6 * 3_600;
/// The shortest lease, so a claim cannot expire before its holder can act.
pub const MIN_LEASE_SECONDS: u32 = 30;

/// How many gradings one computer runs at a time.
pub const MAX_GRADINGS_AT_ONCE: usize = 2;

/// A due date this many days away, or nearer, makes a decision Critical.
pub const CRITICAL_DUE_DAYS: i64 = 7;
/// Holding up this many pull requests and threads makes a decision Critical.
pub const CRITICAL_HELD_UP: u32 = 5;
/// Holding up this many pull requests and threads makes a decision High.
pub const HIGH_HELD_UP: u32 = 2;

/// The number of characters in `text`.
pub fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Clamps a page size the caller asked for to what a store may return.
pub fn page_size(asked: Option<u32>) -> u32 {
    asked.unwrap_or(DEFAULT_PAGE_SIZE).clamp(1, MAX_PAGE_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_count_characters_not_bytes() {
        assert_eq!(chars("né?"), 3);
        assert_eq!("né?".len(), 4);
    }

    #[test]
    fn should_clamp_page_sizes() {
        assert_eq!(page_size(None), DEFAULT_PAGE_SIZE);
        assert_eq!(page_size(Some(0)), 1);
        assert_eq!(page_size(Some(10)), 10);
        assert_eq!(page_size(Some(100_000)), MAX_PAGE_SIZE);
    }
}
