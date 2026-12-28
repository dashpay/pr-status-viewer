//! What the runner does for an expectation of the viewer's when they press
//! "Task an agent": it starts ONE thread in the T3 Code project they chose,
//! with the brief in `expectation_brief.md`. It acts in T3 Code, so it
//! happens only while "This computer carries out decisions" is on.
//!
//! - Only for an expectation that is open and expected of the viewer (or
//!   of a team they answer for). The register is read for it here: nothing
//!   the UI holds is trusted.
//! - Only in a folder that is one of T3 Code's own projects on this
//!   computer, from the default branch of its clone.
//! - The start counts against the day's allowance of started threads, as
//!   a prepared question's does: its place is taken before T3 Code is
//!   asked, and given back only when the thread certainly was not started.
//! - The thread is noted in the state file, so that the expectation's page
//!   can say that one was started. A start with no clear answer is noted
//!   too, without a thread: one may run.
//!
//! The person lets the thread make their moves on that one expectation
//! (report it as done, offer another date, agree, ask, say why; never
//! decline), and the brief holds it to that. It makes them itself with
//! `decide`, so the register marks each as made by an agent. Nothing is
//! written to the register here.

use std::path::Path;

use decisions_client::Hub;
use decisions_core::api::{ApiError, ErrorCode};
use decisions_core::grading::GraderTier;
use decisions_core::ids::{ExpectationId, ThreadId};
use decisions_core::limits::MAX_NOTE_CHARS;

use super::projects::ProjectSource;
use super::state::TaskedExpectation;
use super::{Runner, brief};
use crate::config;
use crate::decisions::service::{api, invalid, refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::decisions::types::{
    ExpectationTaskingResponse, T3ProjectChoice, TaskExpectationRequest, TaskedThread,
};
use crate::t3::actions::{StartRequest, T3Actions};

/// The effort a thread tasked with an expectation runs at.
const TASK_EFFORT: &str = "high";

pub(crate) const MSG_TASK_SWITCH_OFF: &str = "Turn on \"This computer carries out decisions\" in the Decisions settings to task an agent with an expectation.";
pub(crate) const MSG_NO_T3: &str =
    "T3 Code is not installed on this computer, so no thread can be started here.";

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// What "Task an agent" has to offer for `id` on this computer: T3
    /// Code's projects, and the threads already started for it here.
    /// Reads only, so it answers with the switch off too.
    pub(super) async fn tasking(&self, id: &ExpectationId) -> ExpectationTaskingResponse {
        let projects = match self.projects.projects().await {
            Ok(found) => found,
            Err(error) => {
                log::debug!("decisions runner: T3 Code's projects could not be read: {error}");
                None
            }
        };
        let mut started: Vec<TaskedThread> = self
            .state()
            .tasked
            .iter()
            .filter(|task| &task.expectation == id)
            .map(|task| TaskedThread {
                thread: task.thread.clone(),
                project: task.project.clone(),
                started_at: task.started_at,
            })
            .collect();
        started.reverse();
        ExpectationTaskingResponse {
            projects: projects.map(|projects| {
                projects
                    .into_iter()
                    .map(|project| T3ProjectChoice {
                        root: project.root.to_string_lossy().into_owned(),
                        repo: project.repo,
                    })
                    .collect()
            }),
            started,
        }
    }

    /// Starts the one thread that works on the expectation `request`
    /// names, and answers with it.
    pub(super) async fn task(
        &self,
        hub: &Hub,
        request: &TaskExpectationRequest,
    ) -> Result<ThreadId, ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_TASK_SWITCH_OFF));
        }
        let note = request.note.trim();
        if note.chars().count() > MAX_NOTE_CHARS {
            return Err(invalid(
                "note",
                format!("The note is longer than {MAX_NOTE_CHARS} characters."),
            ));
        }

        // The expectation as the register has it now, whatever the page
        // showed.
        let id = &request.id;
        let expectation = hub
            .expectation(id)
            .await
            .map_err(api)?
            .expectation
            .expectation;
        if expectation.expected_of.answers() != hub.login() {
            return Err(refusal(
                ErrorCode::NotAllowed,
                format!(
                    "{id} is expected of {}, so it is theirs to task an agent with.",
                    expectation.expected_of.describe()
                ),
            ));
        }
        if !expectation.is_open() {
            return Err(refusal(
                ErrorCode::InvalidTransition,
                format!("{id} is closed, so there is nothing left to work on."),
            ));
        }

        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => return Err(refusal(ErrorCode::Unavailable, MSG_NO_T3)),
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
        // One of T3 Code's own project folders, and nothing else: a path
        // typed by hand starts nothing.
        let chosen = Path::new(request.project.trim());
        let Some(project) = projects.iter().find(|project| project.root == chosen) else {
            return Err(invalid(
                "project",
                "Choose one of T3 Code's projects on this computer.",
            ));
        };
        let Some(base) = self.projects.default_ref(&project.root).await else {
            return Err(invalid(
                "project",
                format!(
                    "The default branch of the clone at {} could not be read, so the thread has nothing to start from.",
                    project.root.display()
                ),
            ));
        };

        let message = brief::render_expectation(&brief::ExpectationBrief {
            expectation: &expectation,
            person: hub.login(),
            note,
            project: &project.root,
            repo: project.repo.as_deref(),
            base: &base,
        })
        .map_err(|why| refusal(ErrorCode::Unavailable, why))?;
        let (provider, model) = config::grader(&settings, GraderTier::Top);
        let folder = project.root.to_string_lossy().into_owned();
        let start = StartRequest {
            project: folder.clone(),
            title: brief::expectation_title(id, &expectation.what),
            provider,
            model,
            effort: TASK_EFFORT.to_owned(),
            worktree: base,
            output_schema: None,
            message,
        };
        // The day's allowance, as for a prepared question: a place in it
        // is taken here, in one step, before T3 Code is asked.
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
        let keep = |thread: Option<ThreadId>| {
            let started_at = self.clock.now();
            self.change(|state| {
                state.tasked.push(TaskedExpectation {
                    expectation: id.clone(),
                    thread,
                    project: folder.clone(),
                    started_at,
                });
            });
        };
        match self.t3.start_thread(&permit, start).await {
            Ok(thread) => match ThreadId::parse(&thread) {
                Ok(thread) => {
                    keep(Some(thread.clone()));
                    log::info!("decisions runner: started thread {thread} to work on {id}");
                    Ok(thread)
                }
                Err(_) => {
                    keep(None);
                    Err(refusal(
                        ErrorCode::Unavailable,
                        "T3 Code started a thread but gave it an id that cannot be kept. Look in T3 Code before trying again.",
                    ))
                }
            },
            Err(failure) => {
                if failure.may_have_happened {
                    // A thread may run: it keeps its place in the day's
                    // allowance, and the page says that one may run.
                    keep(None);
                } else {
                    self.change(|state| state.give_back_start(today));
                }
                log::info!(
                    "decisions runner: the thread to work on {id} was not started{}",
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
}
