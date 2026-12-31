//! The Tauri commands of the Decisions area: one per entry of
//! `TAURI_CONTRACT` in `src/decisions/api.ts`, with exactly its name and
//! its argument names. Each hands its arguments to the method of the same
//! name in `api.rs` or `service.rs` and adds nothing. A failure rejects
//! with core's `ApiError` body.
//!
//! All of them are registered on a desktop and on a phone. The ones the
//! contract calls desktop only (`decisions_preview_move`,
//! `decisions_ask_follow_up`, `decisions_prepare_question`,
//! `decisions_expectation_tasking`, `decisions_task_expectation`,
//! `decisions_group_roadmap_now`, `decisions_runner_settings`,
//! `decisions_set_runner_settings`, `decisions_bring_in_meeting`,
//! `decisions_meeting_queue`, `decisions_forget_meeting`,
//! `decisions_draft_meeting` and the four
//! `decisions_google*` commands) answer `not_allowed` on a phone: a phone
//! keeps no decisions of its own, and the runner behind the others is not
//! part of a phone build at all.

use std::sync::Arc;

use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddLinkResponse, AddOptionRequest, AddPersonRequest,
    ApiError, CancelGradingRequest, ChangeTypeRequest, CommentResponse, ConfirmDraftRequest,
    ConfirmDraftResponse, ConfirmPlanRequest, CreateDeviceRequest, CreateDeviceResponse,
    DecideTogetherRequest, DecideTogetherResponse, DecisionResponse, DecisionView, DeferRequest,
    DevicesResponse, DismissDraftRequest, DraftResponse, EditOptionRequest, Empty,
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
use tauri::State;

use super::service::Decisions;
use super::source::OpenUrl;
use super::source::RealHubs;
use super::types::{
    BringInMeetingRequest, DecisionActionsResponse, DecisionsConnection, EventsQuery,
    ExpectationTaskingResponse, FollowUpRequest, GoogleMeetStatus, GoogleReadingSettings,
    MeetingQueue, MeetingQueueEntry, MoveWarnings, PrepareQuestionRequest, PrepareQuestionResponse,
    RunnerSettings, RunnerSettingsInput, TaskExpectationRequest, TaskExpectationResponse,
};
use crate::commands::AppEngine;
use crate::error::AppError;

/// The Decisions area as the app builds it.
pub type AppDecisions = Decisions<AppEngine, RealHubs>;

type Area<'a> = State<'a, Arc<AppDecisions>>;

/// Every command of the area, as the UI invokes it. A test compares this
/// with the contract table in `src/decisions/api.ts` and with the handler
/// list in `lib.rs`.
pub const COMMANDS: &[&str] = &[
    "decisions_who_am_i",
    "decisions_needs_me",
    "decisions_list",
    "decisions_read",
    "decisions_find",
    "decisions_file",
    "decisions_update",
    "decisions_add_option",
    "decisions_edit_option",
    "decisions_remove_option",
    "decisions_add_link",
    "decisions_remove_link",
    "decisions_preview_plan",
    "decisions_record_outcome",
    "decisions_decide_together",
    "decisions_confirm_plan",
    "decisions_actions",
    "decisions_defer",
    "decisions_resume",
    "decisions_withdraw",
    "decisions_replace",
    "decisions_not_a_decision",
    "decisions_request_regrade",
    "decisions_cancel_grading",
    "decisions_change_type",
    "decisions_preview_move",
    "decisions_ask_follow_up",
    "decisions_comment",
    "decisions_events",
    "decisions_inbox",
    "decisions_confirm_draft",
    "decisions_dismiss_draft",
    "decisions_people",
    "decisions_add_person",
    "decisions_remove_person",
    "decisions_devices",
    "decisions_create_device",
    "decisions_revoke_device",
    "decisions_expectations",
    "decisions_expectation",
    "decisions_file_expectation",
    "decisions_move_expectation",
    "decisions_trace_expectation",
    "decisions_teams",
    "decisions_put_team",
    "decisions_remove_team",
    "decisions_questions",
    "decisions_question",
    "decisions_file_question",
    "decisions_move_question",
    "decisions_prepare_question",
    "decisions_expectation_tasking",
    "decisions_task_expectation",
    "decisions_roadmap",
    "decisions_epic",
    "decisions_create_epic",
    "decisions_update_epic",
    "decisions_join_epic",
    "decisions_leave_epic",
    "decisions_put_category",
    "decisions_remove_category",
    "decisions_group_roadmap_now",
    "decisions_ask_roadmap_run",
    "decisions_roadmap_runs",
    "decisions_roadmap_run",
    "decisions_stop_roadmap_run",
    "decisions_qa_coverage",
    "decisions_nudge_settings",
    "decisions_put_nudge_settings",
    "decisions_connection",
    "decisions_set_address",
    "decisions_sign_in",
    "decisions_sign_out",
    "decisions_runner_settings",
    "decisions_set_runner_settings",
    "decisions_meetings",
    "decisions_meeting",
    "decisions_edit_meeting_draft",
    "decisions_confirm_meeting_draft",
    "decisions_discard_meeting_draft",
    "decisions_bring_in_meeting",
    "decisions_meeting_queue",
    "decisions_forget_meeting",
    "decisions_draft_meeting",
    "decisions_google",
    "decisions_google_sign_in",
    "decisions_google_sign_out",
    "decisions_set_google_reading",
];

