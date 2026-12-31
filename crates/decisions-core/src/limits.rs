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
/// Most colleagues involved in one decision.
pub const MAX_COLLEAGUES: usize = 10;
/// How many people of the override group have to agree before a deadlock
/// is overridden ([`crate::together`]). Whoever asks is not one of them.
pub const OVERRIDE_NEEDS: u8 = 1;
/// The same when the override goes against the CTO's choice.
pub const OVERRIDE_NEEDS_FOR_CTO: u8 = 3;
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
/// Longest words of a person that an agent gives when it moves a decision
/// that may hold something not public. With where the decision went they
/// fit in a short reason.
pub const MAX_PERSON_SAID_CHARS: usize = 300;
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
/// Longest "what is expected" of an expectation: one sentence.
pub const MAX_EXPECTATION_CHARS: usize = 300;
/// Longest context of an expectation, and longest text of one step in its
/// exchange (a reason, a follow-up, an answer, a note).
pub const MAX_EXPECTATION_TEXT_CHARS: usize = 2_000;
/// Most things an expectation can be about (epics, issues, pull requests,
/// decisions).
pub const MAX_EXPECTATION_ABOUT: usize = 20;
/// Most steps in the exchange of one expectation. Past it the two parties
/// have to settle it or start another.
pub const MAX_EXPECTATION_STEPS: usize = 200;
/// Most members of one team.
pub const MAX_TEAM_MEMBERS: usize = 200;
/// How many days whoever an expectation waits on has to respond before it
/// counts as overdue for a response. Shorter than a decision gets, because
/// someone else's plan waits on the answer.
pub const EXPECTATION_RESPONSE_DAYS: i64 = 2;
/// An agreed expectation due within this many days is Critical for
/// whoever it is expected of.
pub const EXPECTATION_DUE_SOON_DAYS: i64 = 3;
/// Most expectations agents may set in one person's name in any 24 hours,
/// over every tool and thread of theirs. Moves do not count towards this
/// limit. They count towards [`MAX_EXPECTATION_STEPS`] on each expectation.
pub const MAX_AGENT_EXPECTATIONS_PER_DAY: usize = 10;
/// How deep a chain of sub-expectations is followed when tracing why one
/// was not met. Deeper ones are left out, and the trace says so.
pub const MAX_TRACE_DEPTH: usize = 12;
/// Most events in the story of why an epic slipped. Past it the oldest
/// are left out, and the story says so.
pub const MAX_SLIP_EVENTS: usize = 200;
/// Longest context of a question one person asks another, and longest
/// text of a step in its exchange that is not an answer (a question asked
/// back, a reply, a note, a reason).
pub const MAX_QUESTION_TEXT_CHARS: usize = 2_000;
/// Most short answers a question can offer to pick from.
pub const MAX_QUESTION_CHOICES: usize = 8;
/// Longest single answer to pick from.
pub const MAX_QUESTION_CHOICE_CHARS: usize = 120;
/// Longest answer in the answerer's own words, and longest note beside a
/// picked answer.
pub const MAX_QUESTION_ANSWER_CHARS: usize = 4_000;
/// Most T3 Code threads one question tells when it is answered.
pub const MAX_QUESTION_THREADS: usize = 5;
/// Most steps in the exchange of one question. Past it the asker has to
/// withdraw it and ask again.
pub const MAX_QUESTION_STEPS: usize = 200;
/// How many days whoever a question waits on has to respond before it
/// counts as overdue for a response. The same as an expectation gets.
pub const QUESTION_RESPONSE_DAYS: i64 = 2;
/// Longest title of a roadmap epic: one line.
pub const MAX_EPIC_TITLE_CHARS: usize = 120;
/// Longest version a roadmap epic is planned for ("Platform v5.2.0"): one
/// line.
pub const MAX_EPIC_RELEASE_CHARS: usize = 60;
/// Longest summary of a roadmap epic.
pub const MAX_EPIC_SUMMARY_CHARS: usize = 2_000;
/// Most items (issues, pull requests, decisions, questions and
/// expectations) that belong to one epic.
pub const MAX_EPIC_ITEMS: usize = 500;
/// Most items one epic remembers a person took out of it.
pub const MAX_EPIC_LEFT_OUT: usize = 500;
/// Longest title of a roadmap category.
pub const MAX_CATEGORY_TITLE_CHARS: usize = 100;
/// Longest summary of a roadmap category.
pub const MAX_CATEGORY_SUMMARY_CHARS: usize = 1_000;
/// Most epic issues in one report of what an app saw on GitHub.
pub const MAX_EPIC_ISSUE_REPORTS: usize = 500;
/// Longest title, and longest milestone name, kept of an issue an app saw
/// on GitHub.
pub const MAX_OBSERVED_TEXT_CHARS: usize = 300;
/// Most pull requests in one report of what an app saw.
pub const MAX_PULL_REQUEST_REPORTS: usize = 500;
/// Most issues and pull requests in one report of what an app saw of the
/// things that belong to epics.
pub const MAX_EPIC_ITEM_REPORTS: usize = 200;
/// Most categories one report of the automatic grouping may make.
pub const MAX_GROUPING_NEW_CATEGORIES: usize = 10;
/// Most existing epics one report of the automatic grouping may set the
/// areas of.
pub const MAX_GROUPING_AREA_SETTINGS: usize = 100;
/// Most epics one report of the automatic grouping may make.
pub const MAX_GROUPING_NEW_EPICS: usize = 30;
/// Most joins in one report of the automatic grouping.
pub const MAX_GROUPING_JOINS: usize = 400;
/// Most category settings in one report of the automatic grouping.
pub const MAX_GROUPING_CATEGORY_SETTINGS: usize = 100;
/// Longest notes of one report of the automatic grouping.
pub const MAX_GROUPING_NOTES_CHARS: usize = 1_000;
/// Longest key a grouping report gives an epic it makes.
pub const MAX_GROUPING_KEY_CHARS: usize = 40;
/// Most problems named when a grouping report is refused.
pub const MAX_GROUPING_PROBLEMS: usize = 50;
/// Most candidate items the thread of one grouping run is given.
pub const MAX_GROUPING_CANDIDATES: usize = 300;
/// Most issues and pull requests an app may send with one claim of a
/// grouping run. The register keeps the newest of them as candidates.
pub const MAX_GROUPING_CLAIM_CANDIDATES: usize = 1_000;
/// Most epics the thread of one grouping run is shown: open ones first,
/// then the ones that changed last.
pub const MAX_GROUPING_EPICS: usize = 200;
/// Most categories the thread of one grouping run is shown.
pub const MAX_GROUPING_CATEGORIES: usize = 100;
/// Most titles of its own items an epic shows the grouping thread as
/// examples.
pub const MAX_GROUPING_EXAMPLES: usize = 20;
/// Longest example title an epic shows the grouping thread.
pub const MAX_GROUPING_EXAMPLE_CHARS: usize = 80;
/// Longest summary of an epic or a category shown to the grouping thread.
pub const MAX_GROUPING_SUMMARY_CHARS: usize = 300;
/// Longest title, or one-line text, of anything shown to the grouping
/// thread. Longer ones are cut.
pub const MAX_GROUPING_TITLE_CHARS: usize = 200;
/// Most labels of one issue or pull request shown to the grouping thread.
pub const MAX_GROUPING_LABELS: usize = 10;
/// Longest label, and longest milestone title, shown to the grouping
/// thread.
pub const MAX_GROUPING_LABEL_CHARS: usize = 50;
/// The least hours between two grouping runs that start by themselves,
/// for the whole team.
pub const GROUPING_EVERY_HOURS: i64 = 20;
/// The least hours between the last grouping run and one a person asks
/// for.
pub const GROUPING_BY_PERSON_EVERY_HOURS: i64 = 1;
/// How long a computer holds a grouping run. It is not renewed, so it
/// covers the two hours a thread is given and the one request to hand the
/// report in again.
pub const GROUPING_LEASE_SECONDS: i64 = 3 * 3_600;
/// How long a computer holds a run of a roadmap job ("What's left?"). It
/// is not renewed, so it covers the two hours a thread is given and the
/// one request to hand the report in again.
pub const ROADMAP_RUN_LEASE_SECONDS: i64 = 3 * 3_600;
/// How long a roadmap run that was asked for waits for a computer of the
/// person who asked. After that it is given up as failed.
pub const ROADMAP_RUN_WAIT_HOURS: i64 = 24;
/// Most epics the thread of one "What's left?" run is shown: the open
/// epics of a category, the ones with the lowest numbers first.
pub const MAX_RUN_EPICS: usize = 60;
/// Most items of one epic the thread of a "What's left?" run is shown.
pub const MAX_RUN_ITEMS: usize = 200;
/// Longest title, or one-line text, of anything shown to the thread of a
/// "What's left?" run. Longer ones are cut.
pub const MAX_RUN_TITLE_CHARS: usize = 200;
/// Longest summary of an epic or a category shown to the thread of a
/// "What's left?" run.
pub const MAX_RUN_SUMMARY_CHARS: usize = 600;
/// Longest input of one "What's left?" run, as compact JSON. Anything
/// longer is cut down, the least useful parts first, and the input says
/// what was left out.
pub const MAX_RUN_INPUT_CHARS: usize = 200_000;
/// Longest summary of one "What's left?" answer.
pub const MAX_WHATS_LEFT_SUMMARY_CHARS: usize = 1_500;
/// Most lines of what is done, and of what is left, in one "What's left?"
/// answer.
pub const MAX_WHATS_LEFT_LINES: usize = 100;
/// Most lines of work found that is not on the list, in one "What's
/// left?" answer.
pub const MAX_WHATS_LEFT_NOT_LISTED: usize = 50;
/// Longest line of a "What's left?" answer.
pub const MAX_WHATS_LEFT_LINE_CHARS: usize = 300;
/// Most references one line of a "What's left?" answer may name.
pub const MAX_WHATS_LEFT_REFS: usize = 10;
/// Most commits one "What's left?" answer may say it read at.
pub const MAX_WHATS_LEFT_COMMITS: usize = 10;
/// Most problems named when the report of a roadmap run is refused.
pub const MAX_RUN_PROBLEMS: usize = 50;
/// Most runs one list of roadmap runs holds.
pub const MAX_RUNS_LISTED: usize = 200;
/// How long a computer holds a QA run. It is not renewed, so it covers the
/// eight hours a QA thread is given and the one request to hand the report
/// in again.
pub const QA_RUN_LEASE_SECONDS: i64 = 9 * 3_600;
/// Most epics the thread of one QA run is shown: the epic asked about, the
/// open epics of a category, or every open epic, the lowest numbers first.
pub const MAX_QA_EPICS: usize = 150;
/// Most items of one epic the thread of a QA run is shown.
pub const MAX_QA_ITEMS: usize = 40;
/// Longest input of one QA run, as compact JSON. Anything longer is cut
/// down: items first, then summaries, then the epics with the highest
/// numbers, and the input counts what was left out.
pub const MAX_QA_INPUT_CHARS: usize = 200_000;
/// Longest summary of one QA answer.
pub const MAX_QA_SUMMARY_CHARS: usize = 1_500;
/// Most checks one QA answer holds.
pub const MAX_QA_CHECKS: usize = 800;
/// Longest id of one check of a QA answer: a test plan's row id, or a
/// test's full name.
pub const MAX_QA_CHECK_ID_CHARS: usize = 200;
/// Longest title of one check of a QA answer.
pub const MAX_QA_CHECK_TITLE_CHARS: usize = 200;
/// Longest note of one check, and longest line of what went wrong bringing
/// the network up, in a QA answer.
pub const MAX_QA_NOTE_CHARS: usize = 300;
/// Most epics one check of a QA answer may say it covers.
pub const MAX_QA_CHECK_EPICS: usize = 20;
/// Most lines of what went wrong bringing the network up, in a QA answer.
pub const MAX_QA_NETWORK_PROBLEMS: usize = 20;
/// Longest version, or image, of Platform or Core in a QA answer.
pub const MAX_QA_VERSION_CHARS: usize = 100;
/// Most nodes a QA answer may say its local network had.
pub const MAX_QA_NODES: u32 = 50;
/// Most commits a QA answer may say it tested.
pub const MAX_QA_COMMITS: usize = 10;
/// Most devices one person can hold tokens for at a time, revoked ones
/// not counted.
pub const MAX_DEVICES_PER_PERSON: usize = 50;

