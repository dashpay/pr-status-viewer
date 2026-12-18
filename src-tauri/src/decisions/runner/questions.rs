//! What the runner does for questions one person asks another. Two things,
//! and both act in T3 Code, so both happen only while "This computer
//! carries out decisions" is on.
//!
//! Preparing a question as a decision. The person turned on "Have an agent
//! prepare it as a decision" in the ask form. No question is asked. One
//! thread is started in the T3 project of the repository, with the brief
//! in `question_brief.md`, and it files a decision for whoever is asked.
//! The start counts against the day's allowance of started threads, as a
//! prepared-work start does: its place is taken before T3 Code is asked,
//! and given back only when the thread certainly was not started.
//!
//! Telling threads the answer. A question can name threads that wait on
//! its answer. When one of the viewer's own questions is answered, and
//! again when its answer changes, each thread gets one message. Each pass:
//!
//! - The register is asked only for the questions whose threads are still
//!   to be told (`needsTelling`), not for every closed question. The ones
//!   this computer already took and has not finished are read by id.

//! - The register is asked for the answer first (core's claim), so that
//!   two computers of the same person never both send.
//! - Which threads were told is noted in the state file, thread by thread,
//!   and each thread is noted as being sent to before it is. A thread is
//!   never told the same answer twice by this computer: one that may have
//!   got the message, although T3 Code gave no clear answer, is left alone.
//! - When sending failed and nothing went out, the answer is given back,
//!   so that this computer, or another one of the asker's, can try again.
//!   When something went out, this computer keeps the answer and tries
//!   the rest itself.
//! - Sending is tried [`MAX_ATTEMPTS`] times in all, with
//!   [`ACTION_RETRY_AFTER`] between.

use decisions_client::{Hub, HubError, can_wait};
use decisions_core::api::{ApiError, ErrorCode, ListQuestionsQuery, QuestionFilter};
use decisions_core::expectation::NewParty;
use decisions_core::grading::GraderTier;
use decisions_core::ids::{QuestionId, ThreadId};
use decisions_core::limits::MAX_PAGE_SIZE;
use decisions_core::question::{FilingContext, NewQuestion, Question};

