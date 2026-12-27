//! Calls about questions one person asks another.
//!
//! Every rule is core's: what a question must hold
//! ([`NewQuestion::problems`]), who may make which move
//! ([`Question::apply`]), and how a computer takes an answer to tell the
//! question's threads ([`Question::claim_notice`],
//! [`Question::release_notice`]). The engine looks up what those rules ask
//! about (the team, whether whoever is asked can sign in, the decisions
//! that wait on the answer), stores what core allowed and announces the
//! change.
//!
//! Questions live only in the team's register: one is always between two
//! people, so a local store on one computer refuses these calls.
//!
//! [`NewQuestion::problems`]: decisions_core::question::NewQuestion::problems

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, ClaimQuestionNoticeResponse, ErrorCode, FileQuestionRequest, FileQuestionResponse,
    ListQuestionsQuery, MoveQuestionRequest, Page, QuestionResponse, QuestionView,
};
use decisions_core::expectation::{About, NewParty};
use decisions_core::ids::{Login, QuestionId, StoreKind};
use decisions_core::limits::page_size;
use decisions_core::port::{self, Endpoint};
use decisions_core::question::{FilingContext, NewQuestion, Question};
use decisions_core::validate::Problem;

use super::expectations::not_on_the_list;
use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};
use crate::text::Cursor;

fn missing(id: &QuestionId) -> Fail {
    Fail::not_found(format!("question {id}"))
}

/// Loads the question `id`, lets `change` have it, and stores and
/// announces it when `change` allowed what it was asked.
fn change_question<T>(
    ctx: &mut Ctx<'_>,
    id: &QuestionId,
    change: impl FnOnce(&mut Question) -> Run<T>,
) -> Run<(Question, T)> {
    let mut question = rows::load_questions(ctx.conn)?
        .into_iter()
        .find(|question| &question.id == id)
        .ok_or_else(|| missing(id))?;
    let out = change(&mut question)?;
    rows::update_question(ctx.conn, &question)?;
    ctx.notify_question(&question)?;
    Ok((question, out))
}

/// Asks a question by `by` within a call that is already writing: looks
/// up what core's rules ask about, checks the question through them,
/// stores it and announces it. Used by `fileQuestion` and by the
/// confirmation of a meeting's draft.
pub(super) fn file_question_in(
    ctx: &mut Ctx<'_>,
    by: &Login,
    filing: NewQuestion,
) -> Run<Question> {
    let team = match &filing.asked_of {
        NewParty::Team { team } => rows::team(ctx.conn, team)?,
        NewParty::Person { .. } => None,
    };
    let context = FilingContext {
        team: team.as_ref(),
    };
    let mut problems = filing.problems(by, &context);
    if let NewParty::Person { login } = &filing.asked_of
        && let Some(problem) = not_on_the_list(ctx.conn, login, "askedOf")?
    {
        problems.push(problem);
    }
    for (index, blocked) in filing.blocks.iter().enumerate() {
        if let About::Decision { decision } = blocked
            && let Some(problem) = ctx.decision_problem(decision)
        {
            problems.push(Problem::new(format!("blocks[{index}]"), problem));
        }
    }
    if !problems.is_empty() {
        return Err(ApiError::invalid(problems).into());
    }
    let number = rows::next_number(ctx.conn, Numbered::Questions)?;
    let question = Question::from_filing(
        filing,
        QuestionId::numbered(number),
        by.clone(),
        &context,
        ctx.now,
    )
    .map_err(ApiError::invalid)?;
    rows::insert_question(ctx.conn, number, &question)?;
    ctx.notify_question(&question)?;
    Ok(question)
}

