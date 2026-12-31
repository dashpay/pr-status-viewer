//! Every command of the Decisions area, as a method: one per entry of
//! `TAURI_CONTRACT` in `src/decisions/api.ts`. `commands.rs` wraps each for
//! Tauri and adds nothing.
//!
//! Almost all of them are one call on the hub, which routes it to the
//! register the decision lives in and merges the two where a screen shows
//! both. Every failure is core's `ApiError`. The app holds no rule about a
//! decision: whatever a register refuses is answered as the register said
//! it.
//!
//! The connection commands (`connection`, `set_address`, `sign_in`,
//! `sign_out`) are in `service.rs`.

use decisions_client::{Filed, Hub};
use decisions_core::Action;
use decisions_core::action::ActionState;
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddLinkResponse, AddOptionRequest, AddPersonRequest,
    ApiError, CancelGradingRequest, ChangeTypeRequest, CommentResponse, ConfirmDraftRequest,
    ConfirmDraftResponse, ConfirmPlanRequest, CreateDeviceRequest, CreateDeviceResponse,
    DecideTogetherRequest, DecideTogetherResponse, DecisionResponse, DecisionView, DeferRequest,
    DevicesResponse, DismissDraftRequest, DraftResponse, EditOptionRequest, Empty, ErrorCode,
    ExpectationResponse, ExpectationView, FileDecisionRequest, FileDecisionResponse,
    FileExpectationRequest, FileExpectationResponse, FileQuestionRequest, FileQuestionResponse,
    FindDecisionsQuery, FindDecisionsResponse, ListDecisionsQuery, ListDevicesQuery,
    ListDraftsQuery, ListExpectationsQuery, ListQuestionsQuery, LogEntry, MeResponse,
    MoveExpectationRequest, MoveQuestionRequest, NotADecisionRequest, Page, PeopleResponse,
    PersonResponse, PlanResponse, PreviewPlanRequest, PutTeamRequest, QuestionResponse,
    QuestionView, RecordOutcomeRequest, RecordOutcomeResponse, RegradeRequest, RegradeResponse,
    ReplaceRequest, ResumeRequest, TeamResponse, TeamsResponse, UpdateDecisionRequest,
    VersionQuery, WithdrawRequest,
};
use decisions_core::api::{
    AskRoadmapRunRequest, AskRoadmapRunResponse, ListRoadmapRunsQuery, QaCoverageQuery,
    QaCoverageResponse, RoadmapRunResponse, RoadmapRunsResponse,
};
use decisions_core::api::{
    CategoryResponse, CreateEpicRequest, CreateEpicResponse, EpicResponse, JoinEpicRequest,
    JoinEpicResponse, LeaveEpicRequest, PutCategoryRequest, ReadRoadmapQuery, RoadmapView,
    UpdateEpicRequest, UpdateEpicResponse,
};
use decisions_core::api::{
    ConfirmMeetingDraftRequest, ConfirmMeetingDraftResponse, DiscardMeetingDraftRequest,
    EditMeetingDraftRequest, ListMeetingsQuery, MeetingResponse, MeetingView,
};
use decisions_core::api::{NudgeSettingsView, PutNudgeSettingsRequest};
use decisions_core::decision::Visibility;
use decisions_core::expectation::Trace;
use decisions_core::ids::{
    CategoryName, DecisionId, DeviceId, DraftId, EpicId, ExpectationId, LinkId, Login,
    MeetingDraftId, MeetingId, OptionId, QuestionId, RoadmapRunId, TeamName,
};
use decisions_core::inbox::InboxDraft;

use super::service::{Decisions, api, app_error, invalid, refusal};
use super::source::OpenUrl;
use super::source::{AppSide, HubBuilder};
use super::types::{
    ActionView, BringInMeetingRequest, DecisionActionsResponse, EventsQuery,
    ExpectationTaskingResponse, FollowUpRequest, GoogleMeetStatus, GoogleReadingSettings,
    MeetingQueue, MeetingQueueEntry, MoveWarnings, PrepareQuestionRequest, PrepareQuestionResponse,
    RunnerSettings, RunnerSettingsInput, TaskExpectationRequest, TaskExpectationResponse,
};
use crate::config::STARTS_PER_DAY_RANGE;

const MSG_DESKTOP_ONLY_RUNNER: &str =
    "Carrying out decisions is only in PR Status on a desktop computer.";