#[tauri::command]
pub async fn decisions_who_am_i(area: Area<'_>) -> Result<MeResponse, ApiError> {
    area.who_am_i().await
}

#[tauri::command]
pub async fn decisions_needs_me(area: Area<'_>) -> Result<Vec<DecisionView>, ApiError> {
    area.needs_me().await
}

#[tauri::command]
pub async fn decisions_list(
    area: Area<'_>,
    query: ListDecisionsQuery,
) -> Result<Page<DecisionView>, ApiError> {
    area.list(query).await
}

#[tauri::command]
pub async fn decisions_read(area: Area<'_>, id: DecisionId) -> Result<DecisionResponse, ApiError> {
    area.read(id).await
}

#[tauri::command]
pub async fn decisions_find(
    area: Area<'_>,
    query: FindDecisionsQuery,
) -> Result<FindDecisionsResponse, ApiError> {
    area.find(query).await
}

#[tauri::command]
pub async fn decisions_file(
    area: Area<'_>,
    request: FileDecisionRequest,
) -> Result<FileDecisionResponse, ApiError> {
    area.file(request).await
}

#[tauri::command]
pub async fn decisions_update(
    area: Area<'_>,
    id: DecisionId,
    request: UpdateDecisionRequest,
) -> Result<DecisionResponse, ApiError> {
    area.update(id, request).await
}

#[tauri::command]
pub async fn decisions_add_option(
    area: Area<'_>,
    id: DecisionId,
    request: AddOptionRequest,
) -> Result<DecisionResponse, ApiError> {
    area.add_option(id, request).await
}

#[tauri::command]
pub async fn decisions_edit_option(
    area: Area<'_>,
    id: DecisionId,
    option: OptionId,
    request: EditOptionRequest,
) -> Result<DecisionResponse, ApiError> {
    area.edit_option(id, option, request).await
}

#[tauri::command]
pub async fn decisions_remove_option(
    area: Area<'_>,
    id: DecisionId,
    option: OptionId,
    query: VersionQuery,
) -> Result<DecisionResponse, ApiError> {
    area.remove_option(id, option, query).await
}

#[tauri::command]
pub async fn decisions_add_link(
    area: Area<'_>,
    id: DecisionId,
    request: AddLinkRequest,
) -> Result<AddLinkResponse, ApiError> {
    area.add_link(id, request).await
}

#[tauri::command]
pub async fn decisions_remove_link(
    area: Area<'_>,
    id: DecisionId,
    link: LinkId,
    query: VersionQuery,
) -> Result<DecisionResponse, ApiError> {
    area.remove_link(id, link, query).await
}

#[tauri::command]
pub async fn decisions_preview_plan(
    area: Area<'_>,
    id: DecisionId,
    request: PreviewPlanRequest,
) -> Result<PlanResponse, ApiError> {
    area.preview_plan(id, request).await
}

