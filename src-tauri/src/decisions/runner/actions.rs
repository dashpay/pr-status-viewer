//! Carrying out the actions of an answer the person confirmed.
//!
//! Each pass lists the actions this computer could take now and, for each
//! that is the viewer's to run:
//!
//! - `messageThread`: sends the message to the thread.
//! - `answerCard`: T3 Code's command cannot answer a question card, so the
//!   answer is sent to the thread as a message, worded as the answer to its
//!   question. It is a message, not a card answer: the card stays open in
//!   T3 Code until the thread moves on.
//! - `startThread`: starts the prepared thread, after two limits. A start
//!   waits, unclaimed, while the viewer has five or more open pull requests
//!   in the brief's repository, and while today's allowance of started
//!   threads is used up. The decision's page says which.
//! - `comment`: posts the comment on the issue or pull request, as the
//!   user, through the app's GitHub client.
//! - `releaseDecision`: the register does this itself; one that shows up is
//!   reported as done.
//!
//! An action is taken (claimed) before it runs and reported afterwards. It
//! never runs twice because of this computer: one that ran is reported, not
//! run again, even if the register could not be told at once; one that may
//! have run although it looks failed (no clear answer) is left alone until
//! the person asks for a retry; and one that failed is tried three times in
//! all, then left failed.
//!
//! The runner also attaches the pull request of a thread it started to the
//! decision, once, so the decision's page follows it.

use std::collections::HashMap;
use std::path::Path;

use decisions_client::{Hub, HubError, can_wait};
use decisions_core::Action;
use decisions_core::action::{ActionKind, ActionResult};
use decisions_core::api::{
    AddLinkRequest, ClaimRequest, CompleteActionRequest, ErrorCode, FailRequest,
};
use decisions_core::ids::{DecisionId, Repo, ThreadId};
use decisions_core::link::{LinkTarget, NewLink, WorkBrief};

use super::projects::{ProjectSource, Target, containing, for_repo};
use super::state::StartedWork;
use super::{ACTION_RETRY_AFTER, MAX_ATTEMPTS, PULL_REQUEST_SLOTS, Runner};
use crate::config;
use crate::decisions::source::{AppSide, HubBuilder};
use crate::error::AppError;
use crate::model::Snapshot;
use crate::t3::actions::{ActFailure, StartRequest, T3Actions};

/// Why an action did not run.
struct Failed {
    /// One plain sentence, for the decision's history.
    why: String,
    /// It may have run all the same: do not try it again by itself.
    unclear: bool,
}

impl Failed {
    fn sure(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            unclear: false,
        }
    }
}

impl From<ActFailure> for Failed {
    fn from(failure: ActFailure) -> Self {
        Self {
            why: failure.message,
            unclear: failure.may_have_happened,
        }
    }
}

/// Where prepared work is started, or why not.
enum Where {
    Here(Target),
    /// It cannot be started: one plain sentence.
    Nowhere(String),
    /// It could not be told right now: look again on the next pass.
    Later,
}

/// The message that answers a question card.
pub(crate) fn card_answer(decision: &DecisionId, answer: &str) -> String {
    format!(
        "This is the answer to the question you asked and are waiting on. It comes from decision {decision}, as a message because the question card could not be answered directly.\n\n{}",
        answer.trim()
    )
}

/// How many open pull requests of the viewer's own `snapshot` lists in
/// `repo`. Drafts count: they hold a slot too.
pub(crate) fn own_open_pull_requests(snapshot: Option<&Snapshot>, repo: &str) -> usize {
    snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.projects)
        .flat_map(|project| &project.prs)
        .filter(|pr| pr.is_mine && pr.repo.eq_ignore_ascii_case(repo))
        .count()
}

