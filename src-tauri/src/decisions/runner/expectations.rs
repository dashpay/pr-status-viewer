//! What the runner does for an expectation of the viewer's when they press
//! "Task an agent": it starts ONE thread in the T3 Code project they chose,
//! with the brief in `expectation_brief.md`. It acts in T3 Code, so it
//! happens only while "This computer carries out decisions" is on.
//!
//! - Only for an expectation that is open and expected of the viewer (or
//!   of a team they answer for). The register is read for it here: nothing
//!   the UI holds is trusted.
//! - On this computer: only in a folder that is one of T3 Code's own
//!   projects here, from the default branch of its clone, through the `t3`
//!   command.
//! - On the T3 Code on another computer: only when PR Status is connected
//!   to it with a sign-in that can start threads, and only in a project
//!   that T3 Code lists, by its id. T3 Code there makes the worktree from
//!   the base it picks, and holds the thread to the level the sign-in was
//!   approved at. It goes through the app's one gate for that computer
//!   (`t3::remote::mcp::acting_message`), with the same permit.
//! - The start counts against the day's allowance of started threads, as
//!   a prepared question's does: its place is taken before T3 Code is
//!   asked, and given back only when the thread certainly was not started.
//! - The thread is noted in the state file, so that the expectation's page
//!   can say that one was started, and where. A start with no clear answer
//!   is noted too, without a thread: one may run.
//!
//! The person lets the thread make their moves on that one expectation
//! (report it as done, offer another date, agree, ask, say why; never
//! decline), and the brief holds it to that. It makes them itself with
//! `decide`, so the register marks each as made by an agent. Nothing is
//! written to the register here.

use std::path::Path;

use chrono::NaiveDate;
use decisions_client::Hub;
use decisions_core::api::{ApiError, ErrorCode};
use decisions_core::expectation::Expectation;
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
    ExpectationTaskingResponse, OtherComputerChoice, OtherProjectChoice, T3ProjectChoice,
    TaskExpectationRequest, TaskTarget, TaskedThread,
};
use crate::t3::actions::{ActFailure, StartRequest, T3Actions};
use crate::t3::remote::act::RemoteStart;

/// The effort a thread tasked with an expectation runs at on this
/// computer. On the other computer the project's own settings decide.
const TASK_EFFORT: &str = "high";

pub(crate) const MSG_TASK_SWITCH_OFF: &str = "Turn on \"This computer carries out decisions\" in the Decisions settings to task an agent with an expectation.";
pub(crate) const MSG_NO_T3: &str =
    "T3 Code is not installed on this computer, so no thread can be started here.";
pub(crate) const MSG_NO_OTHER: &str = "PR Status is not connected to T3 Code on another computer with a sign-in that can start threads.";
const MSG_SWITCHED_OFF: &str = "\"This computer carries out decisions\" was turned off.";

/// Where a tasked thread was started, for the note of it.
struct Place {
    /// The project's folder.
    folder: String,
    /// The other computer, when it is not this one.
    environment: Option<String>,
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// What "Task an agent" has to offer for `id`: T3 Code's projects on
    /// this computer and on the other computer PR Status is connected to,
    /// and the threads already started for it from here. Reads only, so it
    /// answers with the switch off too.
    pub(super) async fn tasking(&self, id: &ExpectationId) -> ExpectationTaskingResponse {
        let projects = match self.projects.projects().await {
            Ok(found) => found,
            Err(error) => {
                log::debug!("decisions runner: T3 Code's projects could not be read: {error}");
                None
            }
        };
        let other = self
            .area
            .app
            .t3_remote_projects()
            .await
            .map(|remote| OtherComputerChoice {
                label: remote.label,
                projects: remote
                    .projects
                    .into_iter()
                    .map(|project| OtherProjectChoice {
                        id: project.id,
                        title: project.title,
                        root: project.root,
                        repo: project.repo,
                    })
                    .collect(),
                message: remote.message,
            });
        let mut started: Vec<TaskedThread> = self
            .state()
            .tasked
            .iter()
            .filter(|task| &task.expectation == id)
            .map(|task| TaskedThread {
                thread: task.thread.clone(),
                project: task.project.clone(),
                environment: task.environment.clone(),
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
            other,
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
        match request.on {
            TaskTarget::ThisComputer => self.task_here(hub, request, &expectation, note).await,
            TaskTarget::OtherComputer => self.task_there(hub, request, &expectation, note).await,
        }
    }

    /// The start on this computer, through the `t3` command.
    async fn task_here(
        &self,
        hub: &Hub,
        request: &TaskExpectationRequest,
        expectation: &Expectation,
        note: &str,
    ) -> Result<ThreadId, ApiError> {
        let settings = self.settings();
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
            expectation,
            person: hub.login(),
            note,
            project: &project.root,
            repo: project.repo.as_deref(),
            computer: None,
            base: &base,
        })
        .map_err(|why| refusal(ErrorCode::Unavailable, why))?;
        let (provider, model) = config::grader(&settings, GraderTier::Top);
        let folder = project.root.to_string_lossy().into_owned();
        let start = StartRequest {
            project: folder.clone(),
            title: brief::expectation_title(&expectation.id, &expectation.what),
            provider,
            model,
            effort: TASK_EFFORT.to_owned(),
            worktree: base,
            output_schema: None,
            message,
        };
        let today = self.take_task_start()?;
        let Some(permit) = self.permit() else {
            self.change(|state| state.give_back_start(today));
            return Err(refusal(ErrorCode::NotAllowed, MSG_SWITCHED_OFF));
        };
        let started = self.t3.start_thread(&permit, start).await;
        let place = Place {
            folder,
            environment: None,
        };
        self.note_task_start(&expectation.id, place, today, started)
    }