#[tauri::command]
pub async fn decisions_decide_together(
    area: Area<'_>,
    id: DecisionId,
    request: DecideTogetherRequest,
) -> Result<DecideTogetherResponse, ApiError> {
    area.decide_together(id, request).await
}

#[tauri::command]
pub async fn decisions_record_outcome(
    area: Area<'_>,
    id: DecisionId,
    request: RecordOutcomeRequest,
) -> Result<RecordOutcomeResponse, ApiError> {
    area.record_outcome(id, request).await
}

#[tauri::command]
pub async fn decisions_confirm_plan(
    area: Area<'_>,
    id: DecisionId,
    request: ConfirmPlanRequest,
) -> Result<DecisionActionsResponse, ApiError> {
    area.confirm_plan(id, request).await
}

#[tauri::command]
pub async fn decisions_actions(
    area: Area<'_>,
    id: DecisionId,
) -> Result<DecisionActionsResponse, ApiError> {
    area.actions(id).await
}

#[tauri::command]
pub async fn decisions_defer(
    area: Area<'_>,
    id: DecisionId,
    request: DeferRequest,
) -> Result<DecisionResponse, ApiError> {
    area.defer(id, request).await
}

#[tauri::command]
pub async fn decisions_resume(
    area: Area<'_>,
    id: DecisionId,
    request: ResumeRequest,
) -> Result<DecisionResponse, ApiError> {
    area.resume(id, request).await
}

#[tauri::command]
pub async fn decisions_withdraw(
    area: Area<'_>,
    id: DecisionId,
    request: WithdrawRequest,
) -> Result<DecisionResponse, ApiError> {
    area.withdraw(id, request).await
}

#[tauri::command]
pub async fn decisions_replace(
    area: Area<'_>,
    id: DecisionId,
    request: ReplaceRequest,
) -> Result<DecisionResponse, ApiError> {
    area.replace(id, request).await
}

#[tauri::command]
pub async fn decisions_not_a_decision(
    area: Area<'_>,
    id: DecisionId,
    request: NotADecisionRequest,
) -> Result<DecisionResponse, ApiError> {
    area.not_a_decision(id, request).await
}

#[tauri::command]
pub async fn decisions_request_regrade(
    area: Area<'_>,
    id: DecisionId,
    request: RegradeRequest,
) -> Result<RegradeResponse, ApiError> {
    area.request_regrade(id, request).await
}

#[tauri::command]
pub async fn decisions_cancel_grading(
    area: Area<'_>,
    id: DecisionId,
    request: CancelGradingRequest,
) -> Result<DecisionResponse, ApiError> {
    area.cancel_grading(id, request).await
}

#[tauri::command]
pub async fn decisions_change_type(
    area: Area<'_>,
    id: DecisionId,
    request: ChangeTypeRequest,
) -> Result<DecisionResponse, ApiError> {
    area.change_type(id, request).await
}

#[tauri::command]
pub async fn decisions_preview_move(
    area: Area<'_>,
    id: DecisionId,
    to: Visibility,
) -> Result<MoveWarnings, ApiError> {
    area.preview_move(id, to).await
}

#[tauri::command]
pub async fn decisions_ask_follow_up(
    area: Area<'_>,
    id: DecisionId,
    request: FollowUpRequest,
) -> Result<(), ApiError> {
    area.ask_follow_up(id, request).await
}

#[tauri::command]
pub async fn decisions_comment(
    area: Area<'_>,
    id: DecisionId,
    request: AddCommentRequest,
) -> Result<CommentResponse, ApiError> {
    area.comment(id, request).await
}

#[tauri::command]
pub async fn decisions_events(
    area: Area<'_>,
    query: EventsQuery,
) -> Result<Page<LogEntry>, ApiError> {
    area.events(query).await
}

#[tauri::command]
pub async fn decisions_inbox(
    area: Area<'_>,
    query: ListDraftsQuery,
) -> Result<Page<InboxDraft>, ApiError> {
    area.inbox(query).await
}

#[tauri::command]
pub async fn decisions_confirm_draft(
    area: Area<'_>,
    draft: DraftId,
    request: ConfirmDraftRequest,
) -> Result<ConfirmDraftResponse, ApiError> {
    area.confirm_draft(draft, request).await
}