/// How many days a closed decision, question or expectation stays in the
/// feed when the reader does not say.
pub const FEED_CLOSED_DAYS: u32 = 14;
/// The most days back a reader of the feed can ask for closed ones.
pub const MAX_FEED_CLOSED_DAYS: u32 = 90;
/// Longest title of a meeting.
pub const MAX_MEETING_TITLE_CHARS: usize = 120;
/// Longest meeting text (a transcript, notes, or both) a drafting thread
/// is given. Longer text is refused before any thread starts.
pub const MAX_MEETING_TEXT_CHARS: usize = 200_000;
/// Most drafts one meeting can hold, and one drafting report can give.
pub const MAX_MEETING_DRAFTS: usize = 30;
/// Longest quote a draft keeps: the words it came from.
pub const MAX_MEETING_QUOTE_CHARS: usize = 1_000;
/// Longest note the drafting thread leaves for the person.
pub const MAX_MEETING_NOTES_CHARS: usize = 1_000;
/// Longest one-line text of a draft: the question, or what is expected.
pub const MAX_DRAFT_TEXT_CHARS: usize = 300;
/// Longest detail of a draft: why it matters, or the context.
pub const MAX_DRAFT_DETAIL_CHARS: usize = 2_000;
/// Most options (of a decision) or answers to pick (of a question) a
/// draft proposes.
pub const MAX_DRAFT_OPTIONS: usize = 12;
/// Longest option or answer a draft proposes.
pub const MAX_DRAFT_OPTION_CHARS: usize = 120;
/// Most people and most teams a drafting thread is given to name.
pub const MAX_DRAFTING_PEOPLE: usize = 500;
/// How many days a draft waits for its owner. After that it expires and
/// what it held is erased.
pub const MEETING_DRAFT_DAYS: i64 = 14;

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

