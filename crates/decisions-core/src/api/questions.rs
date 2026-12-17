//! Calls about questions one person asks another.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{IdempotencyKey, Login};
use crate::question::{Move, MoveKind, NewQuestion, Question};

/// A question with what is worked out about it for the caller: whose
/// answer it waits on and what the caller can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionView {
    /// The record.
    pub question: Question,
    /// Whose answer it waits on, when it waits on one.
    pub waits_on: Option<Login>,
    /// True when it has waited on that answer for too long.
    pub response_overdue: bool,
    /// True when it waits on the caller.
    pub needs_me: bool,
    /// The moves the caller can make now, in the order to offer them.
    pub moves: Vec<MoveKind>,
}

impl QuestionView {
    /// The view of `question` for `viewer` at `now`.
    pub fn of(question: &Question, viewer: &Login, now: DateTime<Utc>) -> Self {
        Self {
            waits_on: question.waits_on().cloned(),
            response_overdue: question.response_overdue(now),
            needs_me: question.is_critical_for(viewer, now),
            moves: question.moves_for(viewer, now),
            question: question.clone(),
        }
    }
}

/// Asks a question. The caller is who asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileQuestionRequest {
    /// Made up once per question and sent again with every retry, so a
    /// question sent twice is asked once.
    pub key: IdempotencyKey,
    /// The question, and whom it is for.
    pub question: NewQuestion,
}

/// The answer to asking a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileQuestionResponse {
    /// The question, or the one this key asked before.
    pub question: QuestionView,
    /// True when this key had already asked it.
    pub already_existed: bool,
}

/// Which questions to list. Sent as a query string. Answers with a
/// [`crate::api::Page`] of [`QuestionView`], newest first. Everyone signed
/// in can read every question.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuestionsQuery {
    /// Only those this person asked, or was asked.
    pub involves: Option<Login>,
    /// Only those that wait on this person's answer.
    pub waits_on: Option<Login>,
    /// With `true`, only those whose threads are still to be told the
    /// answer in force: answered, naming at least one thread, and taken by
    /// no computer for this answer yet. With `false`, only the others.
    #[serde(default)]
    pub needs_telling: Option<bool>,
    /// Open ones when not given.
    pub show: Option<QuestionFilter>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// Which questions a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuestionFilter {
    /// Those that still wait on one of the two: asked, or asked back.
    #[default]
    Open,
    /// Those that are over: answered or withdrawn.
    Closed,
    /// All of them.
    All,
}

impl QuestionFilter {
    /// True when `question` passes the filter.
    pub fn allows(self, question: &Question) -> bool {
        match self {
            QuestionFilter::Open => question.is_open(),
            QuestionFilter::Closed => !question.is_open(),
            QuestionFilter::All => true,
        }
    }
}

impl ListQuestionsQuery {
    /// True when `question` is one the query asks for.
    pub fn allows(&self, question: &Question) -> bool {
        self.show.unwrap_or_default().allows(question)
            && self
                .involves
                .as_ref()
                .is_none_or(|who| &question.asked_by == who || question.asked_of.answers() == who)
            && self
                .waits_on
                .as_ref()
                .is_none_or(|who| question.waits_on() == Some(who))
            && self
                .needs_telling
                .is_none_or(|wanted| question.needs_telling() == wanted)
    }
}

/// Makes one move on a question. In JSON the move's own fields sit beside
/// `version`: `{"version":1,"move":"answer","choice":0}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveQuestionRequest {
    /// The version of the question the move was made against.
    pub version: u64,
    /// The move.
    #[serde(flatten)]
    pub movement: Move,
}

/// One question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionResponse {
    /// The question as it is now.
    pub question: QuestionView,
}