#[tauri::command]
pub async fn decisions_dismiss_draft(
    area: Area<'_>,
    draft: DraftId,
    request: DismissDraftRequest,
) -> Result<DraftResponse, ApiError> {
    area.dismiss_draft(draft, request).await
}

#[tauri::command]
pub async fn decisions_people(area: Area<'_>) -> Result<PeopleResponse, ApiError> {
    area.people().await
}

#[tauri::command]
pub async fn decisions_add_person(
    area: Area<'_>,
    request: AddPersonRequest,
) -> Result<PersonResponse, ApiError> {
    area.add_person(request).await
}

#[tauri::command]
pub async fn decisions_remove_person(area: Area<'_>, login: Login) -> Result<Empty, ApiError> {
    area.remove_person(login).await
}

#[tauri::command]
pub async fn decisions_devices(
    area: Area<'_>,
    query: ListDevicesQuery,
) -> Result<DevicesResponse, ApiError> {
    area.devices(query).await
}

#[tauri::command]
pub async fn decisions_create_device(
    area: Area<'_>,
    request: CreateDeviceRequest,
) -> Result<CreateDeviceResponse, ApiError> {
    area.create_device(request).await
}

#[tauri::command]
pub async fn decisions_revoke_device(area: Area<'_>, device: DeviceId) -> Result<Empty, ApiError> {
    area.revoke_device(device).await
}

#[tauri::command]
pub async fn decisions_expectations(
    area: Area<'_>,
    query: ListExpectationsQuery,
) -> Result<Page<ExpectationView>, ApiError> {
    area.expectations(query).await
}

#[tauri::command]
pub async fn decisions_expectation(
    area: Area<'_>,
    id: ExpectationId,
) -> Result<ExpectationResponse, ApiError> {
    area.expectation(id).await
}

#[tauri::command]
pub async fn decisions_file_expectation(
    area: Area<'_>,
    request: FileExpectationRequest,
) -> Result<FileExpectationResponse, ApiError> {
    area.file_expectation(request).await
}

#[tauri::command]
pub async fn decisions_move_expectation(
    area: Area<'_>,
    id: ExpectationId,
    request: MoveExpectationRequest,
) -> Result<ExpectationResponse, ApiError> {
    area.move_expectation(id, request).await
}

#[tauri::command]
pub async fn decisions_trace_expectation(
    area: Area<'_>,
    id: ExpectationId,
) -> Result<Trace, ApiError> {
    area.trace_expectation(id).await
}

#[tauri::command]
pub async fn decisions_teams(area: Area<'_>) -> Result<TeamsResponse, ApiError> {
    area.teams().await
}

#[tauri::command]
pub async fn decisions_put_team(
    area: Area<'_>,
    team: TeamName,
    request: PutTeamRequest,
) -> Result<TeamResponse, ApiError> {
    area.put_team(team, request).await
}

#[tauri::command]
pub async fn decisions_remove_team(area: Area<'_>, team: TeamName) -> Result<Empty, ApiError> {
    area.remove_team(team).await
}

#[tauri::command]
pub async fn decisions_questions(
    area: Area<'_>,
    query: ListQuestionsQuery,
) -> Result<Page<QuestionView>, ApiError> {
    area.questions(query).await
}

#[tauri::command]
pub async fn decisions_question(
    area: Area<'_>,
    id: QuestionId,
) -> Result<QuestionResponse, ApiError> {
    area.question(id).await
}

#[tauri::command]
pub async fn decisions_file_question(
    area: Area<'_>,
    request: FileQuestionRequest,
) -> Result<FileQuestionResponse, ApiError> {
    area.file_question(request).await
}

#[tauri::command]
pub async fn decisions_move_question(
    area: Area<'_>,
    id: QuestionId,
    request: MoveQuestionRequest,
) -> Result<QuestionResponse, ApiError> {
    area.move_question(id, request).await
}

#[tauri::command]
pub async fn decisions_prepare_question(
    area: Area<'_>,
    request: PrepareQuestionRequest,
) -> Result<PrepareQuestionResponse, ApiError> {
    area.prepare_question(request).await
}