const MSG_DESKTOP_ONLY_FOLLOW_UP: &str =
    "Asking the grader a follow-up is only in PR Status on a desktop computer.";
const MSG_DESKTOP_ONLY_MOVE: &str =
    "Moving a decision off a computer is only in PR Status on a desktop computer.";
const MSG_DESKTOP_ONLY_PREPARE: &str =
    "Having an agent prepare a question as a decision is only in PR Status on a desktop computer.";
const MSG_DESKTOP_ONLY_TASK: &str =
    "Tasking an agent with an expectation is only in PR Status on a desktop computer.";
const MSG_DESKTOP_ONLY_GROUP: &str =
    "Grouping the roadmap is only started from PR Status on a desktop computer.";
pub(crate) const MSG_DESKTOP_ONLY_MEETINGS: &str =
    "Meetings are brought in and drafted only in PR Status on a desktop computer.";
pub(crate) const MSG_DESKTOP_ONLY_GOOGLE: &str =
    "Google Meet is read only by PR Status on a desktop computer.";
/// How long Settings waits for the team's service to say which Google
/// client the team has, before it shows what is already known.
pub(crate) const GOOGLE_REFRESH_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

fn same_text(a: Option<&str>, b: &str) -> bool {
    a.is_some_and(|a| a.trim().eq_ignore_ascii_case(b.trim()))
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    // ---- Reads ----

    /// Who the caller is, as the service knows this device. With no
    /// service to ask: the viewer's login, not an admin, no device.
    pub async fn who_am_i(&self) -> Result<MeResponse, ApiError> {
        self.hub().await?.who_am_i().await.map_err(api)
    }

    /// The viewer's decisions waiting for their answer, from both
    /// registers, in core's order.
    pub async fn needs_me(&self) -> Result<Vec<DecisionView>, ApiError> {
        let merged = self.hub().await?.needs_me().await.map_err(api)?;
        Ok(self.part(merged))
    }

    pub async fn list(&self, query: ListDecisionsQuery) -> Result<Page<DecisionView>, ApiError> {
        let merged = self.hub().await?.list(query).await.map_err(api)?;
        Ok(self.part(merged))
    }

    pub async fn read(&self, id: DecisionId) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.read(&id).await.map_err(api)
    }

    pub async fn find(&self, query: FindDecisionsQuery) -> Result<FindDecisionsResponse, ApiError> {
        let merged = self.hub().await?.find(query).await.map_err(api)?;
        Ok(self.part(merged))
    }

    /// The team log, or one decision's history. The UI's `area` filter is
    /// applied here, to the page the registers answered with.
    pub async fn events(&self, query: EventsQuery) -> Result<Page<LogEntry>, ApiError> {
        let EventsQuery { query, area } = query;
        let merged = self.hub().await?.events(query).await.map_err(api)?;
        let mut page = self.part(merged);
        if let Some(area) = area.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            page.items
                .retain(|entry| same_text(entry.area.as_deref(), area));
        }
        Ok(page)
    }

    pub async fn inbox(&self, query: ListDraftsQuery) -> Result<Page<InboxDraft>, ApiError> {
        let merged = self.hub().await?.inbox(query).await.map_err(api)?;
        Ok(self.part(merged))
    }

    pub async fn preview_plan(
        &self,
        id: DecisionId,
        request: PreviewPlanRequest,
    ) -> Result<PlanResponse, ApiError> {
        self.hub()
            .await?
            .preview_plan(&id, request)
            .await
            .map_err(api)
    }

    // ---- Filing and describing ----

    /// Files a decision where its visibility says: a local one in the
    /// register on this computer, a team one in the service. A team filing
    /// the service cannot be reached for is kept and sent later; the caller
    /// is told so, because there is no decision to show yet.
    pub async fn file(
        &self,
        request: FileDecisionRequest,
    ) -> Result<FileDecisionResponse, ApiError> {
        match self.hub().await?.file(request).await.map_err(api)? {
            Filed::Done(filed) => Ok(filed),
            Filed::Queued { .. } => Err(refusal(
                ErrorCode::Unavailable,
                if self.desktop {
                    "The decisions service could not be reached. Your decision is kept on this computer and is filed as soon as the service answers."
                } else {
                    "The decisions service could not be reached. Your decision is kept while PR Status stays open, and is filed as soon as the service answers."
                },
            )),
        }
    }

    pub async fn update(
        &self,
        id: DecisionId,
        request: UpdateDecisionRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.update(&id, request).await.map_err(api)
    }

    pub async fn add_option(
        &self,
        id: DecisionId,
        request: AddOptionRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .add_option(&id, request)
            .await
            .map_err(api)
    }

    pub async fn edit_option(
        &self,
        id: DecisionId,
        option: OptionId,
        request: EditOptionRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .edit_option(&id, &option, request)
            .await
            .map_err(api)
    }

    pub async fn remove_option(
        &self,
        id: DecisionId,
        option: OptionId,
        query: VersionQuery,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .remove_option(&id, &option, query)
            .await
            .map_err(api)
    }

    pub async fn add_link(
        &self,
        id: DecisionId,
        request: AddLinkRequest,
    ) -> Result<AddLinkResponse, ApiError> {
        self.hub().await?.add_link(&id, request).await.map_err(api)
    }

    pub async fn remove_link(
        &self,
        id: DecisionId,
        link: LinkId,
        query: VersionQuery,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .remove_link(&id, &link, query)
            .await
            .map_err(api)
    }

    pub async fn comment(
        &self,
        id: DecisionId,
        request: AddCommentRequest,
    ) -> Result<CommentResponse, ApiError> {
        self.hub().await?.comment(&id, request).await.map_err(api)
    }

    pub async fn request_regrade(
        &self,
        id: DecisionId,
        request: RegradeRequest,
    ) -> Result<RegradeResponse, ApiError> {
        let regraded = self
            .hub()
            .await?
            .request_regrade(&id, request)
            .await
            .map_err(api)?;
        self.wake_runner();
        Ok(regraded)
    }

    pub async fn cancel_grading(
        &self,
        id: DecisionId,
        request: CancelGradingRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .cancel_grading(&id, request)
            .await
            .map_err(api)
    }

    /// Changes who can read a decision. Between the whole team and its
    /// readers on any device: it is the decider's word, like an answer. To
    /// or from this computer it is moved, which only a computer that keeps
    /// decisions can do: a phone's hub has no register and refuses.
    pub async fn change_type(
        &self,
        id: DecisionId,
        request: ChangeTypeRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .change_decision_type(&id, request)
            .await
            .map_err(api)
    }

    /// What to look at before a local decision is moved to the team's
    /// register for the readers `to` names. Read from this computer's
    /// register alone: nothing is sent. Desktop only, as moving is.
    pub async fn preview_move(
        &self,
        id: DecisionId,
        to: Visibility,
    ) -> Result<MoveWarnings, ApiError> {
        if !self.desktop {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_MOVE));
        }
        let (_, preview) = self.hub().await?.preview_move(&id, to).await.map_err(api)?;
        Ok(preview.into())
    }

    // ---- Answering and closing ----

    pub async fn record_outcome(
        &self,
        id: DecisionId,
        request: RecordOutcomeRequest,
    ) -> Result<RecordOutcomeResponse, ApiError> {
        self.hub()
            .await?
            .record_outcome(&id, request)
            .await
            .map_err(api)
    }

    /// One step of deciding with colleagues: the team's service only.
    pub async fn decide_together(
        &self,
        id: DecisionId,
        request: DecideTogetherRequest,
    ) -> Result<DecideTogetherResponse, ApiError> {
        self.hub()
            .await?
            .decide_together(&id, request)
            .await
            .map_err(api)
    }

    /// The actions of a decision with why the runner on this computer holds
    /// one back, when it does. Only an action that could run now has a
    /// reason: one that is running, done or not confirmed is not waiting.
    fn action_views(&self, actions: Vec<Action>) -> DecisionActionsResponse {
        let runner = self.runner();
        DecisionActionsResponse {
            actions: actions
                .into_iter()
                .map(|action| {
                    let waits = matches!(
                        action.state,
                        ActionState::Planned | ActionState::Failed { .. }
                    );
                    let queued_reason = runner
                        .filter(|_| waits)
                        .and_then(|runner| runner.queued_reason(&action.id));
                    ActionView {
                        action,
                        queued_reason,
                    }
                })
                .collect(),
        }
    }

    pub async fn actions(&self, id: DecisionId) -> Result<DecisionActionsResponse, ApiError> {
        let listed = self.hub().await?.actions(&id).await.map_err(api)?;
        Ok(self.action_views(listed.actions))
    }

    /// The decider's "confirm once", and Retry. The first call lets the
    /// planned actions run, as core's `confirmPlan`. A later call, for a
    /// plan that is confirmed already and has failed actions, is the retry:
    /// the register already lets a failed action be taken again, so what is
    /// left to do is on this computer, where the runner forgets that it
    /// gave up on them. Only the decider may, and a colleague who decided
    /// with them, at the version they saw.
    pub async fn confirm_plan(
        &self,
        id: DecisionId,
        request: ConfirmPlanRequest,
    ) -> Result<DecisionActionsResponse, ApiError> {
        let hub = self.hub().await?;
        let actions = match hub.confirm_plan(&id, request).await {
            Ok(confirmed) => confirmed.actions,
            Err(error) => {
                let refused = api(error);
                if refused.code != ErrorCode::InvalidTransition {
                    return Err(refused);
                }
                self.retry(&hub, &id, request, refused).await?
            }
        };
        if let Some(runner) = self.runner() {
            let failed: Vec<Action> = actions
                .iter()
                .filter(|action| matches!(action.state, ActionState::Failed { .. }))
                .cloned()
                .collect();
            runner.retry(&failed);
            runner.wake();
        }
        Ok(self.action_views(actions))
    }

    /// The actions of an already confirmed plan, when the caller may ask
    /// for its failed ones to run again. `refused` is the register's own
    /// answer, which stands when this is not a retry.
    async fn retry(
        &self,
        hub: &Hub,
        id: &DecisionId,
        request: ConfirmPlanRequest,
        refused: ApiError,
    ) -> Result<Vec<Action>, ApiError> {
        let actions = hub.actions(id).await.map_err(api)?.actions;
        let confirmed = !actions.is_empty()
            && actions
                .iter()
                .all(|action| action.state != ActionState::AwaitingConfirmation);
        let any_failed = actions
            .iter()
            .any(|action| matches!(action.state, ActionState::Failed { .. }));
        if !confirmed || !any_failed {
            return Err(refused);
        }
        let decision = hub.read(id).await.map_err(api)?.decision.decision;
        decision
            .check_version(request.expected_version)
            .map_err(ApiError::from)?;
        if !decision.is_party(hub.login()) {
            return Err(refusal(
                ErrorCode::NotTheDecider,
                format!("Only the decider, {}, may do this.", decision.decider),
            ));
        }
        Ok(actions)
    }

    pub async fn defer(
        &self,
        id: DecisionId,
        request: DeferRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.defer(&id, request).await.map_err(api)
    }

    pub async fn resume(
        &self,
        id: DecisionId,
        request: ResumeRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.resume(&id, request).await.map_err(api)
    }

    pub async fn withdraw(
        &self,
        id: DecisionId,
        request: WithdrawRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.withdraw(&id, request).await.map_err(api)
    }

    pub async fn replace(
        &self,
        id: DecisionId,
        request: ReplaceRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub().await?.replace(&id, request).await.map_err(api)
    }

    pub async fn not_a_decision(
        &self,
        id: DecisionId,
        request: NotADecisionRequest,
    ) -> Result<DecisionResponse, ApiError> {
        self.hub()
            .await?
            .not_a_decision(&id, request)
            .await
            .map_err(api)
    }

    pub async fn confirm_draft(
        &self,
        draft: DraftId,
        request: ConfirmDraftRequest,
    ) -> Result<ConfirmDraftResponse, ApiError> {
        self.hub()
            .await?
            .confirm_draft(&draft, request)
            .await
            .map_err(api)
    }

    pub async fn dismiss_draft(
        &self,
        draft: DraftId,
        request: DismissDraftRequest,
    ) -> Result<DraftResponse, ApiError> {
        self.hub()
            .await?
            .dismiss_draft(&draft, request)
            .await
            .map_err(api)
    }

    // ---- Desktop only ----

    /// Sends the person's question to the thread that graded the decision.
    /// Desktop only, and only while "This computer carries out decisions"
    /// is on: the runner sends it, and refuses otherwise.
    pub async fn ask_follow_up(
        &self,
        id: DecisionId,
        request: FollowUpRequest,
    ) -> Result<(), ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_FOLLOW_UP));
        };
        let text = request.text.trim();
        if text.is_empty() {
            return Err(invalid("text", "The question is empty."));
        }
        let hub = self.hub().await?;
        runner.ask_follow_up(&hub, &id, text).await
    }

    /// Starts one T3 Code thread that prepares the person's question as a
    /// decision for whoever is asked, in place of asking the question.
    /// Desktop only, and only while "This computer carries out decisions"
    /// is on: the runner starts it, and refuses otherwise.
    pub async fn prepare_question(
        &self,
        request: PrepareQuestionRequest,
    ) -> Result<PrepareQuestionResponse, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_PREPARE));
        };
        let hub = self.hub().await?;
        let thread = runner.prepare_question(&hub, &request).await?;
        Ok(PrepareQuestionResponse { thread })
    }

    /// What "Task an agent" has to offer for one expectation on this
    /// computer: T3 Code's projects, and the threads already started for
    /// it here. Reads only. Desktop only.
    pub async fn expectation_tasking(
        &self,
        id: ExpectationId,
    ) -> Result<ExpectationTaskingResponse, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_TASK));
        };
        Ok(runner.expectation_tasking(&id).await)
    }

    /// Starts one T3 Code thread that works on an expectation of the
    /// viewer's, in the T3 Code project they chose. Desktop only, and only
    /// while "This computer carries out decisions" is on: the runner
    /// starts it, and refuses otherwise.
    pub async fn task_expectation(
        &self,
        request: TaskExpectationRequest,
    ) -> Result<TaskExpectationResponse, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_TASK));
        };
        let hub = self.hub().await?;
        let thread = runner.task_expectation(&hub, &request).await?;
        Ok(TaskExpectationResponse { thread })
    }

    /// "Group now": asks the runner to take a grouping run of the roadmap
    /// at once and start its one thread. Desktop only, and only while both
    /// "This computer carries out decisions" and "Group the roadmap on
    /// this computer" are on: the runner refuses otherwise, and when the
    /// day's allowance of started threads is used up.
    pub async fn group_roadmap_now(&self) -> Result<Empty, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_GROUP));
        };
        let hub = self.hub().await?;
        runner.group_roadmap_now(&hub).await?;
        Ok(Empty {})
    }

    pub fn runner_settings(&self) -> Result<RunnerSettings, ApiError> {
        if !self.desktop {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_RUNNER));
        }
        let runner = self.app.settings().runner;
        Ok(RunnerSettings {
            enabled: runner.enabled,
            max_starts_per_day: crate::config::starts_per_day(&runner),
            grade_new_decisions: runner.grade_new_decisions,
            group_roadmap: runner.group_roadmap,
            draft_meetings: runner.draft_meetings,
            answer_whats_left: runner.answer_whats_left,
            run_qa: runner.run_qa,
        })
    }

    /// Saves the switch and its three settings. The grader's provider and
    /// its two models in the config file are left as they are.
    pub fn set_runner_settings(
        &self,
        settings: RunnerSettingsInput,
    ) -> Result<RunnerSettings, ApiError> {
        if !self.desktop {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_RUNNER));
        }
        let cap = settings.max_starts_per_day;
        let whole = cap.is_finite() && cap.fract() == 0.0;
        let in_range = whole
            && cap >= f64::from(*STARTS_PER_DAY_RANGE.start())
            && cap <= f64::from(*STARTS_PER_DAY_RANGE.end());
        if !in_range {
            return Err(invalid(
                "maxStartsPerDay",
                format!(
                    "Choose between {} and {} threads a day.",
                    STARTS_PER_DAY_RANGE.start(),
                    STARTS_PER_DAY_RANGE.end()
                ),
            ));
        }
        // Whole and within 1 to 50, so it fits.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let cap = cap as u32;
        let was_on = self.app.settings().runner.enabled;
        self.app
            .change_settings(&mut |held| {
                held.runner.enabled = settings.enabled;
                held.runner.max_starts_per_day = cap;
                held.runner.grade_new_decisions = settings.grade_new_decisions;
                held.runner.group_roadmap = settings.group_roadmap;
                held.runner.draft_meetings = settings.draft_meetings;
                held.runner.answer_whats_left = settings.answer_whats_left;
                held.runner.run_qa = settings.run_qa;
            })
            .map_err(app_error)?;
        if was_on != settings.enabled {
            log::info!(
                "decisions: \"This computer carries out decisions\" was turned {}",
                if settings.enabled { "on" } else { "off" }
            );
        }
        self.wake_runner();
        self.runner_settings()
    }

    fn wake_runner(&self) {
        if let Some(runner) = self.runner() {
            runner.wake();
        }
    }

    // ---- People and devices: the team's service only ----

    pub async fn people(&self) -> Result<PeopleResponse, ApiError> {
        self.hub().await?.people().await.map_err(api)
    }

    pub async fn add_person(&self, request: AddPersonRequest) -> Result<PersonResponse, ApiError> {
        self.hub().await?.add_person(request).await.map_err(api)
    }

    pub async fn remove_person(&self, login: Login) -> Result<Empty, ApiError> {
        self.hub().await?.remove_person(&login).await.map_err(api)
    }

    pub async fn devices(&self, query: ListDevicesQuery) -> Result<DevicesResponse, ApiError> {
        self.hub().await?.devices(query).await.map_err(api)
    }

    pub async fn create_device(
        &self,
        request: CreateDeviceRequest,
    ) -> Result<CreateDeviceResponse, ApiError> {
        self.hub().await?.create_device(request).await.map_err(api)
    }

    pub async fn revoke_device(&self, device: DeviceId) -> Result<Empty, ApiError> {
        self.hub().await?.revoke_device(&device).await.map_err(api)
    }

    // ---- Expectations and teams: the team's service only ----
    //
    // An expectation is between two people, so there is none on this
    // computer alone. Without the service every one of these answers
    // `unavailable` (or `unauthorized` when signed out), as the hub says it.

    pub async fn expectations(
        &self,
        query: ListExpectationsQuery,
    ) -> Result<Page<ExpectationView>, ApiError> {
        self.hub().await?.expectations(query).await.map_err(api)
    }

    pub async fn expectation(&self, id: ExpectationId) -> Result<ExpectationResponse, ApiError> {
        self.hub().await?.expectation(&id).await.map_err(api)
    }

    pub async fn file_expectation(
        &self,
        request: FileExpectationRequest,
    ) -> Result<FileExpectationResponse, ApiError> {
        self.hub()
            .await?
            .file_expectation(request)
            .await
            .map_err(api)
    }

    pub async fn move_expectation(
        &self,
        id: ExpectationId,
        request: MoveExpectationRequest,
    ) -> Result<ExpectationResponse, ApiError> {
        self.hub()
            .await?
            .move_expectation(&id, request)
            .await
            .map_err(api)
    }

    pub async fn trace_expectation(&self, id: ExpectationId) -> Result<Trace, ApiError> {
        self.hub().await?.trace_expectation(&id).await.map_err(api)
    }

    pub async fn teams(&self) -> Result<TeamsResponse, ApiError> {
        self.hub().await?.teams().await.map_err(api)
    }

    pub async fn put_team(
        &self,
        team: TeamName,
        request: PutTeamRequest,
    ) -> Result<TeamResponse, ApiError> {
        self.hub()
            .await?
            .put_team(&team, request)
            .await
            .map_err(api)
    }

    pub async fn remove_team(&self, team: TeamName) -> Result<Empty, ApiError> {
        self.hub().await?.remove_team(&team).await.map_err(api)
    }

    // ---- Questions: the team's service only ----
    //
    // A question is between two people too. Asking, listing, reading and
    // moving one are each one call on the hub. Telling a question's
    // threads the answer is the runner's (`runner/questions.rs`), not a
    // command: nothing here acts in T3 Code.

    pub async fn questions(
        &self,
        query: ListQuestionsQuery,
    ) -> Result<Page<QuestionView>, ApiError> {
        self.hub().await?.questions(query).await.map_err(api)
    }

    pub async fn question(&self, id: QuestionId) -> Result<QuestionResponse, ApiError> {
        self.hub().await?.question(&id).await.map_err(api)
    }

    pub async fn file_question(
        &self,
        request: FileQuestionRequest,
    ) -> Result<FileQuestionResponse, ApiError> {
        self.hub().await?.file_question(request).await.map_err(api)
    }

    pub async fn move_question(
        &self,
        id: QuestionId,
        request: MoveQuestionRequest,
    ) -> Result<QuestionResponse, ApiError> {
        self.hub()
            .await?
            .move_question(&id, request)
            .await
            .map_err(api)
    }

    // ---- The roadmap: the team's service only ----
    //
    // Epics and the categories they are in are the team's shared plan, so
    // there is none on this computer alone. Each of these is one call on
    // the hub. Reporting the epic issues the app sees on GitHub is no
    // command: the area does it itself after a snapshot (`roadmap.rs`).

    pub async fn roadmap(&self, query: ReadRoadmapQuery) -> Result<RoadmapView, ApiError> {
        self.hub().await?.roadmap(query).await.map_err(api)
    }

    pub async fn epic(&self, id: EpicId) -> Result<EpicResponse, ApiError> {
        self.hub().await?.epic(&id).await.map_err(api)
    }

    pub async fn create_epic(
        &self,
        request: CreateEpicRequest,
    ) -> Result<CreateEpicResponse, ApiError> {
        self.hub().await?.create_epic(request).await.map_err(api)
    }

    pub async fn update_epic(
        &self,
        id: EpicId,
        request: UpdateEpicRequest,
    ) -> Result<UpdateEpicResponse, ApiError> {
        self.hub()
            .await?
            .update_epic(&id, request)
            .await
            .map_err(api)
    }

    pub async fn join_epic(
        &self,
        id: EpicId,
        request: JoinEpicRequest,
    ) -> Result<JoinEpicResponse, ApiError> {
        self.hub().await?.join_epic(&id, request).await.map_err(api)
    }

    pub async fn leave_epic(
        &self,
        id: EpicId,
        request: LeaveEpicRequest,
    ) -> Result<EpicResponse, ApiError> {
        self.hub()
            .await?
            .leave_epic(&id, request)
            .await
            .map_err(api)
    }

    pub async fn put_category(
        &self,
        category: CategoryName,
        request: PutCategoryRequest,
    ) -> Result<CategoryResponse, ApiError> {
        self.hub()
            .await?
            .put_category(&category, request)
            .await
            .map_err(api)
    }

    pub async fn remove_category(&self, category: CategoryName) -> Result<Empty, ApiError> {
        self.hub()
            .await?
            .remove_category(&category)
            .await
            .map_err(api)
    }

    // ---- Runs of roadmap jobs ("What's left?"): the team's service only ----

    /// Asks for a run about one epic or one category, for a computer of the
    /// viewer's to run. On a desktop the runner here is told to look for
    /// it at once; on a phone it waits for the person's computer.
    pub async fn ask_roadmap_run(
        &self,
        request: AskRoadmapRunRequest,
    ) -> Result<AskRoadmapRunResponse, ApiError> {
        let asked = self
            .hub()
            .await?
            .ask_roadmap_run(request)
            .await
            .map_err(api)?;
        if let Some(runner) = self.runner().filter(|_| self.desktop) {
            runner.look_for_roadmap_runs();
        }
        Ok(asked)
    }

    pub async fn roadmap_runs(
        &self,
        query: ListRoadmapRunsQuery,
    ) -> Result<RoadmapRunsResponse, ApiError> {
        self.hub().await?.roadmap_runs(query).await.map_err(api)
    }

    pub async fn roadmap_run(&self, id: RoadmapRunId) -> Result<RoadmapRunResponse, ApiError> {
        self.hub().await?.roadmap_run(&id).await.map_err(api)
    }

    pub async fn stop_roadmap_run(&self, id: RoadmapRunId) -> Result<RoadmapRunResponse, ApiError> {
        self.hub().await?.stop_roadmap_run(&id).await.map_err(api)
    }

    /// What QA has shown of the epics of one epic, one category or every
    /// open epic, and the branch a QA run of it would test.
    pub async fn qa_coverage(
        &self,
        query: QaCoverageQuery,
    ) -> Result<QaCoverageResponse, ApiError> {
        self.hub().await?.qa_coverage(query).await.map_err(api)
    }

    // ---- Slack nudges: the team's service only ----

    pub async fn nudge_settings(&self) -> Result<NudgeSettingsView, ApiError> {
        self.hub().await?.nudge_settings().await.map_err(api)
    }

    pub async fn put_nudge_settings(
        &self,
        request: PutNudgeSettingsRequest,
    ) -> Result<NudgeSettingsView, ApiError> {
        self.hub()
            .await?
            .put_nudge_settings(request)
            .await
            .map_err(api)
    }
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    // ---- Meetings ----
    //
    // A meeting's drafts live in the team's service and are the person's
    // alone: reading and settling them is one call on the hub each, and
    // works on a phone too. Bringing a meeting in and drafting it is the
    // runner's, on a desktop only: the meeting text never leaves the
    // computer it was brought in on.

    pub async fn meetings(&self, query: ListMeetingsQuery) -> Result<Page<MeetingView>, ApiError> {
        self.hub().await?.meetings(query).await.map_err(api)
    }

    pub async fn meeting(&self, id: MeetingId) -> Result<MeetingResponse, ApiError> {
        self.hub().await?.meeting(&id).await.map_err(api)
    }

    pub async fn edit_meeting_draft(
        &self,
        meeting: MeetingId,
        draft: MeetingDraftId,
        request: EditMeetingDraftRequest,
    ) -> Result<MeetingResponse, ApiError> {
        self.hub()
            .await?
            .edit_meeting_draft(&meeting, &draft, request)
            .await
            .map_err(api)
    }

    pub async fn confirm_meeting_draft(
        &self,
        meeting: MeetingId,
        draft: MeetingDraftId,
        request: ConfirmMeetingDraftRequest,
    ) -> Result<ConfirmMeetingDraftResponse, ApiError> {
        self.hub()
            .await?
            .confirm_meeting_draft(&meeting, &draft, request)
            .await
            .map_err(api)
    }

    pub async fn discard_meeting_draft(
        &self,
        meeting: MeetingId,
        draft: MeetingDraftId,
        request: DiscardMeetingDraftRequest,
    ) -> Result<MeetingResponse, ApiError> {
        self.hub()
            .await?
            .discard_meeting_draft(&meeting, &draft, request)
            .await
            .map_err(api)
    }

    /// Keeps a pasted meeting on this computer until a thread drafts it.
    /// Desktop only, and only while "This computer carries out decisions"
    /// and "Draft from meetings on this computer" are on.
    pub fn bring_in_meeting(
        &self,
        request: BringInMeetingRequest,
    ) -> Result<MeetingQueueEntry, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_MEETINGS));
        };
        runner.bring_in_meeting(&request)
    }

    /// The meetings on this computer, without their text. Desktop only.
    pub fn meeting_queue(&self) -> Result<MeetingQueue, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_MEETINGS));
        };
        Ok(runner.meeting_queue())
    }

    /// "Draft it": a meeting read from Google Meet may now be drafted.
    /// Desktop only.
    pub fn draft_meeting(&self, id: &str) -> Result<MeetingQueueEntry, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_MEETINGS));
        };
        runner.draft_meeting(id)
    }

    /// Deletes a meeting from this computer now. Desktop only.
    pub fn forget_meeting(&self, id: &str) -> Result<Empty, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_MEETINGS));
        };
        runner.forget_meeting(id)?;
        Ok(Empty {})
    }

    /// What Settings shows of Google Meet. Desktop only. The team's
    /// service is asked for the team's Google client first, when it was
    /// not asked lately, and waited for [`GOOGLE_REFRESH_WAIT`] at most: a
    /// service that is slow to answer never holds Settings up, which then
    /// shows what is already known.
    pub async fn google(&self) -> Result<GoogleMeetStatus, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_GOOGLE));
        };
        // The asking is a task of its own, so that giving up the wait does
        // not give up the asking: it goes on by itself, and what it learns
        // shows the next time Settings is opened.
        let asking = {
            let runner = std::sync::Arc::clone(runner);
            tokio::spawn(async move { runner.refresh_google().await })
        };
        let _ = tokio::time::timeout(GOOGLE_REFRESH_WAIT, asking).await;
        Ok(runner.google_status())
    }

    /// Signs in to Google in the browser. Desktop only.
    pub async fn google_sign_in(&self, open: OpenUrl) -> Result<GoogleMeetStatus, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_GOOGLE));
        };
        runner.google_sign_in(open).await
    }

    /// Signs out of Google. Desktop only.
    pub async fn google_sign_out(&self) -> Result<GoogleMeetStatus, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_GOOGLE));
        };
        runner.google_sign_out().await
    }

    /// Saves which meetings are read from Google. Desktop only.
    pub fn set_google_reading(
        &self,
        settings: GoogleReadingSettings,
    ) -> Result<GoogleMeetStatus, ApiError> {
        let Some(runner) = self.runner().filter(|_| self.desktop) else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_DESKTOP_ONLY_GOOGLE));
        };
        runner.set_google_reading(&settings)
    }
}