use super::projects::{ProjectSource, for_repo};
use super::state::NoticeNote;
use super::{ACTION_RETRY_AFTER, MAX_ATTEMPTS, Runner, brief};
use crate::config;
use crate::decisions::service::{invalid, refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::decisions::types::PrepareQuestionRequest;
use crate::t3::actions::{StartRequest, T3Actions};

/// The effort a thread that prepares a decision runs at.
const PREPARE_EFFORT: &str = "high";
/// The most pages of the viewer's questions whose threads are still to be
/// told read on one pass.
const MAX_QUESTION_PAGES: usize = 5;

pub(crate) const MSG_PREPARE_SWITCH_OFF: &str = "Turn on \"This computer carries out decisions\" in the Decisions settings to have an agent prepare a question as a decision.";

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// Starts the one thread that prepares `request` as a decision for
    /// whoever is asked, and answers with it.
    pub(super) async fn prepare(
        &self,
        hub: &Hub,
        request: &PrepareQuestionRequest,
    ) -> Result<ThreadId, ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_PREPARE_SWITCH_OFF));
        }
        // Core's own checks of a question: one line that ends in a
        // question mark, for someone else, with what waits on it well
        // formed.
        let asked = NewQuestion {
            question: request.question.clone(),
            context: request.context.clone(),
            asked_of: NewParty::Person {
                login: request.asked_of.clone(),
            },
            choices: Vec::new(),
            project: Some(request.project.clone()),
            blocks: request.blocks.clone(),
            threads: Vec::new(),
        };
        let problems = asked.problems(hub.login(), &FilingContext::default());
        if !problems.is_empty() {
            return Err(ApiError::invalid(problems));
        }

        let repo = &request.project;
        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => {
                return Err(refusal(
                    ErrorCode::Unavailable,
                    "T3 Code is not installed on this computer, so no thread can be started here.",
                ));
            }
            Err(error) => {
                return Err(refusal(
                    ErrorCode::Unavailable,
                    format!(
                        "T3 Code's projects could not be read: {}",
                        sentence(&error.to_string())
                    ),
                ));
            }
        };
        let Some(project) = for_repo(&projects, repo.as_str()) else {
            return Err(invalid(
                "project",
                format!(
                    "No T3 Code project on this computer is a clone of {repo}, so there is nowhere to start the thread."
                ),
            ));
        };
        let Some(base) = self.projects.default_ref(&project.root).await else {
            return Err(invalid(
                "project",
                format!(
                    "The default branch of {repo} could not be read from its clone at {}, so the thread has nothing to start from.",
                    project.root.display()
                ),
            ));
        };

        let message = brief::render_question(&brief::QuestionBrief {
            question: &request.question,
            context: &request.context,
            asked_by: hub.login(),
            asked_of: &request.asked_of,
            repo,
            base: &base,
            blocks: &request.blocks,
        })
        .map_err(|why| refusal(ErrorCode::Unavailable, why))?;
        let (provider, model) = config::grader(&settings, GraderTier::Top);
        let start = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: brief::question_title(&request.question),
            provider,
            model,
            effort: PREPARE_EFFORT.to_owned(),
            worktree: base,
            output_schema: None,
            message,
        };
        // The day's allowance, as for a prepared-work start. A place in it
        // is taken here, in one step, before T3 Code is asked: a start
        // can take minutes, and another one may be asked for meanwhile.
        let cap = config::starts_per_day(&settings);
        let today = self.clock.today();
        if !self.change(|state| state.take_start(today, cap)) {
            return Err(refusal(
                ErrorCode::RateLimited,
                format!("Today's limit of {cap} started threads is reached."),
            ));
        }
        let Some(permit) = self.permit() else {
            self.change(|state| state.give_back_start(today));
            return Err(refusal(
                ErrorCode::NotAllowed,
                "\"This computer carries out decisions\" was turned off.",
            ));
        };
        match self.t3.start_thread(&permit, start).await {
            Ok(thread) => match ThreadId::parse(&thread) {
                Ok(thread) => {
                    log::info!(
                        "decisions runner: started thread {thread} to prepare a question as a decision"
                    );
                    Ok(thread)
                }
                Err(_) => Err(refusal(
                    ErrorCode::Unavailable,
                    "T3 Code started a thread but gave it an id that cannot be kept. Look in T3 Code before trying again.",
                )),
            },
            Err(failure) => {
                if !failure.may_have_happened {
                    // Certainly no thread: its place is given back. One
                    // that may run keeps it.
                    self.change(|state| state.give_back_start(today));
                }
                log::info!(
                    "decisions runner: the thread to prepare a question as a decision was not started{}",
                    if failure.may_have_happened {
                        "; it may run all the same"
                    } else {
                        ""
                    }
                );
                Err(refusal(ErrorCode::Unavailable, failure.message))
            }
        }
    }

    /// Tells the threads of the viewer's own answered questions the
    /// answer, where that is still to do.
    pub(super) async fn tell_answers(&self, hub: &Hub) {
        for question in self.own_answered(hub).await {
            self.tell(hub, &question).await;
        }
    }

    /// The viewer's own answered questions to look at on this pass. None
    /// when the team's service does not answer: there is no question
    /// without it.
    ///
    /// The register picks out the ones whose threads are still to be told
    /// the answer in force (`needsTelling`, core's
    /// `Question::needs_telling`), so the runner does not read every
    /// closed question of the viewer on every pass. To those are added the
    /// questions this computer has unfinished business with, each read by
    /// its id: an answer it took and has not finished telling, a claim
    /// whose reply was lost, and a message that was on its way when the
    /// app stopped. The register no longer lists those, because a computer
    /// has taken their answer.
    async fn own_answered(&self, hub: &Hub) -> Vec<Question> {
        let mut found: Vec<Question> = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_QUESTION_PAGES {
            let query = ListQuestionsQuery {
                involves: Some(hub.login().clone()),
                needs_telling: Some(true),
                show: Some(QuestionFilter::Closed),
                cursor,
                limit: Some(MAX_PAGE_SIZE),
                ..ListQuestionsQuery::default()
            };
            let page = match hub.questions(query).await {
                Ok(page) => page,
                Err(error) => {
                    log::debug!("decisions runner: questions were not listed: {error}");
                    return found;
                }
            };
            found.extend(
                page.items
                    .into_iter()
                    .map(|view| view.question)
                    .filter(|question| {
                        &question.asked_by == hub.login()
                            && !question.threads.is_empty()
                            && question.answer().is_some()
                    }),
            );
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let unfinished: Vec<String> = self
            .state()
            .notices
            .iter()
            .filter(|(_, note)| {
                !note.trying.is_empty()
                    || (!note.done
                        && note.attempts < MAX_ATTEMPTS
                        && (note.claiming || note.held_as.is_some()))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in unfinished {
            if found.iter().any(|question| question.id.as_str() == id) {
                continue;
            }
            let Ok(id) = QuestionId::parse(&id) else {
                continue;
            };
            match hub.question(&id).await {
                Ok(read) => {
                    let question = read.question.question;
                    if &question.asked_by == hub.login() && question.answer().is_some() {
                        found.push(question);
                    }
                }
                Err(error) => {
                    log::debug!("decisions runner: question {id} was not read: {error}");
                }
            }
        }
        found
    }

    fn keep_note(&self, question: &Question, note: &NoticeNote) {
        self.change(|state| {
            state
                .notices
                .insert(question.id.as_str().to_owned(), note.clone());
        });
    }

    /// One look at one answered question of the viewer's.
    async fn tell(&self, hub: &Hub, question: &Question) {
        let id = &question.id;
        let now = self.clock.now();
        let held = self.state().notices.get(id.as_str()).cloned();
        // A note about an earlier answer says nothing about this one.
        let mut note = held
            .filter(|note| note.answer == question.answers)
            .unwrap_or_else(|| NoticeNote {
                answer: question.answers,
                ..NoticeNote::default()
            });
        if !note.trying.is_empty() {
            // The app stopped while a message was on its way: the thread
            // may have got it, so it is not told again.
            log::info!(
                "decisions runner: {} thread(s) of {id} may have been told before a restart; they are not told again",
                note.trying.len()
            );
            note.stopped.append(&mut note.trying);
            note.at = Some(now);
            self.keep_note(question, &note);
        }
        if note.done || note.attempts >= MAX_ATTEMPTS {
            return;
        }
        if note
            .failed_at
            .is_some_and(|at| now - at < ACTION_RETRY_AFTER)
        {
            // It failed here a moment ago: give what was wrong time to pass.
            return;
        }

        // Does this computer hold the answer, as the register has it?
        let holds = note.held_as.as_ref().is_some_and(|device| {
            question
                .told
                .as_ref()
                .is_some_and(|told| told.answer == question.answers && &told.by == device)
        });
        if note.held_as.is_some() && !holds {
            note.held_as = None;
            self.keep_note(question, &note);
        }
        let message = if holds {
            let Some(message) = question.answer_message() else {
                return;
            };
            message
        } else if question.needs_telling() {
            // Noted before the register is asked: should its answer be
            // lost, a later pass finds out whether the claim was taken.
            note.claiming = true;
            note.at = Some(now);
            self.keep_note(question, &note);
            match hub.claim_question_notice(id).await {
                Ok(claimed) => {
                    note.claiming = false;
                    note.held_as = claimed.question.question.told.map(|told| told.by);
                    self.keep_note(question, &note);
                    log::info!("decisions runner: took the answer to {id} to tell its threads");
                    claimed.message
                }
                // No answer, or a failure that passes: the register may or
                // may not have taken the claim. The note that it was asked
                // stays, and a later pass finds out.
                Err(error) if can_wait(&error) => {
                    log::debug!(
                        "decisions runner: the register could not be asked for the answer to {id} yet: {error}"
                    );
                    return;
                }
                Err(HubError::Api(refused)) => {
                    // Another computer took it, or it is not ours to tell.
                    note.claiming = false;
                    self.keep_note(question, &note);
                    log::debug!(
                        "decisions runner: the answer to {id} was not taken ({})",
                        refused.code
                    );
                    return;
                }
                Err(error) => {
                    log::debug!(
                        "decisions runner: the register could not be asked for the answer to {id}: {error}"
                    );
                    return;
                }
            }
        } else {
            if note.claiming {
                // The register was asked for this answer and its reply was
                // lost. If it holds the answer for this computer, give it
                // back, and the next pass takes it afresh.
                match hub.release_question_notice(id).await {
                    // Not given back for certain: asked again on a later
                    // pass.
                    Err(error) if can_wait(&error) => {}
                    Ok(_) | Err(HubError::Api(_)) => {
                        note.claiming = false;
                        self.keep_note(question, &note);
                    }
                    Err(_) => {}
                }
            }
            return;
        };

        let mut failed = false;
        let mut switched_off = false;
        for thread in &question.threads {
            if note.sent.contains(thread) || note.stopped.contains(thread) {
                continue;
            }
            let Some(permit) = self.permit() else {
                switched_off = true;
                break;
            };
            note.trying.push(thread.clone());
            note.at = Some(now);
            self.keep_note(question, &note);
            let sent = self
                .t3
                .send_message(&permit, thread.as_str(), &message)
                .await;
            note.trying.retain(|trying| trying != thread);
            match sent {
                Ok(()) => {
                    note.sent.push(thread.clone());
                    log::info!("decisions runner: told thread {thread} the answer to {id}");
                }
                Err(failure) if failure.may_have_happened => {
                    note.stopped.push(thread.clone());
                    log::info!(
                        "decisions runner: thread {thread} may have been told the answer to {id}; it is not told again"
                    );
                }
                Err(_) => {
                    failed = true;
                    log::info!(
                        "decisions runner: thread {thread} could not be told the answer to {id}"
                    );
                }
            }
            self.keep_note(question, &note);
        }

        if !failed && !switched_off {
            note.done = true;
            self.keep_note(question, &note);
            log::info!(
                "decisions runner: the threads of {id} are told its answer ({} told, {} not confirmed)",
                note.sent.len(),
                note.stopped.len()
            );
            return;
        }
        if failed {
            note.attempts = note.attempts.saturating_add(1);
            note.failed_at = Some(now);
        }
        if note.sent.is_empty() && note.stopped.is_empty() {
            // Nothing went out: give the answer back, so that it can be
            // tried again, here or on another computer of the asker's.
            match hub.release_question_notice(id).await {
                // The register still holds the answer for this computer,
                // which goes on trying to tell the threads itself.
                Err(error) if can_wait(&error) => log::debug!(
                    "decisions runner: the answer to {id} could not be given back yet: {error}"
                ),
                Ok(_) | Err(HubError::Api(_)) => {
                    note.held_as = None;
                    log::info!("decisions runner: gave the answer to {id} back to be tried again");
                }
                Err(error) => log::debug!(
                    "decisions runner: the answer to {id} could not be given back yet: {error}"
                ),
            }
        }
        self.keep_note(question, &note);
        if note.attempts >= MAX_ATTEMPTS {
            log::info!(
                "decisions runner: gave up telling the threads of {id} its answer after {MAX_ATTEMPTS} tries"
            );
        }
    }
}