#[tauri::command]
pub async fn decisions_expectation_tasking(
    area: Area<'_>,
    id: ExpectationId,
) -> Result<ExpectationTaskingResponse, ApiError> {
    area.expectation_tasking(id).await
}

#[tauri::command]
pub async fn decisions_task_expectation(
    area: Area<'_>,
    request: TaskExpectationRequest,
) -> Result<TaskExpectationResponse, ApiError> {
    area.task_expectation(request).await
}

#[tauri::command]
pub async fn decisions_roadmap(
    area: Area<'_>,
    query: ReadRoadmapQuery,
) -> Result<RoadmapView, ApiError> {
    area.roadmap(query).await
}

#[tauri::command]
pub async fn decisions_epic(area: Area<'_>, id: EpicId) -> Result<EpicResponse, ApiError> {
    area.epic(id).await
}

#[tauri::command]
pub async fn decisions_create_epic(
    area: Area<'_>,
    request: CreateEpicRequest,
) -> Result<CreateEpicResponse, ApiError> {
    area.create_epic(request).await
}

#[tauri::command]
pub async fn decisions_update_epic(
    area: Area<'_>,
    id: EpicId,
    request: UpdateEpicRequest,
) -> Result<UpdateEpicResponse, ApiError> {
    area.update_epic(id, request).await
}

#[tauri::command]
pub async fn decisions_join_epic(
    area: Area<'_>,
    id: EpicId,
    request: JoinEpicRequest,
) -> Result<JoinEpicResponse, ApiError> {
    area.join_epic(id, request).await
}

#[tauri::command]
pub async fn decisions_leave_epic(
    area: Area<'_>,
    id: EpicId,
    request: LeaveEpicRequest,
) -> Result<EpicResponse, ApiError> {
    area.leave_epic(id, request).await
}

#[tauri::command]
pub async fn decisions_put_category(
    area: Area<'_>,
    category: CategoryName,
    request: PutCategoryRequest,
) -> Result<CategoryResponse, ApiError> {
    area.put_category(category, request).await
}

#[tauri::command]
pub async fn decisions_remove_category(
    area: Area<'_>,
    category: CategoryName,
) -> Result<Empty, ApiError> {
    area.remove_category(category).await
}

#[tauri::command]
pub async fn decisions_group_roadmap_now(area: Area<'_>) -> Result<Empty, ApiError> {
    area.group_roadmap_now().await
}

#[tauri::command]
pub async fn decisions_ask_roadmap_run(
    area: Area<'_>,
    request: AskRoadmapRunRequest,
) -> Result<AskRoadmapRunResponse, ApiError> {
    area.ask_roadmap_run(request).await
}

#[tauri::command]
pub async fn decisions_roadmap_runs(
    area: Area<'_>,
    query: ListRoadmapRunsQuery,
) -> Result<RoadmapRunsResponse, ApiError> {
    area.roadmap_runs(query).await
}

#[tauri::command]
pub async fn decisions_roadmap_run(
    area: Area<'_>,
    id: RoadmapRunId,
) -> Result<RoadmapRunResponse, ApiError> {
    area.roadmap_run(id).await
}

#[tauri::command]
pub async fn decisions_qa_coverage(
    area: Area<'_>,
    query: QaCoverageQuery,
) -> Result<QaCoverageResponse, ApiError> {
    area.qa_coverage(query).await
}

#[tauri::command]
pub async fn decisions_stop_roadmap_run(
    area: Area<'_>,
    id: RoadmapRunId,
) -> Result<RoadmapRunResponse, ApiError> {
    area.stop_roadmap_run(id).await
}

#[tauri::command]
pub async fn decisions_nudge_settings(area: Area<'_>) -> Result<NudgeSettingsView, ApiError> {
    area.nudge_settings().await
}

#[tauri::command]
pub async fn decisions_put_nudge_settings(
    area: Area<'_>,
    request: PutNudgeSettingsRequest,
) -> Result<NudgeSettingsView, ApiError> {
    area.put_nudge_settings(request).await
}

#[tauri::command]
pub async fn decisions_connection(area: Area<'_>) -> Result<DecisionsConnection, ApiError> {
    Ok(area.connection().await)
}