/// Most nudges one person gets in any 24 hours, the welcome included, so
/// that turning nudges off and on again cannot make the app message an
/// account more often. What is over waits for the next day, or is dropped
/// once it is stale.
pub const MAX_NUDGES_PER_DAY: usize = 5;
/// Most nudges the service sends in one pass, for everyone together.
pub const MAX_NUDGES_PER_PASS: usize = 20;
/// A nudge is sent at most this many hours after the moment it is about
/// (an expectation landing on someone, its date nearing). Enough to wait
/// out a weekend of quiet hours; later than that it would be stale.
pub const NUDGE_STALE_HOURS: i64 = 96;
/// How many times a nudge Slack clearly refused is tried, in all.
pub const MAX_NUDGE_ATTEMPTS: u32 = 3;
/// The least minutes between two tries of one nudge.
pub const NUDGE_RETRY_MINUTES: i64 = 10;
/// Longest text of a record quoted in a nudge: what is expected, the
/// question, a note.
pub const MAX_NUDGE_QUOTE_CHARS: usize = 300;
/// Longest IANA time zone name a person can give, such as
/// `America/Argentina/ComodRivadavia`.
pub const MAX_TIME_ZONE_CHARS: usize = 64;
/// Most nudges a person's settings show, newest first.
pub const MAX_NUDGES_SHOWN: usize = 10;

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
