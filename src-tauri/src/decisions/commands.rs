//! The Tauri commands of the Decisions area: one per entry of
//! `TAURI_CONTRACT` in `src/decisions/api.ts`, with exactly its name and
//! its argument names. Each hands its arguments to the method of the same
//! name in `api.rs` or `service.rs` and adds nothing. A failure rejects
//! with core's `ApiError` body.
//!
//! All of them are registered on a desktop and on a phone. The ones the
//! contract calls desktop only (`decisions_move_to_team`,
//! `decisions_ask_follow_up`, `decisions_runner_settings`,
//! `decisions_set_runner_settings`) answer `not_allowed` on a phone: the
//! runner behind them is not part of a phone build at all.

use std::sync::Arc;

use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddLinkResponse, AddOptionRequest, AddPersonRequest,
    ApiError, CommentResponse, ConfirmDraftRequest, ConfirmDraftResponse, ConfirmPlanRequest,
    CreateDeviceRequest, CreateDeviceResponse, DecisionResponse, DecisionView, DeferRequest,
    DevicesResponse, DismissDraftRequest, DraftResponse, EditOptionRequest, Empty,
    FileDecisionRequest, FileDecisionResponse, FindDecisionsQuery, FindDecisionsResponse,
    ListDecisionsQuery, ListDevicesQuery, ListDraftsQuery, LogEntry, MeResponse,
    NotADecisionRequest, Page, PeopleResponse, PersonResponse, PlanResponse, PreviewPlanRequest,
    RecordOutcomeRequest, RecordOutcomeResponse, RegradeRequest, RegradeResponse, ReplaceRequest,
    ResumeRequest, UpdateDecisionRequest, VersionQuery, WithdrawRequest,
};
use decisions_core::ids::{DecisionId, DeviceId, DraftId, LinkId, Login, OptionId};
use decisions_core::inbox::InboxDraft;
use tauri::State;

use super::service::Decisions;
use super::source::RealHubs;
use super::types::{
    DecisionActionsResponse, DecisionsConnection, EventsQuery, FollowUpRequest, GoalsView,
    MoveToTeamRequest, RunnerSettings, RunnerSettingsInput,
};
use crate::commands::AppEngine;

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
    "decisions_confirm_plan",
    "decisions_actions",
    "decisions_defer",
    "decisions_resume",
    "decisions_withdraw",
    "decisions_replace",
    "decisions_not_a_decision",
    "decisions_request_regrade",
    "decisions_ask_follow_up",
    "decisions_comment",
    "decisions_move_to_team",
    "decisions_events",
    "decisions_inbox",
    "decisions_confirm_draft",
    "decisions_dismiss_draft",
    "decisions_goals",
    "decisions_people",
    "decisions_add_person",
    "decisions_remove_person",
    "decisions_devices",
    "decisions_create_device",
    "decisions_revoke_device",
    "decisions_connection",
    "decisions_set_address",
    "decisions_sign_in",
    "decisions_sign_out",
    "decisions_runner_settings",
    "decisions_set_runner_settings",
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
pub async fn decisions_move_to_team(
    area: Area<'_>,
    id: DecisionId,
    request: MoveToTeamRequest,
) -> Result<DecisionResponse, ApiError> {
    area.move_to_team(id, request).await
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
pub async fn decisions_goals(area: Area<'_>) -> Result<GoalsView, ApiError> {
    area.goals().await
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