    /// The start on the T3 Code on another computer.
    async fn task_there(
        &self,
        hub: &Hub,
        request: &TaskExpectationRequest,
        expectation: &Expectation,
        note: &str,
    ) -> Result<ThreadId, ApiError> {
        let Some(remote) = self.area.app.t3_remote_projects().await else {
            return Err(refusal(ErrorCode::Unavailable, MSG_NO_OTHER));
        };
        if let Some(why) = &remote.message {
            return Err(refusal(
                ErrorCode::Unavailable,
                format!("{} cannot be asked now. {why}", remote.label),
            ));
        }
        // One of the projects T3 Code lists there, by its id.
        let chosen = request.project.trim();
        let Some(project) = remote.projects.iter().find(|project| project.id == chosen) else {
            return Err(invalid(
                "project",
                format!("Choose one of T3 Code's projects on {}.", remote.label),
            ));
        };
        let message = brief::render_expectation(&brief::ExpectationBrief {
            expectation,
            person: hub.login(),
            note,
            project: Path::new(&project.root),
            repo: project.repo.as_deref(),
            computer: Some(&remote.label),
            base: brief::DEFAULT_BRANCH_WORDS,
        })
        .map_err(|why| refusal(ErrorCode::Unavailable, why))?;
        let today = self.take_task_start()?;
        let Some(permit) = self.permit() else {
            self.change(|state| state.give_back_start(today));
            return Err(refusal(ErrorCode::NotAllowed, MSG_SWITCHED_OFF));
        };
        let start = RemoteStart {
            project_id: project.id.clone(),
            title: brief::expectation_title(&expectation.id, &expectation.what),
            message,
            // Made up for this one press: T3 Code makes one thread of it
            // however its answer travels, and a second press is another.
            request_id: format!(
                "pr-status-task-{}-{}",
                expectation.id,
                self.clock.now().timestamp_millis()
            ),
        };
        let started = self.area.app.t3_remote_start(&permit, start).await;
        let place = Place {
            folder: project.root.clone(),
            environment: Some(remote.label.clone()),
        };
        self.note_task_start(&expectation.id, place, today, started)
    }

    /// Takes a place in the day's allowance, as for a prepared question:
    /// in one step, before T3 Code is asked. Answers with the day.
    fn take_task_start(&self) -> Result<NaiveDate, ApiError> {
        let cap = config::starts_per_day(&self.settings());
        let today = self.clock.today();
        if self.change(|state| state.take_start(today, cap)) {
            Ok(today)
        } else {
            Err(refusal(
                ErrorCode::RateLimited,
                format!("Today's limit of {cap} started threads is reached."),
            ))
        }
    }

    /// Notes what became of a start, and answers as the command does.
    fn note_task_start(
        &self,
        id: &ExpectationId,
        place: Place,
        today: NaiveDate,
        started: Result<String, ActFailure>,
    ) -> Result<ThreadId, ApiError> {
        let on = place
            .environment
            .as_deref()
            .map(|label| format!(" on {label}"))
            .unwrap_or_default();
        let keep = |thread: Option<ThreadId>| {
            let started_at = self.clock.now();
            self.change(|state| {
                state.tasked.push(TaskedExpectation {
                    expectation: id.clone(),
                    thread,
                    project: place.folder.clone(),
                    environment: place.environment.clone(),
                    started_at,
                });
            });
        };
        match started {
            Ok(thread) => match ThreadId::parse(&thread) {
                Ok(thread) => {
                    keep(Some(thread.clone()));
                    log::info!("decisions runner: started thread {thread}{on} to work on {id}");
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
                    "decisions runner: the thread to work on {id} was not started{on}{}",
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