impl Register {
    /// Refuses a call about questions on a local register.
    fn questions_are_the_teams(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "Questions live in the team's register, not on one computer.",
            )),
        }
    }

    /// Asks a question of another person or of a team. The caller is who
    /// asks. A retry with the same key answers with the first one.
    pub fn file_question(
        &self,
        caller: &Caller,
        request: FileQuestionRequest,
        now: DateTime<Utc>,
    ) -> Result<FileQuestionResponse, ApiError> {
        caller.gate(port::FileQuestion::NAME)?;
        self.questions_are_the_teams()?;
        self.write_team(now, |ctx| {
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Question(id)) => {
                    let all = rows::load_questions(ctx.conn)?;
                    let found = all
                        .iter()
                        .find(|question| question.id == id)
                        .ok_or_else(|| missing(&id))?;
                    return Ok(FileQuestionResponse {
                        question: QuestionView::of(found, &caller.login, now),
                        already_existed: true,
                    });
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed something else. Use a new key for a \
                         question.",
                    ));
                }
                None => {}
            }
            let question = file_question_in(ctx, &caller.login, request.question)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Question(question.id.clone()),
                now,
            )?;
            Ok(FileQuestionResponse {
                question: QuestionView::of(&question, &caller.login, now),
                already_existed: false,
            })
        })
    }

    /// Lists questions, newest first, a page at a time. Everyone signed in
    /// can read every question.
    pub fn list_questions(
        &self,
        caller: &Caller,
        query: ListQuestionsQuery,
        now: DateTime<Utc>,
    ) -> Result<Page<QuestionView>, ApiError> {
        caller.gate(port::ListQuestions::NAME)?;
        self.questions_are_the_teams()?;
        self.plain_read(|conn| {
            let limit = page_size(query.limit) as usize;
            let before = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
                None => u64::MAX,
                Some(Cursor::Below(number)) => number,
                Some(_) => return Err(Cursor::refused()),
            };
            let all = rows::load_questions(conn)?;
            let mut found: Vec<&Question> = all
                .iter()
                .rev()
                .filter(|question| question.id.number() < before)
                .filter(|question| query.allows(question))
                .take(limit + 1)
                .collect();
            let more = found.len() > limit;
            found.truncate(limit);
            let next_cursor = match found.last() {
                Some(last) if more => Some(Cursor::Below(last.id.number()).encode()),
                _ => None,
            };
            Ok(Page {
                items: found
                    .into_iter()
                    .map(|question| QuestionView::of(question, &caller.login, now))
                    .collect(),
                next_cursor,
            })
        })
    }

    /// Reads one question.
    pub fn read_question(
        &self,
        caller: &Caller,
        id: &QuestionId,
        now: DateTime<Utc>,
    ) -> Result<QuestionResponse, ApiError> {
        caller.gate(port::ReadQuestion::NAME)?;
        self.questions_are_the_teams()?;
        self.plain_read(|conn| {
            let all = rows::load_questions(conn)?;
            let found = all
                .iter()
                .find(|question| &question.id == id)
                .ok_or_else(|| missing(id))?;
            Ok(QuestionResponse {
                question: QuestionView::of(found, &caller.login, now),
            })
        })
    }

    /// Makes one move on a question, if the caller may make it now.
    pub fn move_question(
        &self,
        caller: &Caller,
        id: &QuestionId,
        request: MoveQuestionRequest,
        now: DateTime<Utc>,
    ) -> Result<QuestionResponse, ApiError> {
        caller.gate(port::MoveQuestion::NAME)?;
        self.questions_are_the_teams()?;
        self.write_team(now, |ctx| {
            let (moved, ()) = change_question(ctx, id, |question| {
                Ok(question.apply(request.movement, &caller.login, request.version, now)?)
            })?;
            Ok(QuestionResponse {
                question: QuestionView::of(&moved, &caller.login, now),
            })
        })
    }

    /// Takes a question's answer for the calling computer, which then
    /// tells the question's threads. Only a computer of the asker, with
    /// its own token, and once per answer: a second claim for the same
    /// answer is refused, so two computers never both send.
    pub fn claim_question_notice(
        &self,
        caller: &Caller,
        id: &QuestionId,
        now: DateTime<Utc>,
    ) -> Result<ClaimQuestionNoticeResponse, ApiError> {
        caller.gate(port::ClaimQuestionNotice::NAME)?;
        self.questions_are_the_teams()?;
        self.write_team(now, |ctx| {
            let (device, _) = caller.computer()?;
            let (taken, message) = change_question(ctx, id, |question| {
                Ok(question.claim_notice(&caller.login, device, now)?)
            })?;
            Ok(ClaimQuestionNoticeResponse {
                question: QuestionView::of(&taken, &caller.login, now),
                message,
            })
        })
    }

    /// Gives back the answer the calling computer took, because sending
    /// failed, so that it can be tried again.
    pub fn release_question_notice(
        &self,
        caller: &Caller,
        id: &QuestionId,
        now: DateTime<Utc>,
    ) -> Result<QuestionResponse, ApiError> {
        caller.gate(port::ReleaseQuestionNotice::NAME)?;
        self.questions_are_the_teams()?;
        self.write_team(now, |ctx| {
            let (device, _) = caller.computer()?;
            let (given_back, ()) = change_question(ctx, id, |question| {
                Ok(question.release_notice(&caller.login, device)?)
            })?;
            Ok(QuestionResponse {
                question: QuestionView::of(&given_back, &caller.login, now),
            })
        })
    }
}