#[tauri::command]
pub async fn decisions_set_address(
    area: Area<'_>,
    address: Option<String>,
) -> Result<DecisionsConnection, ApiError> {
    area.set_address(address).await
}

#[tauri::command]
pub async fn decisions_sign_in(
    area: Area<'_>,
    token: String,
) -> Result<DecisionsConnection, ApiError> {
    area.sign_in(token).await
}

#[tauri::command]
pub async fn decisions_sign_out(area: Area<'_>) -> Result<DecisionsConnection, ApiError> {
    area.sign_out().await
}

#[tauri::command]
pub fn decisions_runner_settings(area: Area<'_>) -> Result<RunnerSettings, ApiError> {
    area.runner_settings()
}

#[tauri::command]
pub fn decisions_set_runner_settings(
    area: Area<'_>,
    settings: RunnerSettingsInput,
) -> Result<RunnerSettings, ApiError> {
    area.set_runner_settings(settings)
}

#[tauri::command]
pub async fn decisions_meetings(
    area: Area<'_>,
    query: ListMeetingsQuery,
) -> Result<Page<MeetingView>, ApiError> {
    area.meetings(query).await
}

#[tauri::command]
pub async fn decisions_meeting(area: Area<'_>, id: MeetingId) -> Result<MeetingResponse, ApiError> {
    area.meeting(id).await
}

#[tauri::command]
pub async fn decisions_edit_meeting_draft(
    area: Area<'_>,
    meeting: MeetingId,
    draft: MeetingDraftId,
    request: EditMeetingDraftRequest,
) -> Result<MeetingResponse, ApiError> {
    area.edit_meeting_draft(meeting, draft, request).await
}

#[tauri::command]
pub async fn decisions_confirm_meeting_draft(
    area: Area<'_>,
    meeting: MeetingId,
    draft: MeetingDraftId,
    request: ConfirmMeetingDraftRequest,
) -> Result<ConfirmMeetingDraftResponse, ApiError> {
    area.confirm_meeting_draft(meeting, draft, request).await
}

#[tauri::command]
pub async fn decisions_discard_meeting_draft(
    area: Area<'_>,
    meeting: MeetingId,
    draft: MeetingDraftId,
    request: DiscardMeetingDraftRequest,
) -> Result<MeetingResponse, ApiError> {
    area.discard_meeting_draft(meeting, draft, request).await
}

#[tauri::command]
pub fn decisions_bring_in_meeting(
    area: Area<'_>,
    request: BringInMeetingRequest,
) -> Result<MeetingQueueEntry, ApiError> {
    area.bring_in_meeting(request)
}

#[tauri::command]
pub fn decisions_meeting_queue(area: Area<'_>) -> Result<MeetingQueue, ApiError> {
    area.meeting_queue()
}

#[tauri::command]
pub fn decisions_draft_meeting(area: Area<'_>, id: String) -> Result<MeetingQueueEntry, ApiError> {
    area.draft_meeting(&id)
}

#[tauri::command]
pub fn decisions_forget_meeting(area: Area<'_>, id: String) -> Result<Empty, ApiError> {
    area.forget_meeting(&id)
}

#[tauri::command]
pub async fn decisions_google(area: Area<'_>) -> Result<GoogleMeetStatus, ApiError> {
    area.google().await
}

/// Opens Google's consent page in the browser and waits for the person.
#[tauri::command]
pub async fn decisions_google_sign_in(
    app: tauri::AppHandle,
    area: Area<'_>,
) -> Result<GoogleMeetStatus, ApiError> {
    use tauri_plugin_opener::OpenerExt;
    let open: OpenUrl = Box::new(move |link: &str| {
        app.opener()
            .open_url(link, None::<&str>)
            .map_err(|e| AppError::Other(format!("Could not open your browser: {e}")))
    });
    area.google_sign_in(open).await
}

#[tauri::command]
pub async fn decisions_google_sign_out(area: Area<'_>) -> Result<GoogleMeetStatus, ApiError> {
    area.google_sign_out().await
}

#[tauri::command]
pub fn decisions_set_google_reading(
    area: Area<'_>,
    settings: GoogleReadingSettings,
) -> Result<GoogleMeetStatus, ApiError> {
    area.set_google_reading(settings)
}