/// True for a failure of the comment after which it may be on GitHub all
/// the same: anything but a clear refusal.
fn comment_unclear(error: &AppError) -> bool {
    !matches!(
        error,
        AppError::NotFound(_)
            | AppError::InvalidInput(_)
            | AppError::Unauthorized(_)
            | AppError::NotSignedIn(_)
            | AppError::RateLimited { .. }
    )
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    /// Carries out the actions this computer could take now.
    pub(super) async fn run_actions(&self, hub: &Hub) {
        let actions = match hub.list_actions(true).await {
            Ok(listed) => self.area.part(listed).actions,
            Err(error) => {
                log::debug!("decisions runner: actions were not listed: {error}");
                return;
            }
        };
        let mut queued: HashMap<String, String> = HashMap::new();
        for action in actions {
            if &action.run_by != hub.login() {
                continue;
            }
            let note = self
                .state()
                .actions
                .get(action.id.as_str())
                .cloned()
                .unwrap_or_default();
            if let Some(result) = note.ran {
                // It ran on an earlier pass and the register was not told.
                self.report_done(hub, &action, result).await;
                continue;
            }
            let tried = action.attempts.saturating_sub(note.forgiven);
            if note.stopped || tried >= MAX_ATTEMPTS {
                // Given up on, until the person asks again.
                continue;
            }
            if tried > 0
                && note
                    .failed_at
                    .is_some_and(|at| self.clock.now() - at < ACTION_RETRY_AFTER)
            {
                // It failed here a moment ago: give what was wrong time to
                // pass. A retry the person asked for is not held up, because
                // it starts the count of tries again.
                continue;
            }
            if let Some(reason) = self.run_action(hub, &action).await {
                queued.insert(action.id.as_str().to_owned(), reason);
            }
        }
        let mut held = self.queued();
        for (action, reason) in &queued {
            // Said once, when it starts to wait or the reason changes.
            if held.get(action) != Some(reason) {
                log::info!("decisions runner: action {action} waits: {reason}");
            }
        }
        *held = queued;
    }

    /// Runs one action. Answers with why it waits, when it was left
    /// unclaimed to wait.
    async fn run_action(&self, hub: &Hub, action: &Action) -> Option<String> {
        match &action.kind {
            ActionKind::StartThread { brief, .. } => {
                return self.start_work(hub, action, brief).await;
            }
            ActionKind::MessageThread { thread, text } => {
                if self.take(hub, action).await {
                    let sent = self.send(thread, text).await;
                    self.settle(hub, action, sent.map(|()| ActionResult::Sent))
                        .await;
                }
            }
            ActionKind::AnswerCard { thread, answer, .. } => {
                if self.take(hub, action).await {
                    let text = card_answer(&action.decision, answer);
                    let sent = self.send(thread, &text).await;
                    self.settle(hub, action, sent.map(|()| ActionResult::Answered))
                        .await;
                }
            }
            ActionKind::Comment { repo, number, body } => {
                if self.take(hub, action).await {
                    let posted = if self.settings().enabled {
                        self.area
                            .app
                            .comment(repo.as_str(), *number, body)
                            .await
                            .map(|url| ActionResult::Commented { url })
                            .map_err(|error| Failed {
                                unclear: comment_unclear(&error),
                                why: format!(
                                    "The comment on {repo}#{number} was not posted: {}",
                                    crate::decisions::service::sentence(&error.to_string())
                                ),
                            })
                    } else {
                        Err(Failed::sure(SWITCHED_OFF))
                    };
                    self.settle(hub, action, posted).await;
                }
            }
            ActionKind::ReleaseDecision { .. } => {
                // The register releases the other decision itself when the
                // plan is confirmed. One that shows up here has nothing
                // left to do but to be reported.
                if self.take(hub, action).await {
                    self.settle(hub, action, Ok(ActionResult::Released)).await;
                }
            }
        }
        None
    }

    /// Takes the action for this computer. False when it is not this
    /// computer's to take right now.
    async fn take(&self, hub: &Hub, action: &Action) -> bool {
        match hub.claim_action(&action.id, ClaimRequest::default()).await {
            Ok(_) => true,
            Err(error) => {
                log::debug!(
                    "decisions runner: action {} of {} was not taken: {error}",
                    action.id,
                    action.decision
                );
                false
            }
        }
    }

    async fn send(&self, thread: &ThreadId, text: &str) -> Result<(), Failed> {
        let Some(permit) = self.permit() else {
            return Err(Failed::sure(SWITCHED_OFF));
        };
        self.t3
            .send_message(&permit, thread.as_str(), text)
            .await
            .map_err(Failed::from)
    }

    /// Reports what came of an action this computer holds.
    async fn settle(&self, hub: &Hub, action: &Action, outcome: Result<ActionResult, Failed>) {
        match outcome {
            Ok(result) => {
                // Noted before the register is told: an action that ran is
                // reported on a later pass if it cannot be now, never run
                // again.
                let now = self.clock.now();
                self.change(|state| {
                    let note = state
                        .actions
                        .entry(action.id.as_str().to_owned())
                        .or_default();
                    note.ran = Some(result.clone());
                    note.at = Some(now);
                });
                log::info!(
                    "decisions runner: carried out action {} of {} ({})",
                    action.id,
                    action.decision,
                    action.kind.label()
                );
                self.report_done(hub, action, result).await;
            }
            Err(failed) => {
                let now = self.clock.now();
                self.change(|state| {
                    let note = state
                        .actions
                        .entry(action.id.as_str().to_owned())
                        .or_default();
                    note.stopped |= failed.unclear;
                    note.failed_at = Some(now);
                    note.at = Some(now);
                });
                log::info!(
                    "decisions runner: action {} of {} failed ({}){}",
                    action.id,
                    action.decision,
                    action.kind.label(),
                    if failed.unclear {
                        "; it may have happened, so it is not tried again"
                    } else {
                        ""
                    }
                );
                let request = FailRequest { error: failed.why };
                if let Err(error) = hub.fail_action(&action.id, request).await {
                    log::warn!(
                        "decisions runner: the failure of action {} was not reported: {error}",
                        action.id
                    );
                }
            }
        }
    }

    /// Tells the register that an action ran. The note that it ran is kept
    /// until the register has answered, one way or the other.
    async fn report_done(&self, hub: &Hub, action: &Action, result: ActionResult) {
        // The hold may have run out since the action ran: take it again.
        let request = CompleteActionRequest { result };
        let mut told = hub.complete_action(&action.id, request.clone()).await;
        if matches!(&told, Err(HubError::Api(refused)) if refused.code != ErrorCode::InvalidInput)
            && hub
                .claim_action(&action.id, ClaimRequest::default())
                .await
                .is_ok()
        {
            told = hub.complete_action(&action.id, request).await;
        }
        match told {
            Ok(_) => {}
            // The register could not answer just now (a busy database,
            // say). That is no word on the action: what it did stays
            // noted, so it is reported later and never run a second time.
            Err(error) if can_wait(&error) => {
                log::warn!(
                    "decisions runner: action {} ran, and the register could not be told yet: {error}",
                    action.id
                );
                return;
            }
            Err(HubError::Api(refused)) => log::warn!(
                "decisions runner: the register did not take the result of action {} ({}): {}",
                action.id,
                refused.code,
                refused.message
            ),
            Err(error) => {
                log::warn!(
                    "decisions runner: action {} ran, and the register could not be told yet: {error}",
                    action.id
                );
                return;
            }
        }
        self.change(|state| {
            if let Some(note) = state.actions.get_mut(action.id.as_str()) {
                note.ran = None;
            }
        });
    }

    /// Starts prepared work, unless it has to wait. Answers with why it
    /// waits.
    async fn start_work(&self, hub: &Hub, action: &Action, brief: &WorkBrief) -> Option<String> {
        let target = match self.work_target(hub, action, brief).await {
            Where::Here(target) => target,
            Where::Later => return None,
            Where::Nowhere(why) => {
                if self.take(hub, action).await {
                    self.settle(hub, action, Err(Failed::sure(why))).await;
                }
                return None;
            }
        };
        // The two limits, before the action is taken: one that waits stays
        // free in the register.
        if let Some(repo) = &target.repo {
            let snapshot = self.area.app.snapshot();
            if own_open_pull_requests(snapshot.as_ref(), repo) >= PULL_REQUEST_SLOTS {
                return Some(format!("Waiting for a free pull request slot in {repo}."));
            }
        }
        // A place in the day's allowance is taken here, in one step,
        // before anything is awaited: taking the action and starting the
        // thread both take time, and another start may be asked for
        // meanwhile. It is given back when no thread was started for
        // certain.
        let cap = config::starts_per_day(&self.settings());
        let today = self.clock.today();
        if !self.change(|state| state.take_start(today, cap)) {
            return Some(format!(
                "Today's limit of {cap} started threads is reached."
            ));
        }
        if !self.take(hub, action).await {
            self.change(|state| state.give_back_start(today));
            return None;
        }
        let Some(permit) = self.permit() else {
            self.change(|state| state.give_back_start(today));
            self.settle(hub, action, Err(Failed::sure(SWITCHED_OFF)))
                .await;
            return None;
        };
        let request = StartRequest {
            project: target.project,
            title: brief.title.trim().to_owned(),
            provider: brief.provider.trim().to_owned(),
            model: brief.model.trim().to_owned(),
            effort: brief.effort.as_str().to_owned(),
            worktree: brief.base_branch.trim().to_owned(),
            output_schema: None,
            message: brief.prompt.clone(),
        };
        let started = self.t3.start_thread(&permit, request).await;
        let outcome = match started {
            Ok(thread) => match ThreadId::parse(&thread) {
                Ok(thread) => {
                    let now = self.clock.now();
                    self.change(|state| {
                        state.started.push(StartedWork {
                            decision: action.decision.clone(),
                            thread: thread.clone(),
                            started_at: now,
                            linked: Vec::new(),
                        });
                    });
                    log::info!(
                        "decisions runner: started thread {thread} for {} (action {})",
                        action.decision,
                        action.id
                    );
                    Ok(ActionResult::ThreadStarted { thread })
                }
                // A thread runs: its place in the allowance stays taken.
                Err(_) => Err(Failed {
                    why: "T3 Code started a thread but gave it an id the register cannot keep. Look in T3 Code before trying again.".to_owned(),
                    unclear: true,
                }),
            },
            Err(failure) => {
                if !failure.may_have_happened {
                    // Certainly no thread: its place is given back. One
                    // that may run keeps it.
                    self.change(|state| state.give_back_start(today));
                }
                Err(Failed::from(failure))
            }
        };
        self.settle(hub, action, outcome).await;
        None
    }

    /// The T3 project prepared work is started in: the one its brief names
    /// when that is a T3 Code project folder on this computer, or a path
    /// inside one; otherwise the project that is a clone of the decision's
    /// repository.
    async fn work_target(&self, hub: &Hub, action: &Action, brief: &WorkBrief) -> Where {
        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => {
                return Where::Nowhere(
                    "T3 Code is not installed on this computer, so the thread cannot be started here."
                        .to_owned(),
                );
            }
            Err(error) => {
                log::debug!("decisions runner: T3 Code's projects could not be read: {error}");
                return Where::Later;
            }
        };
        let named = brief.t3_project.trim();
        if let Some(project) = containing(&projects, Path::new(named)) {
            return Where::Here(Target {
                project: named.to_owned(),
                root: project.root.clone(),
                repo: project.repo.clone(),
            });
        }
        let decision = match hub.read(&action.decision).await {
            Ok(read) => read.decision.decision,
            Err(error) if can_wait(&error) => return Where::Later,
            Err(HubError::Api(refused)) => {
                return Where::Nowhere(format!(
                    "The decision could not be read to find its repository: {}",
                    refused.message
                ));
            }
            Err(_) => return Where::Later,
        };
        let Some(repo) = decision.project else {
            return Where::Nowhere(format!(
                "\"{named}\" is not a T3 Code project folder on this computer, and the decision names no repository to find one by."
            ));
        };
        match for_repo(&projects, repo.as_str()) {
            Some(project) => Where::Here(Target {
                project: project.root.to_string_lossy().into_owned(),
                root: project.root.clone(),
                repo: Some(repo.as_str().to_owned()),
            }),
            None => Where::Nowhere(format!(
                "\"{named}\" is not a T3 Code project folder on this computer, and no T3 Code project here is a clone of {repo}."
            )),
        }
    }

    /// Attaches to its decision the pull request of each thread the runner
    /// started, as a link the decision blocks, once. The app's snapshot
    /// says which threads are tied to which pull request.
    pub(super) async fn attach_pull_requests(&self, hub: &Hub) {
        let started = self.state().started.clone();
        if started.is_empty() {
            return;
        }
        let Some(snapshot) = self.area.app.snapshot() else {
            return;
        };
        for work in started {
            let tied: Vec<(String, u64, String)> = snapshot
                .projects
                .iter()
                .flat_map(|project| &project.prs)
                .filter(|pr| {
                    pr.t3_threads
                        .iter()
                        .any(|thread| thread.thread_id == work.thread.as_str())
                })
                .filter(|pr| !work.linked.iter().any(|id| id.eq_ignore_ascii_case(&pr.id)))
                .map(|pr| (pr.repo.clone(), pr.number, pr.id.clone()))
                .collect();
            for (repo, number, id) in tied {
                if self.attach(hub, &work.decision, &repo, number).await {
                    self.change(|state| {
                        if let Some(held) = state.started.iter_mut().find(|held| {
                            held.thread == work.thread && held.decision == work.decision
                        }) {
                            held.linked.push(id);
                        }
                    });
                }
            }
        }
    }

    /// Adds the link. True when there is nothing left to try: it was
    /// added, it was there already, or the register refused it for good
    /// (the decision has ended, or is not the viewer's to change), which is
    /// dropped quietly.
    async fn attach(&self, hub: &Hub, decision: &DecisionId, repo: &str, number: u64) -> bool {
        let Ok(repo) = Repo::parse(repo) else {
            return true;
        };
        let held = match hub.read(decision).await {
            Ok(read) => read.decision.decision,
            Err(error) if can_wait(&error) => return false,
            Err(HubError::Api(_)) => return true,
            Err(_) => return false,
        };
        let there = held.links.iter().any(|link| {
            matches!(&link.target,
                LinkTarget::PullRequest { repo: r, number: n, .. } if r == &repo && *n == number)
        });
        if there {
            return true;
        }
        let request = AddLinkRequest {
            expected_version: held.version,
            link: NewLink::blocks(LinkTarget::pull_request(repo.clone(), number)),
        };
        match hub.add_link(decision, request).await {
            Ok(_) => {
                log::info!("decisions runner: attached pull request {repo}#{number} to {decision}");
                true
            }
            // Someone edited the decision meanwhile: try again next pass.
            Err(HubError::Api(refused)) if refused.code == ErrorCode::VersionConflict => false,
            Err(error) if can_wait(&error) => false,
            Err(HubError::Api(refused)) => {
                log::debug!(
                    "decisions runner: {repo}#{number} was not attached to {decision}: {}",
                    refused.message
                );
                true
            }
            Err(_) => false,
        }
    }
}

const SWITCHED_OFF: &str =
    "\"This computer carries out decisions\" was turned off before this could run.";