/// The answer to taking a question's answer for telling its threads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimQuestionNoticeResponse {
    /// The question, with the claim noted in `told`.
    pub question: QuestionView,
    /// The message to send to each of its threads.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::question::State;
    use crate::question::testing::{noon, question};
    use crate::testing::login;

    fn answered(mut q: Question) -> Question {
        let version = q.version;
        q.apply(
            Move::Answer {
                choice: Some(0),
                text: None,
            },
            &login("petra"),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();
        q
    }

    #[test]
    fn should_read_a_move_with_its_fields_beside_the_version() {
        let request: MoveQuestionRequest =
            serde_json::from_str(r#"{"version":3,"move":"answer","choice":1}"#).unwrap();
        assert_eq!(request.version, 3);
        assert_eq!(
            request.movement,
            Move::Answer {
                choice: Some(1),
                text: None
            }
        );
        assert_eq!(
            serde_json::to_string(&MoveQuestionRequest {
                version: 1,
                movement: Move::Withdraw { reason: None }
            })
            .unwrap(),
            r#"{"version":1,"move":"withdraw","reason":null}"#
        );
    }

    #[test]
    fn should_filter_a_list_by_who_is_involved_and_who_it_waits_on() {
        let open = question(1, "sam", "petra");
        let who = |name: &str| ListQuestionsQuery {
            involves: Some(login(name)),
            ..Default::default()
        };
        assert!(who("sam").allows(&open));
        assert!(who("Petra").allows(&open));
        assert!(!who("bruno").allows(&open));

        let waiting = |name: &str| ListQuestionsQuery {
            waits_on: Some(login(name)),
            ..Default::default()
        };
        assert!(waiting("petra").allows(&open));
        assert!(!waiting("sam").allows(&open));

        // An answered question is closed, and waits on nobody.
        let done = answered(question(2, "sam", "petra"));
        assert!(!ListQuestionsQuery::default().allows(&done));
        let closed = ListQuestionsQuery {
            show: Some(QuestionFilter::Closed),
            ..Default::default()
        };
        assert!(closed.allows(&done));
        assert!(!closed.allows(&open));
        let all = ListQuestionsQuery {
            show: Some(QuestionFilter::All),
            ..Default::default()
        };
        assert!(all.allows(&done) && all.allows(&open));
        assert!(
            !ListQuestionsQuery {
                waits_on: Some(login("petra")),
                show: Some(QuestionFilter::All),
                ..Default::default()
            }
            .allows(&done)
        );
    }

    #[test]
    fn should_filter_a_list_by_whether_its_threads_are_still_to_be_told() {
        let telling = |wanted: bool| ListQuestionsQuery {
            needs_telling: Some(wanted),
            show: Some(QuestionFilter::All),
            ..Default::default()
        };
        // Open, with a thread: there is no answer to tell yet.
        let mut open = question(1, "sam", "petra");
        open.threads = vec![crate::testing::thread("thr_wallet")];
        assert!(!open.needs_telling());
        assert!(!telling(true).allows(&open) && telling(false).allows(&open));
        // Answered, with a thread, and no computer has taken the answer.
        let waiting = answered(open.clone());
        assert!(waiting.needs_telling());
        assert!(telling(true).allows(&waiting) && !telling(false).allows(&waiting));
        // Answered, and names no thread: nobody to tell.
        let silent = answered(question(2, "sam", "petra"));
        assert!(!telling(true).allows(&silent) && telling(false).allows(&silent));
        // A computer took the answer: it is told, or being told.
        let mut told = waiting.clone();
        told.claim_notice(
            &login("sam"),
            &crate::testing::device("mac"),
            noon(2026, 12, 20),
        )
        .unwrap();
        assert!(!telling(true).allows(&told) && telling(false).allows(&told));
        // Not asked for: every one of them passes.
        let any = ListQuestionsQuery {
            show: Some(QuestionFilter::All),
            ..Default::default()
        };
        for each in [&open, &waiting, &silent, &told] {
            assert!(any.allows(each));
        }
        // The filter is one more plain value of the query string.
        assert_eq!(
            serde_json::to_value(telling(true)).unwrap()["needsTelling"],
            true
        );
        let read: ListQuestionsQuery = serde_json::from_str(r#"{"involves":"sam"}"#).unwrap();
        assert_eq!(read.needs_telling, None);
    }

    #[test]
    fn should_say_what_the_viewer_can_do_and_whether_it_waits_on_them() {
        let open = question(1, "sam", "petra");
        let now = noon(2026, 12, 20);

        let for_pasta = QuestionView::of(&open, &login("petra"), now);
        assert_eq!(for_pasta.waits_on, Some(login("petra")));
        assert!(for_pasta.needs_me);
        assert!(for_pasta.response_overdue);
        assert_eq!(for_pasta.moves, [MoveKind::Answer, MoveKind::AskBack]);

        let for_sam = QuestionView::of(&open, &login("sam"), now);
        assert!(!for_sam.needs_me);
        assert_eq!(for_sam.moves, [MoveKind::AddContext, MoveKind::Withdraw]);

        let for_brian = QuestionView::of(&open, &login("bruno"), now);
        assert!(!for_brian.needs_me);
        assert!(for_brian.moves.is_empty());

        let done = answered(open);
        let view = QuestionView::of(&done, &login("petra"), now);
        assert_eq!(view.waits_on, None);
        assert!(!view.needs_me);
        assert!(!view.response_overdue);
        assert_eq!(view.moves, [MoveKind::Answer]);
        assert!(matches!(view.question.state, State::Answered { .. }));

        let json = serde_json::to_value(&for_pasta).unwrap();
        assert_eq!(json["needsMe"], true);
        assert_eq!(json["responseOverdue"], true);
        assert_eq!(json["waitsOn"], "petra");
        assert_eq!(json["moves"], serde_json::json!(["answer", "askBack"]));
        assert_eq!(json["question"]["id"], "Q-1");
    }
}
