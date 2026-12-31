// The one place the Decisions area talks to a backend. Components and the
// decisions store use a `DecisionsApi`; nothing else under `src/decisions/`
// imports `@tauri-apps/*` or calls `fetch`.
//
// Three implementations, chosen at start-up:
// - Tauri (the app): each method is one `invoke` of a `decisions_*`
//   command, plus the event `decisions-changed`. The table below is the
//   contract the Rust side implements, and its single source of truth.
// - HTTP (the web page the decisions service serves): `fetch` against core's
//   routes under `/api/v1` on the same origin with the session cookie, and
//   an `EventSource` on the change stream.
// - Mock (`npm run dev` and tests): `mock/mockApi.ts`.

import type {
  ActionView,
  AddLinkRequest,
  AddLinkResponse,
  AddOptionRequest,
  AddPersonRequest,
  ApiError,
  ChangeEvent,
  AddCommentRequest,
  CommentResponse,
  ConfirmDraftRequest,
  ConfirmDraftResponse,
  ConfirmPlanRequest,
  Category,
  CategoryName,
  CategoryResponse,
  CreateEpicRequest,
  CreateEpicResponse,
  EpicId,
  EpicResponse,
  EpicView,
  JoinEpicRequest,
  JoinEpicResponse,
  LeaveEpicRequest,
  PutCategoryRequest,
  ReadRoadmapQuery,
  RoadmapView,
  AskRoadmapRunRequest,
  AskRoadmapRunResponse,
  ListRoadmapRunsQuery,
  RoadmapRunId,
  RoadmapRunResponse,
  RoadmapRunView,
  RoadmapRunsResponse,
  ScopeRuns,
  QaCoverageQuery,
  QaCoverageResponse,
  UpdateEpicRequest,
  UpdateEpicResponse,
  NudgeSettingsView,
  PutNudgeSettingsRequest,
  CreateDeviceRequest,
  CreateDeviceResponse,
  DecisionActionsResponse,
  DecisionId,
  DecisionResponse,
  DecideTogetherRequest,
  DecideTogetherResponse,
  DecisionView,
  DecisionsChange,
  DecisionsConnection,
  DeferRequest,
  Device,
  DeviceId,
  DevicesResponse,
  ListDevicesQuery,
  DismissDraftRequest,
  DraftId,
  DraftResponse,
  EditOptionRequest,
  Empty,
  ErrorCode,
  Event,
  ExpectationId,
  ExpectationResponse,
  ExpectationView,
  FileDecisionRequest,
  FileDecisionResponse,
  FileExpectationRequest,
  FileExpectationResponse,
  FileQuestionRequest,
  FileQuestionResponse,
  FindDecisionsQuery,
  FindDecisionsResponse,
  FollowUpRequest,
  InboxDraft,
  LinkId,
  ListDecisionsQuery,
  MoveWarnings,
  Visibility,
  ListDraftsQuery,
  ListEventsQuery,
  ListExpectationsQuery,
  ListQuestionsQuery,
  ListMeetingsQuery,
  LogEntry,
  Login,
  BringInMeetingRequest,
  ConfirmMeetingDraftRequest,
  ConfirmMeetingDraftResponse,
  DiscardMeetingDraftRequest,
  EditMeetingDraftRequest,
  GoogleMeetStatus,
  GoogleReadingSettings,
  MeetingDraftId,
  MeetingId,
  MeetingQueue,
  MeetingQueueEntry,
  MeetingResponse,
  MeetingView,
  MeResponse,
  MoveExpectationRequest,
  MoveQuestionRequest,
  NotADecisionRequest,
  OptionId,
  Page,
  PeopleResponse,
  Person,
  PersonResponse,
  PlanResponse,
  PrepareQuestionRequest,
  PrepareQuestionResponse,
  ExpectationTasking,
  TaskExpectationRequest,
  TaskExpectationResponse,
  PreviewPlanRequest,
  Problem,
  PutTeamRequest,
  QuestionId,
  QuestionResponse,
  QuestionView,
  RecordOutcomeRequest,
  RecordOutcomeResponse,
  CancelGradingRequest,
  ChangeTypeRequest,
  RegradeRequest,
  RegradeResponse,
  ReplaceRequest,
  ResumeRequest,
  RunnerSettings,
  Team,
  TeamName,
  TeamResponse,
  TeamsResponse,
  Trace,
  UpdateDecisionRequest,
  VersionQuery,
  WithdrawRequest,
  ActionsResponse,
} from "./types";

export type Unsubscribe = () => void;

// ===========================================================================
// The Tauri command contract. The Rust side implements exactly this.
//
// Arguments: every command takes ONE object whose keys are the command's
// parameters, as Tauri 2 passes them (camelCase in JS, snake_case in Rust).
// A body from core travels whole under `request` (a GET-style query under
// `query`), so a Rust command can hand it to the store unchanged:
//   invoke("decisions_update", { id, request })
//   #[tauri::command] fn decisions_update(id: DecisionId, request: UpdateDecisionRequest)
//     -> Result<DecisionResponse, ApiError>
// Results are the JSON core's types write. Errors reject with core's
// `ApiError` body (`code`, `message`, `problems`, `currentVersion`,
// `retryAfterSeconds`); a plain string is read as code `unavailable`.
//
// Local decisions (`L-` ids, visibility `local`) come through the
// same commands: the backend merges the local store into every list and
// routes calls on an `L-` id to it. They never reach the service.
//
// `definedBy: "ui"` marks a command, or a result shape, that core has no
// endpoint or type for yet; its shape is defined in `types.ts`.
// ===========================================================================

export interface TauriContract {
  decisions_who_am_i: { args: Empty; result: MeResponse };
  decisions_needs_me: { args: Empty; result: DecisionView[] };
  decisions_list: { args: { query: ListDecisionsQuery }; result: Page<DecisionView> };
  decisions_read: { args: { id: DecisionId }; result: DecisionResponse };
  decisions_find: { args: { query: FindDecisionsQuery }; result: FindDecisionsResponse };
  decisions_file: { args: { request: FileDecisionRequest }; result: FileDecisionResponse };
  decisions_update: { args: { id: DecisionId; request: UpdateDecisionRequest }; result: DecisionResponse };
  decisions_add_option: { args: { id: DecisionId; request: AddOptionRequest }; result: DecisionResponse };
  decisions_edit_option: {
    args: { id: DecisionId; option: OptionId; request: EditOptionRequest };
    result: DecisionResponse;
  };
  decisions_remove_option: { args: { id: DecisionId; option: OptionId; query: VersionQuery }; result: DecisionResponse };
  decisions_add_link: { args: { id: DecisionId; request: AddLinkRequest }; result: AddLinkResponse };
  decisions_remove_link: { args: { id: DecisionId; link: LinkId; query: VersionQuery }; result: DecisionResponse };
  decisions_preview_plan: { args: { id: DecisionId; request: PreviewPlanRequest }; result: PlanResponse };
  decisions_record_outcome: { args: { id: DecisionId; request: RecordOutcomeRequest }; result: RecordOutcomeResponse };
  decisions_decide_together: { args: { id: DecisionId; request: DecideTogetherRequest }; result: DecideTogetherResponse };
  decisions_confirm_plan: { args: { id: DecisionId; request: ConfirmPlanRequest }; result: DecisionActionsResponse };
  decisions_actions: { args: { id: DecisionId }; result: DecisionActionsResponse };
  decisions_defer: { args: { id: DecisionId; request: DeferRequest }; result: DecisionResponse };
  decisions_resume: { args: { id: DecisionId; request: ResumeRequest }; result: DecisionResponse };
  decisions_withdraw: { args: { id: DecisionId; request: WithdrawRequest }; result: DecisionResponse };
  decisions_replace: { args: { id: DecisionId; request: ReplaceRequest }; result: DecisionResponse };
  decisions_not_a_decision: { args: { id: DecisionId; request: NotADecisionRequest }; result: DecisionResponse };
  decisions_request_regrade: { args: { id: DecisionId; request: RegradeRequest }; result: RegradeResponse };
  decisions_cancel_grading: { args: { id: DecisionId; request: CancelGradingRequest }; result: DecisionResponse };
  decisions_change_type: { args: { id: DecisionId; request: ChangeTypeRequest }; result: DecisionResponse };
  decisions_preview_move: { args: { id: DecisionId; to: Visibility }; result: MoveWarnings };
  decisions_ask_follow_up: { args: { id: DecisionId; request: FollowUpRequest }; result: null };
  decisions_comment: { args: { id: DecisionId; request: AddCommentRequest }; result: CommentResponse };
  decisions_events: { args: { query: ListEventsQuery }; result: Page<LogEntry> };
  decisions_inbox: { args: { query: ListDraftsQuery }; result: Page<InboxDraft> };
  decisions_confirm_draft: { args: { draft: DraftId; request: ConfirmDraftRequest }; result: ConfirmDraftResponse };
  decisions_dismiss_draft: { args: { draft: DraftId; request: DismissDraftRequest }; result: DraftResponse };
  decisions_people: { args: Empty; result: PeopleResponse };
  decisions_add_person: { args: { request: AddPersonRequest }; result: PersonResponse };
  decisions_remove_person: { args: { login: Login }; result: Empty };
  decisions_devices: { args: { query: ListDevicesQuery }; result: DevicesResponse };
  decisions_create_device: { args: { request: CreateDeviceRequest }; result: CreateDeviceResponse };
  decisions_revoke_device: { args: { device: DeviceId }; result: Empty };
  decisions_expectations: { args: { query: ListExpectationsQuery }; result: Page<ExpectationView> };
  decisions_expectation: { args: { id: ExpectationId }; result: ExpectationResponse };
  decisions_file_expectation: { args: { request: FileExpectationRequest }; result: FileExpectationResponse };
  decisions_move_expectation: { args: { id: ExpectationId; request: MoveExpectationRequest }; result: ExpectationResponse };
  decisions_trace_expectation: { args: { id: ExpectationId }; result: Trace };
  decisions_teams: { args: Empty; result: TeamsResponse };
  decisions_put_team: { args: { team: TeamName; request: PutTeamRequest }; result: TeamResponse };
  decisions_remove_team: { args: { team: TeamName }; result: Empty };
  decisions_questions: { args: { query: ListQuestionsQuery }; result: Page<QuestionView> };
  decisions_question: { args: { id: QuestionId }; result: QuestionResponse };
  decisions_file_question: { args: { request: FileQuestionRequest }; result: FileQuestionResponse };
  decisions_move_question: { args: { id: QuestionId; request: MoveQuestionRequest }; result: QuestionResponse };
  decisions_prepare_question: { args: { request: PrepareQuestionRequest }; result: PrepareQuestionResponse };
  decisions_expectation_tasking: { args: { id: ExpectationId }; result: ExpectationTasking };
  decisions_task_expectation: { args: { request: TaskExpectationRequest }; result: TaskExpectationResponse };
  decisions_roadmap: { args: { query: ReadRoadmapQuery }; result: RoadmapView };
  decisions_epic: { args: { id: EpicId }; result: EpicResponse };
  decisions_create_epic: { args: { request: CreateEpicRequest }; result: CreateEpicResponse };
  decisions_update_epic: { args: { id: EpicId; request: UpdateEpicRequest }; result: UpdateEpicResponse };
  decisions_join_epic: { args: { id: EpicId; request: JoinEpicRequest }; result: JoinEpicResponse };
  decisions_leave_epic: { args: { id: EpicId; request: LeaveEpicRequest }; result: EpicResponse };
  decisions_put_category: { args: { category: CategoryName; request: PutCategoryRequest }; result: CategoryResponse };
  decisions_remove_category: { args: { category: CategoryName }; result: Empty };
  decisions_group_roadmap_now: { args: Empty; result: Empty };
  decisions_ask_roadmap_run: { args: { request: AskRoadmapRunRequest }; result: AskRoadmapRunResponse };
  decisions_roadmap_runs: { args: { query: ListRoadmapRunsQuery }; result: RoadmapRunsResponse };
  decisions_roadmap_run: { args: { id: RoadmapRunId }; result: RoadmapRunResponse };
  decisions_stop_roadmap_run: { args: { id: RoadmapRunId }; result: RoadmapRunResponse };
  decisions_qa_coverage: { args: { query: QaCoverageQuery }; result: QaCoverageResponse };
  decisions_nudge_settings: { args: Empty; result: NudgeSettingsView };
  decisions_put_nudge_settings: { args: { request: PutNudgeSettingsRequest }; result: NudgeSettingsView };
  decisions_meetings: { args: { query: ListMeetingsQuery }; result: Page<MeetingView> };
  decisions_meeting: { args: { id: MeetingId }; result: MeetingResponse };
  decisions_edit_meeting_draft: {
    args: { meeting: MeetingId; draft: MeetingDraftId; request: EditMeetingDraftRequest };
    result: MeetingResponse;
  };
  decisions_confirm_meeting_draft: {
    args: { meeting: MeetingId; draft: MeetingDraftId; request: ConfirmMeetingDraftRequest };
    result: ConfirmMeetingDraftResponse;
  };
  decisions_discard_meeting_draft: {
    args: { meeting: MeetingId; draft: MeetingDraftId; request: DiscardMeetingDraftRequest };
    result: MeetingResponse;
  };
  decisions_bring_in_meeting: { args: { request: BringInMeetingRequest }; result: MeetingQueueEntry };
  decisions_meeting_queue: { args: Empty; result: MeetingQueue };
  decisions_forget_meeting: { args: { id: string }; result: Empty };
  decisions_draft_meeting: { args: { id: string }; result: MeetingQueueEntry };
  decisions_google: { args: Empty; result: GoogleMeetStatus };
  decisions_google_sign_in: { args: Empty; result: GoogleMeetStatus };
  decisions_google_sign_out: { args: Empty; result: GoogleMeetStatus };
  decisions_set_google_reading: { args: { settings: GoogleReadingSettings }; result: GoogleMeetStatus };
  decisions_connection: { args: Empty; result: DecisionsConnection };
  decisions_set_address: { args: { address: string | null }; result: DecisionsConnection };
  decisions_sign_in: { args: { token: string }; result: DecisionsConnection };
  decisions_sign_out: { args: Empty; result: DecisionsConnection };
  decisions_runner_settings: { args: Empty; result: RunnerSettings };
  decisions_set_runner_settings: { args: { settings: RunnerSettings }; result: RunnerSettings };
}

export type TauriCommand = keyof TauriContract;

export interface CommandDoc {
  /** The `DecisionsApi` method that calls it. */
  method: keyof DecisionsApi;
  /** When the UI calls it, and what the backend must do beyond core's endpoint. */
  when: string;
  /** The error codes the UI handles for it. Any other code shows its message. */
  errors: readonly ErrorCode[];
  /** `core`: args and result are core's types for one of its endpoints. `ui`: defined by the UI. */
  definedBy: "core" | "ui";
}

const READ: readonly ErrorCode[] = ["not_found", "unauthorized", "unavailable"];
const LIST: readonly ErrorCode[] = ["invalid_input", "unauthorized", "unavailable"];
const EDIT: readonly ErrorCode[] = [
  "not_found",
  "version_conflict",
  "not_allowed",
  "invalid_input",
  "invalid_transition",
  "unauthorized",
  "unavailable",
];
const DECIDER: readonly ErrorCode[] = [...EDIT, "not_the_decider"];
const SERVICE: readonly ErrorCode[] = ["not_allowed", "invalid_input", "unauthorized", "unavailable", "rate_limited"];
const LOCAL: readonly ErrorCode[] = ["invalid_input", "unavailable"];
/** Expectations, teams, questions and the roadmap are in the team's service only: without it, `unavailable`, or `unauthorized` when signed out. */
const TEAM_READ: readonly ErrorCode[] = ["not_found", "not_allowed", "unauthorized", "unavailable"];
const TEAM_WRITE: readonly ErrorCode[] = [...TEAM_READ, "invalid_input", "rate_limited"];

export const TAURI_CONTRACT: { readonly [K in TauriCommand]: CommandDoc } = {
  decisions_who_am_i: {
    method: "whoAmI",
    when: "At start-up and after the connection changes. Core's `whoAmI`. With no service connected, answers with the app user's GitHub login, admin false, device null, so the local store still works.",
    errors: ["unauthorized", "unavailable"],
    definedBy: "core",
  },
  decisions_needs_me: {
    method: "needsMe",
    when: "Needs me, the sidebar count and the palette. The viewer's decisions in status needsYou, team and local together, in core's Needs me order (`Register::needs_me` over both stores).",
    errors: ["unauthorized", "unavailable"],
    definedBy: "ui",
  },
  decisions_list: {
    method: "list",
    when: "Needs me's Grading and Deferred sections and the pull request tags (status `draft,grading,needsYou,deferred`, importance order). Core's `listDecisions`, local decisions merged in.",
    errors: LIST,
    definedBy: "core",
  },
  decisions_read: {
    method: "read",
    when: "Opening a decision, and again after any change event for it. Core's `readDecision`; an `L-` id reads the local store.",
    errors: READ,
    definedBy: "core",
  },
  decisions_find: {
    method: "find",
    when: "The new-decision form, before filing, to show similar questions. Core's `findDecisions`, local decisions included.",
    errors: LIST,
    definedBy: "core",
  },
  decisions_file: {
    method: "file",
    when: "New decision. Core's `fileDecision`. Visibility `local` files into the local store (an `L-` id) and never reaches the service.",
    errors: [...SERVICE, "invalid_input"],
    definedBy: "core",
  },
  decisions_update: {
    method: "update",
    when: "Hand to a teammate (`decider`), and the importance override after filing (`level`). Core's `updateDecision`.",
    errors: DECIDER,
    definedBy: "core",
  },
  decisions_add_option: { method: "addOption", when: "Add an option. Core's `addOption`.", errors: EDIT, definedBy: "core" },
  decisions_edit_option: { method: "editOption", when: "Edit an option. Core's `editOption`.", errors: EDIT, definedBy: "core" },
  decisions_remove_option: {
    method: "removeOption",
    when: "Remove an option. Core's `removeOption`.",
    errors: EDIT,
    definedBy: "core",
  },
  decisions_add_link: { method: "addLink", when: "Add a link. Core's `addLink`.", errors: EDIT, definedBy: "core" },
  decisions_remove_link: { method: "removeLink", when: "Remove a link. Core's `removeLink`.", errors: EDIT, definedBy: "core" },
  decisions_preview_plan: {
    method: "previewPlan",
    when: "The deciding sheet, each time the answer changes, before anything is recorded. Core's `previewPlan`.",
    errors: [...READ, "invalid_input"],
    definedBy: "core",
  },
  decisions_record_outcome: {
    method: "recordOutcome",
    when: "\"Record this answer\" in the deciding sheet. Core's `recordOutcome`. Nothing runs yet: the actions await confirmation. With `trustedGrading`, the answer must be the grader's pick, and the outcome says the decider went with the grading.",
    errors: DECIDER,
    definedBy: "core",
  },
  decisions_decide_together: {
    method: "decideTogether",
    when: "The section \"Deciding together\" of a decision's page, and \"Involve colleague\": involve or take out a colleague, choose, ask for an override, answer one, make the final decision. Core's `decideTogether`. The team's service only. Only the final decision plans actions, and they await confirmation.",
    errors: DECIDER,
    definedBy: "core",
  },
  decisions_confirm_plan: {
    method: "confirmPlan",
    when: "\"Run these now\", \"Run the planned actions\", and Retry on a failed action. Core's `confirmPlan`, plus: actions that failed go back to planned (the retry). Answers with every action of the decision as `ActionView`s.",
    errors: DECIDER,
    definedBy: "ui",
  },
  decisions_actions: {
    method: "actions",
    when: "The decision page of an answered decision, and after its `actionsChanged` events. Core's `listDecisionActions`, each with `queuedReason` set while a start waits for a free pull request slot.",
    errors: READ,
    definedBy: "ui",
  },
  decisions_defer: { method: "defer", when: "Defer, until a date or a named event. Core's `defer`.", errors: DECIDER, definedBy: "core" },
  decisions_resume: { method: "resume", when: "Bring back a deferred decision. Core's `resume`.", errors: DECIDER, definedBy: "core" },
  decisions_withdraw: { method: "withdraw", when: "Withdraw. Core's `withdraw`.", errors: EDIT, definedBy: "core" },
  decisions_replace: { method: "replace", when: "Replace by another decision. Core's `replace`.", errors: DECIDER, definedBy: "core" },
  decisions_not_a_decision: {
    method: "notADecision",
    when: "\"Not a decision\", with a reason. Core's `markNotADecision`.",
    errors: DECIDER,
    definedBy: "core",
  },
  decisions_request_regrade: {
    method: "requestRegrade",
    when: "\"Grade again\", offered when the view says the grading may be out of date. Core's `requestRegrade`.",
    errors: EDIT,
    definedBy: "core",
  },
  decisions_cancel_grading: {
    method: "cancelGrading",
    when: "\"Cancel the grading\", offered to whoever asked and to the decider while a grading asked for waits. Core's `cancelGrading`.",
    errors: EDIT,
    definedBy: "core",
  },
  decisions_change_type: {
    method: "changeType",
    when: "\"Change who can read it\", the decider. Between `team` and `restricted`: core's `changeDecisionType`, and the answer has the decision under its new id, the same number with the other letter. To or from `local`, on a desktop only and while it is open: the decision is moved and gets a new number, and the old one stays, closed, and says where it went.",
    errors: EDIT,
    definedBy: "core",
  },
  decisions_preview_move: {
    method: "previewMove",
    when: "Desktop only. Before a local decision is moved to the team's register for the readers `to` names (`team` or `restricted`): what of it stays on this computer, which decisions its text names that not all of them can open, and wording that suggests something not public. Read from this computer's register alone: nothing is sent. `invalid_transition` for a decision that is not local or with `to: local`; `not_allowed` on a phone.",
    errors: ["not_found", "invalid_transition", "not_allowed", "unavailable"],
    definedBy: "ui",
  },
  decisions_ask_follow_up: {
    method: "askFollowUp",
    when: "Desktop only. \"Ask the grader\" on a decision's page: sends the question to the grading's T3 thread (`grading.thread`) through `t3 thread send`, only while \"This computer carries out decisions\" is on, then puts the question on the decision's history as a comment of kind `question`. The grader's reply arrives later as a comment of kind `reply`. Nothing comes back.",
    errors: ["not_found", "not_allowed", "invalid_input", "unavailable"],
    definedBy: "ui",
  },
  decisions_comment: {
    method: "comment",
    when: "The comment box under a decision's history. Core's `addComment`; local decisions keep theirs in the local store.",
    errors: [...READ, "invalid_input", "invalid_transition"],
    definedBy: "core",
  },
  decisions_events: {
    method: "events",
    when: "A decision's history (`decision` set) and the team log (`kind: decided` with filters, paged). Core's `listEvents`, local events merged in for their decider only. `area` is an extra filter defined by the UI.",
    errors: LIST,
    definedBy: "core",
  },
  decisions_inbox: { method: "inbox", when: "The inbox and its sidebar count. Core's `listDrafts`.", errors: LIST, definedBy: "core" },
  decisions_confirm_draft: {
    method: "confirmDraft",
    when: "\"File it\" in the inbox, after the person completed the form. Core's `confirmDraft`.",
    errors: [...EDIT, "rate_limited"],
    definedBy: "core",
  },
  decisions_dismiss_draft: {
    method: "dismissDraft",
    when: "\"Dismiss\" in the inbox, with a short reason. Core's `dismissDraft`.",
    errors: EDIT,
    definedBy: "core",
  },
  decisions_people: { method: "people", when: "Settings, People. Core's `listPeople`.", errors: ["not_allowed", "unauthorized", "unavailable"], definedBy: "core" },
  decisions_add_person: { method: "addPerson", when: "Settings, People (admin). Core's `addPerson`.", errors: SERVICE, definedBy: "core" },
  decisions_remove_person: {
    method: "removePerson",
    when: "Settings, People (admin). Core's `removePerson`.",
    errors: ["not_found", ...SERVICE],
    definedBy: "core",
  },
  decisions_devices: {
    method: "devices",
    when: "Settings, Devices: the viewer's own (the UI sends `{}`). Core's `listDevices`.",
    errors: ["not_allowed", "unauthorized", "unavailable"],
    definedBy: "core",
  },
  decisions_create_device: {
    method: "createDevice",
    when: "Settings, Devices, \"Add a device\". Core's `createDevice`. The token is in this answer only; the UI shows it once.",
    errors: SERVICE,
    definedBy: "core",
  },
  decisions_revoke_device: {
    method: "revokeDevice",
    when: "Settings, Devices, \"Revoke\". Core's `revokeDevice`.",
    errors: ["not_found", ...SERVICE],
    definedBy: "core",
  },
  decisions_expectations: {
    method: "expectations",
    when: "The Expectations list (open or closed) and \"Expectations that need you\" on Needs me. Core's `listExpectations`: every expectation the query allows, newest first, each as the viewer's `ExpectationView`.",
    errors: [...TEAM_READ, "invalid_input"],
    definedBy: "core",
  },
  decisions_expectation: {
    method: "expectation",
    when: "Opening an expectation, and again after any change event for it or for one of its sub-expectations. Core's `readExpectation`.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_file_expectation: {
    method: "fileExpectation",
    when: "New expectation, and \"Add a sub-expectation\" (`parent` set). Core's `fileExpectation`. The viewer is who expects it. Never kept to send later: one that could not be sent is the person's to send again, with the same key.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_move_expectation: {
    method: "moveExpectation",
    when: "A button of \"Your move\" on an expectation's page: agree, decline, ask, counter and the rest, at the version the page shows. Core's `moveExpectation`. A move of the other side is `not_allowed`; one the state does not take, or \"close as not met\" before the date is over, is `invalid_transition`.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_trace_expectation: {
    method: "traceExpectation",
    when: "The \"Why\" panel of an expectation that stands at risk, late, met late or not met. Core's `traceExpectation`.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_teams: {
    method: "teams",
    when: "Settings, Teams, and the new-expectation form's \"of whom\". Core's `listTeams`.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_put_team: {
    method: "putTeam",
    when: "Settings, Teams (admin): add a team, or save one that was edited. Core's `putTeam`.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_remove_team: {
    method: "removeTeam",
    when: "Settings, Teams (admin), \"Remove\". Core's `removeTeam`. Expectations already of the team keep the person who answers.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_questions: {
    method: "questions",
    when: "The Questions list (open or closed) and \"Questions for you\" on Needs me. Core's `listQuestions`: every question the query allows, newest first, each as the viewer's `QuestionView`.",
    errors: [...TEAM_READ, "invalid_input"],
    definedBy: "core",
  },
  decisions_question: {
    method: "question",
    when: "Opening a question, and again after any change event for a question. Core's `readQuestion`.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_file_question: {
    method: "fileQuestion",
    when: "\"Ask a question\", with the switch \"Have an agent prepare it as a decision\" off. Core's `fileQuestion`. The viewer is who asks. Never kept to send later: one that could not be sent is the person's to send again, with the same key.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_move_question: {
    method: "moveQuestion",
    when: "A button of \"Your move\" on a question's page: answer, ask back, reply, add context or withdraw, at the version the page shows. Core's `moveQuestion`. A move of the other side is `not_allowed`; one the state does not take is `invalid_transition`.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_prepare_question: {
    method: "prepareQuestion",
    when: "Desktop only. \"Ask a question\" with the switch \"Have an agent prepare it as a decision\" on. No question is asked. The runner starts ONE T3 Code thread in the T3 project of the repository (`t3 thread start`), only while \"This computer carries out decisions\" is on, counted against the daily cap of started threads. The thread reads the code and files a team decision whose decider is the person asked. Answers with the thread's id. `not_allowed` on a phone or with the switch off; `invalid_input` with `problems` for a question core refuses or a repository with no T3 project here; `rate_limited` when today's cap is reached.",
    errors: ["not_allowed", "invalid_input", "rate_limited", "unavailable"],
    definedBy: "ui",
  },
  decisions_expectation_tasking: {
    method: "expectationTasking",
    when: "Desktop only. Opening an open expectation that is expected of the viewer, and again after a thread was started for it. Reads only, so it answers with the runner's switch off too: T3 Code's projects on this computer (null when T3 Code is not installed here or its projects could not be read); the T3 Code on another computer with its projects, read from it with `t3_project_list` (null when none is connected, or its sign-in only reads; `message` says why when its projects could not be read); and the threads this computer started for the expectation, newest first. `not_allowed` on a phone.",
    errors: ["not_allowed"],
    definedBy: "ui",
  },
  decisions_task_expectation: {
    method: "taskExpectation",
    when: "Desktop only. \"Start thread\" in \"Task an agent\" on an expectation's page. The runner reads the expectation from the team's service, and starts ONE T3 Code thread in the T3 project the person chose, only while \"This computer carries out decisions\" is on, counted against the daily cap of started threads. With `on: thisComputer`: through `t3 thread start`, from the default branch of the project's clone. With `on: otherComputer`: through `t3_thread_launch` on the T3 Code PR Status is connected to, which makes the worktree and holds the thread to the level its sign-in was approved at. The thread works on the expectation and may make the viewer's moves on that one expectation with `decide` (never decline), marked as an agent's. Answers with the thread's id. `not_allowed` on a phone, with the switch off, or for an expectation that is not expected of the viewer; `invalid_transition` for one that is closed; `invalid_input` with `problems` for a project T3 Code does not list or a note that is too long; `rate_limited` when today's cap is reached; `unavailable` when T3 Code, here or there, did not start it.",
    errors: [...TEAM_READ, "not_allowed", "invalid_transition", "invalid_input", "rate_limited"],
    definedBy: "ui",
  },
  decisions_roadmap: {
    method: "roadmap",
    when: "The Roadmap screen (open or closed epics, every area or one) and the Goals screen (every epic, with `releases`: the same epics laid out by version, only those of `category` when it names one), and again after a `roadmap` change event, or a decision, question or expectation change while it shows. Core's `readRoadmap`: every category in title order with its epics and its `rollup`, then the epics in none with `uncategorizedRollup`, each epic as an `EpicView` with its areas and progress. With `area`, only the epics in that area, set or guessed, and only the categories that have one; the rollups count every epic of a part in that area, whatever `show` lists.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_epic: {
    method: "epic",
    when: "Opening an epic, and again after the same change events. Also an epic's line on Goals when it is pressed, for its tasks. Core's `readEpic`: the `EpicView` with its areas, its version, its progress, where each item stands (`itemStates`), its tasks in the order to read them (`tasks`) and why it slipped.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_create_epic: {
    method: "createEpic",
    when: "\"New epic\". Core's `createEpic`. The viewer is who made it. A category it names has to exist, and no other epic may have its GitHub issue.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_update_epic: {
    method: "updateEpic",
    when: "\"Edit\" on an epic's page: its title, summary, category, project, version, state, GitHub issue and areas, at the change count the page shows; and \"Set version\" on Goals, the version alone. Core's `updateEpic`. What the viewer sets is held: nothing changes it automatically after.",
    errors: [...TEAM_WRITE, "version_conflict"],
    definedBy: "core",
  },
  decisions_join_epic: {
    method: "joinEpic",
    when: "\"Add something\" on an epic's page, and \"Move it here\" (`move: true`). Core's `joinEpic`. An issue or a pull request that is in another epic is `invalid_transition` with a problem at `move`, and its message names that epic.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_leave_epic: {
    method: "leaveEpic",
    when: "\"Take out\" beside an item on an epic's page. Core's `leaveEpic`. The epic remembers it, so it is not joined again automatically.",
    errors: [...TEAM_WRITE, "version_conflict"],
    definedBy: "core",
  },
  decisions_put_category: {
    method: "putCategory",
    when: "\"New category\", and \"Edit\" on a category's heading. Core's `putCategory`.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_remove_category: {
    method: "removeCategory",
    when: "\"Remove\" on a category's heading. Core's `removeCategory`. Its epics are then in no category.",
    errors: TEAM_WRITE,
    definedBy: "core",
  },
  decisions_group_roadmap_now: {
    method: "groupRoadmapNow",
    when: "Desktop only. \"Group now\" on the Roadmap screen. The runner takes a grouping run from the team's register (core's `claimGrouping`, with `requestedByPerson`) and starts ONE T3 Code thread for it (`t3 thread start`), counted against the daily cap of started threads. Only while both \"This computer carries out decisions\" and \"Group the roadmap on this computer\" are on. The thread is given titles by the project's own people and returns one report, which the register applies; the UI never sees or sends a report. `not_allowed` on a phone or with either switch off; `rate_limited` when today's cap is reached; `invalid_transition` with the register's sentence when a run is in flight or the last one is not an hour old.",
    errors: ["not_allowed", "rate_limited", "invalid_transition", "unauthorized", "unavailable"],
    definedBy: "ui",
  },
  decisions_ask_roadmap_run: {
    method: "askRoadmapRun",
    when: "\"What's left?\" (and \"Ask again\") on an epic's page and on a category's heading, and \"Start QA\" there and \"Test everything\" on the Roadmap (with `qa`: the branch and the parts), in the app, on a phone and on the web page. Core's `askRoadmapRun`: the run waits in the team's register for a computer of the viewer's, where the runner takes it while the kind's switch (\"Answer “What's left?” on this computer\", \"Run QA on this computer\") is on. A run of the same kind about the same scope that waits or runs is answered instead (`already`). On a desktop the runner is told to look at once. `not_found` for an epic or a category that is not there; `invalid_transition` with core's sentence for a closed epic, a category with no open epic, or one about no repository; `rate_limited` by the service's filing limit.",
    errors: [...TEAM_WRITE, "invalid_transition"],
    definedBy: "core",
  },
  decisions_roadmap_runs: {
    method: "roadmapRuns",
    when: "An epic's page (`epic`) and the Roadmap screen (`about: \"category\"`), and again after a `roadmapRun` change event. Core's `listRoadmapRuns`: the latest run of each kind and scope, with the last answer beside it when the latest has none.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_roadmap_run: {
    method: "roadmapRun",
    when: "Reading one run again. Core's `readRoadmapRun`.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_qa_coverage: {
    method: "qaCoverage",
    when: "An epic's page, a category's QA dialog and \"Test everything\": what QA has shown of each epic of one epic (`epic`), the open epics of a category (`category`) or every open epic (neither), and the branch a QA run of it would test. Core's `readQaCoverage`; read again after a `roadmapRun` change event. Worked out by core: the latest finished QA run that had the epic in scope, and how its checks that cover the epic came out.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_stop_roadmap_run: {
    method: "stopRoadmapRun",
    when: "\"Stop\" beside a run that waits or runs, for the person who asked for it. Core's `stopRoadmapRun`. Its computer then sends nothing more for it and drops what its thread hands in.",
    errors: [...TEAM_WRITE, "invalid_transition"],
    definedBy: "core",
  },
  decisions_nudge_settings: {
    method: "nudgeSettings",
    when: "Settings, \"Slack nudges\": the viewer's own settings, whether the team's service sends nudges at all (`delivery`), and the nudges it last set out to send them. Core's `readNudgeSettings`. The team's service only; an agent's token is refused.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_put_nudge_settings: {
    method: "putNudgeSettings",
    when: "Settings, \"Slack nudges\", \"Save\": the viewer's Slack member ID, on or off, time zone and quiet hours, at the version the form shows. Core's `putNudgeSettings`. Turning nudges on, or another member ID, sends a welcome message there first.",
    errors: ["version_conflict", ...TEAM_WRITE],
    definedBy: "core",
  },
  decisions_meetings: {
    method: "meetings",
    when: "The Meetings list (those with drafts that wait, or all of them) and the sidebar's count of waiting drafts. Core's `listMeetings`: the viewer's own meetings only, newest first, each as a `MeetingView`. Nobody else's meeting is ever listed.",
    errors: [...TEAM_READ, "invalid_input"],
    definedBy: "core",
  },
  decisions_meeting: {
    method: "meeting",
    when: "Opening a meeting, and again after a `meeting` change event. Core's `readMeeting`. Another person's meeting is `not_found`, as one that does not exist.",
    errors: TEAM_READ,
    definedBy: "core",
  },
  decisions_edit_meeting_draft: {
    method: "editMeetingDraft",
    when: "\"Save\" in a draft's Edit form on a meeting's page: the proposal as the person changed it, its kind unchanged, at the version the page shows. Core's `editMeetingDraft`. A draft no longer new is `invalid_transition`.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_confirm_meeting_draft: {
    method: "confirmMeetingDraft",
    when: "\"Confirm\" on a draft (no `filing`: the proposal as it stands), and \"Complete and confirm\" (`filing` as the person completed it; a decision with `visibility: team`), at the version the page shows. Core's `confirmMeetingDraft`: the record is filed as the viewer through its usual rules, and the draft is erased. A proposal that cannot be filed as it stands is `invalid_input` with core's problems, and the UI then opens the completion form.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_discard_meeting_draft: {
    method: "discardMeetingDraft",
    when: "\"Discard\" on a draft, at the version the page shows. Core's `discardMeetingDraft`. What the draft held is erased.",
    errors: [...TEAM_WRITE, "version_conflict", "invalid_transition"],
    definedBy: "core",
  },
  decisions_bring_in_meeting: {
    method: "bringInMeeting",
    when: "Desktop only. \"Bring in a meeting\" on the Meetings screen. Keeps the pasted text on this computer only (never in the config, an event or the log) until the runner drafts it with ONE T3 Code thread, and deletes it once drafted or 24 hours after it arrived at the latest. Only the drafts reach the team's service. `invalid_input` with problems at `text` (empty, or over 200,000 characters) or `title`; `not_allowed` on a phone, or while \"This computer carries out decisions\" or \"Draft from meetings on this computer\" is off.",
    errors: ["not_allowed", "invalid_input", "unavailable"],
    definedBy: "ui",
  },
  decisions_meeting_queue: {
    method: "meetingQueue",
    when: "Desktop only. The \"On this computer\" part of the Meetings screen, every 10 seconds while it shows and after bringing one in: meetings whose text is on this computer, waiting to be drafted, being drafted, or whose drafting failed, each with one sentence of why. `not_allowed` on a phone.",
    errors: ["not_allowed", "unavailable"],
    definedBy: "ui",
  },
  decisions_forget_meeting: {
    method: "forgetMeeting",
    when: "Desktop only. \"Delete now\" beside a meeting on this computer: deletes its text from this computer at once, and a drafting thread that is running for it is no longer waited on. `not_found` for an id that is gone already.",
    errors: ["not_found", "not_allowed", "unavailable"],
    definedBy: "ui",
  },
  decisions_draft_meeting: {
    method: "draftMeeting",
    when: "Desktop only. \"Draft it\" beside a meeting on this computer that was read from Google Meet: until the person presses it, no thread sees text they did not choose. The meeting is then drafted in its turn. Only while \"This computer carries out decisions\" and \"Draft from meetings on this computer\" are on. `not_found` for an id that is gone; `invalid_transition` for one that is being drafted or failed.",
    errors: ["not_found", "not_allowed", "invalid_transition", "unavailable"],
    definedBy: "ui",
  },
  decisions_google: {
    method: "google",
    when: "Desktop only. Settings, \"Google Meet\": whether the team's service hands out a Google client (the app asks it, at most every ten minutes), who is signed in, whether Gemini notes can be read, and which meetings are read.",
    errors: ["not_allowed", "unavailable"],
    definedBy: "ui",
  },
  decisions_google_sign_in: {
    method: "googleSignIn",
    when: "Desktop only. Settings, \"Sign in with Google\": opens the browser and resolves once the person approved or it failed. The token is kept only in the system keychain, never in the config, an event or the log.",
    errors: ["not_allowed", "unauthorized", "unavailable"],
    definedBy: "ui",
  },
  decisions_google_sign_out: {
    method: "googleSignOut",
    when: "Desktop only. Settings, \"Sign out\" of Google: deletes the keychain token.",
    errors: ["not_allowed", "unavailable"],
    definedBy: "ui",
  },
  decisions_set_google_reading: {
    method: "setGoogleReading",
    when: "Desktop only. Settings, \"Read every meeting I organize\" and the chosen series (meeting codes; the form sends the code of a pasted Meet link). Only meetings the person organizes can be read, and nothing is read while \"Draft from meetings on this computer\" is off. `invalid_input` with problems at `series[i]` for a code that is not one.",
    errors: ["not_allowed", "invalid_input", "unavailable"],
    definedBy: "ui",
  },
  decisions_connection: {
    method: "connection",
    when: "At start-up and in Settings: the service's address and how reaching it goes.",
    errors: LOCAL,
    definedBy: "ui",
  },
  decisions_set_address: {
    method: "setAddress",
    when: "Settings, \"Save\" beside the address (null forgets it). Kept in the app's config. An address that is not https (or http on this computer or a local name) is refused with `invalid_input`.",
    errors: LOCAL,
    definedBy: "ui",
  },
  decisions_sign_in: {
    method: "signIn",
    when: "Settings, \"Sign in\" with a device token pasted once. The backend checks it with `whoAmI` and keeps it only in the system keychain (service `org.dash.prstatus`, account `decisions:<address>`), never in the config or the UI. A token the service refuses is not kept.",
    errors: ["unauthorized", "invalid_input", "unavailable"],
    definedBy: "ui",
  },
  decisions_sign_out: {
    method: "signOut",
    when: "Settings, \"Sign out\": deletes the keychain token. The service's device stays until revoked.",
    errors: LOCAL,
    definedBy: "ui",
  },
  decisions_runner_settings: {
    method: "runnerSettings",
    when: "Desktop only, Settings, \"This computer carries out decisions\".",
    errors: LOCAL,
    definedBy: "ui",
  },
  decisions_set_runner_settings: {
    method: "setRunnerSettings",
    when: "Desktop only, Settings: the switch (off by default), the daily cap on new threads (1 to 50), \"Run the gradings asked for on this computer\", \"Group the roadmap on this computer\", \"Draft from meetings on this computer\", \"Answer “What's left?” on this computer\" and \"Run QA on this computer\" (the last four off by default). Only with `enabled` may the app run `t3 thread send` and `t3 thread start`.",
    errors: LOCAL,
    definedBy: "ui",
  },
};

/** The Tauri event the backend emits on every change, with a `DecisionsChange` payload. */
export const TAURI_EVENT = "decisions-changed";

// ===========================================================================
// The interface every implementation offers.
// ===========================================================================

/** What this backend can do beyond the shared register. The UI offers nothing it does not have. */
export interface DecisionsFeatures {
  /** Local ("Only on this Mac") decisions, and moving one to the team register. */
  local: boolean;
  /** "Ask the grader": a question to the grading's thread. */
  followUp: boolean;
  /** The runner switch. */
  runner: boolean;
  /** Setting the service's address and signing in with a device token. */
  connectionSettings: boolean;
  /** Expectations and teams, which live in the team's service only. */
  expectations: boolean;
  /** Questions one person asks another, which live in the team's service only. */
  questions: boolean;
  /** "Have an agent prepare it as a decision": a T3 Code thread started on this computer. */
  prepareQuestion: boolean;
  /** "Task an agent" on an expectation of the viewer's: a T3 Code thread started on this computer. */
  taskExpectation: boolean;
  /** The roadmap: epics and their categories, which live in the team's service only. */
  roadmap: boolean;
  /** "Group now": a grouping run of the roadmap started from this computer. */
  groupRoadmap: boolean;
  /** Meetings and the drafts made of them, which live in the team's service only. */
  meetings: boolean;
  /** "Bring in a meeting", the meetings on this computer and Google Meet: a T3 Code thread drafts them on this computer. */
  bringInMeeting: boolean;
}

export interface DecisionsApi {
  /** Which implementation this is. */
  readonly kind: "tauri" | "http" | "mock";
  readonly features: DecisionsFeatures;
  /** For the web page: where "Sign in with GitHub" goes. null in the app. */
  readonly signInUrl: string | null;

  whoAmI(): Promise<MeResponse>;
  /** The viewer's decisions waiting for them, in the backend's order. */
  needsMe(): Promise<DecisionView[]>;
  list(query: ListDecisionsQuery): Promise<Page<DecisionView>>;
  read(id: DecisionId): Promise<DecisionView>;
  find(query: FindDecisionsQuery): Promise<DecisionView[]>;
  file(request: FileDecisionRequest): Promise<FileDecisionResponse>;
  update(id: DecisionId, request: UpdateDecisionRequest): Promise<DecisionView>;
  addOption(id: DecisionId, request: AddOptionRequest): Promise<DecisionView>;
  editOption(id: DecisionId, option: OptionId, request: EditOptionRequest): Promise<DecisionView>;
  removeOption(id: DecisionId, option: OptionId, query: VersionQuery): Promise<DecisionView>;
  addLink(id: DecisionId, request: AddLinkRequest): Promise<AddLinkResponse>;
  removeLink(id: DecisionId, link: LinkId, query: VersionQuery): Promise<DecisionView>;
  previewPlan(id: DecisionId, request: PreviewPlanRequest): Promise<PlanResponse>;
  recordOutcome(id: DecisionId, request: RecordOutcomeRequest): Promise<RecordOutcomeResponse>;
  /** One step of deciding with colleagues. */
  decideTogether(id: DecisionId, request: DecideTogetherRequest): Promise<DecideTogetherResponse>;
  /** Lets the planned actions run; also the retry of failed ones. */
  confirmPlan(id: DecisionId, request: ConfirmPlanRequest): Promise<ActionView[]>;
  actions(id: DecisionId): Promise<ActionView[]>;
  defer(id: DecisionId, request: DeferRequest): Promise<DecisionView>;
  resume(id: DecisionId, request: ResumeRequest): Promise<DecisionView>;
  withdraw(id: DecisionId, request: WithdrawRequest): Promise<DecisionView>;
  replace(id: DecisionId, request: ReplaceRequest): Promise<DecisionView>;
  notADecision(id: DecisionId, request: NotADecisionRequest): Promise<DecisionView>;
  requestRegrade(id: DecisionId, request: RegradeRequest): Promise<RegradeResponse>;
  /** Cancels the grading that waits for a computer. One being made now is refused (`invalid_transition`). */
  cancelGrading(id: DecisionId, request: CancelGradingRequest): Promise<DecisionView>;
  changeType(id: DecisionId, request: ChangeTypeRequest): Promise<DecisionView>;
  /** What to look at before a local decision is moved to the team's register for the readers `to` names. Desktop only. */
  previewMove(id: DecisionId, to: Visibility): Promise<MoveWarnings>;
  askFollowUp(id: DecisionId, request: FollowUpRequest): Promise<void>;
  comment(id: DecisionId, request: AddCommentRequest): Promise<Event>;
  events(query: ListEventsQuery): Promise<Page<LogEntry>>;
  inbox(query: ListDraftsQuery): Promise<Page<InboxDraft>>;
  confirmDraft(draft: DraftId, request: ConfirmDraftRequest): Promise<ConfirmDraftResponse>;
  dismissDraft(draft: DraftId, request: DismissDraftRequest): Promise<InboxDraft>;
  people(): Promise<Person[]>;
  addPerson(request: AddPersonRequest): Promise<Person>;
  removePerson(login: Login): Promise<void>;
  devices(query?: ListDevicesQuery): Promise<Device[]>;
  /** The token is in this answer only. Show it once; never store it. */
  createDevice(request: CreateDeviceRequest): Promise<CreateDeviceResponse>;
  revokeDevice(device: DeviceId): Promise<void>;
  /** A page of expectations, newest first; open ones unless `show` says otherwise. */
  expectations(query: ListExpectationsQuery): Promise<Page<ExpectationView>>;
  expectation(id: ExpectationId): Promise<ExpectationView>;
  /** The viewer is who expects it. */
  fileExpectation(request: FileExpectationRequest): Promise<FileExpectationResponse>;
  /** One move, made against the version the person was looking at. */
  moveExpectation(id: ExpectationId, request: MoveExpectationRequest): Promise<ExpectationView>;
  /** Why it is late or was not met, down to where it slipped first. */
  traceExpectation(id: ExpectationId): Promise<Trace>;
  teams(): Promise<Team[]>;
  /** Creates the team, or replaces what it holds. Admins only. */
  putTeam(team: TeamName, request: PutTeamRequest): Promise<Team>;
  removeTeam(team: TeamName): Promise<void>;
  /** A page of questions, newest first; open ones unless `show` says otherwise. */
  questions(query: ListQuestionsQuery): Promise<Page<QuestionView>>;
  question(id: QuestionId): Promise<QuestionView>;
  /** The viewer is who asks. */
  fileQuestion(request: FileQuestionRequest): Promise<FileQuestionResponse>;
  /** One move, made against the version the person was looking at. */
  moveQuestion(id: QuestionId, request: MoveQuestionRequest): Promise<QuestionView>;
  /** Starts one thread that prepares the question as a decision for whoever is asked. No question is asked. */
  prepareQuestion(request: PrepareQuestionRequest): Promise<PrepareQuestionResponse>;
  /** What "Task an agent" has to offer for one expectation on this computer: T3 Code's projects, and the threads already started for it. */
  expectationTasking(id: ExpectationId): Promise<ExpectationTasking>;
  /** Starts one thread that works on an expectation of the viewer's, in the T3 Code project they chose. The thread may make the viewer's moves on it. */
  taskExpectation(request: TaskExpectationRequest): Promise<TaskExpectationResponse>;
  /** Every category with its epics, then the epics in none; open epics unless `show` says otherwise. */
  roadmap(query: ReadRoadmapQuery): Promise<RoadmapView>;
  epic(id: EpicId): Promise<EpicView>;
  /** The viewer is who made it. */
  createEpic(request: CreateEpicRequest): Promise<CreateEpicResponse>;
  /** Sets fields, at the version the person was looking at. */
  updateEpic(id: EpicId, request: UpdateEpicRequest): Promise<UpdateEpicResponse>;
  /** Joins an item; with `move`, takes an issue or a pull request out of the epic it is in. */
  joinEpic(id: EpicId, request: JoinEpicRequest): Promise<JoinEpicResponse>;
  leaveEpic(id: EpicId, request: LeaveEpicRequest): Promise<EpicView>;
  /** Creates the category, or replaces its title and summary. */
  putCategory(category: CategoryName, request: PutCategoryRequest): Promise<Category>;
  /** Its epics are then in no category. */
  removeCategory(category: CategoryName): Promise<void>;
  /** "Group now": this computer takes a grouping run of the roadmap and starts its one thread. Rejects with one sentence when it cannot. */
  groupRoadmapNow(): Promise<void>;
  /** "What's left?": asks for a run about an epic or a category, for a computer of the viewer's. Answers with the run that waits or runs. */
  askRoadmapRun(request: AskRoadmapRunRequest): Promise<AskRoadmapRunResponse>;
  /** The latest run of each kind and scope the query asks about, with the last answer beside it. */
  roadmapRuns(query: ListRoadmapRunsQuery): Promise<ScopeRuns[]>;
  roadmapRun(id: RoadmapRunId): Promise<RoadmapRunView>;
  /** Stops a run that waits or runs. Only the person who asked for it. */
  stopRoadmapRun(id: RoadmapRunId): Promise<RoadmapRunView>;
  /** What QA has shown of the epics of one epic, one category or every open epic, and the branch a QA run of it would test. */
  qaCoverage(query: QaCoverageQuery): Promise<QaCoverageResponse>;
  /** The viewer's own Slack nudge settings, from the team's service. */
  nudgeSettings(): Promise<NudgeSettingsView>;
  /** Changes the viewer's own Slack nudge settings, at the version they read. */
  putNudgeSettings(request: PutNudgeSettingsRequest): Promise<NudgeSettingsView>;
  /** A page of the viewer's own meetings, newest first; those with drafts that wait unless `show` says otherwise. */
  meetings(query: ListMeetingsQuery): Promise<Page<MeetingView>>;
  meeting(id: MeetingId): Promise<MeetingView>;
  /** Replaces what a new draft proposes, at the version the person was looking at. */
  editMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, request: EditMeetingDraftRequest): Promise<MeetingView>;
  /** Files the record a draft proposes, as the viewer, and erases the draft. */
  confirmMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, request: ConfirmMeetingDraftRequest): Promise<ConfirmMeetingDraftResponse>;
  discardMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, request: DiscardMeetingDraftRequest): Promise<MeetingView>;
  /** Keeps pasted meeting text on this computer until the runner drafts it. */
  bringInMeeting(request: BringInMeetingRequest): Promise<MeetingQueueEntry>;
  /** The meetings whose text is on this computer. */
  meetingQueue(): Promise<MeetingQueueEntry[]>;
  /** Deletes a queued meeting's text from this computer now. */
  forgetMeeting(id: string): Promise<void>;
  /** "Draft it": a meeting read from Google Meet may be drafted now. */
  draftMeeting(id: string): Promise<MeetingQueueEntry>;
  google(): Promise<GoogleMeetStatus>;
  /** Opens the browser; resolves once the person approved or it failed. */
  googleSignIn(): Promise<GoogleMeetStatus>;
  googleSignOut(): Promise<GoogleMeetStatus>;
  setGoogleReading(settings: GoogleReadingSettings): Promise<GoogleMeetStatus>;
  connection(): Promise<DecisionsConnection>;
  setAddress(address: string | null): Promise<DecisionsConnection>;
  /** Hands the token to the backend, which keeps it in the keychain. The UI forgets it at once. */
  signIn(token: string): Promise<DecisionsConnection>;
  signOut(): Promise<DecisionsConnection>;
  runnerSettings(): Promise<RunnerSettings>;
  setRunnerSettings(settings: RunnerSettings): Promise<RunnerSettings>;
  onChange(cb: (change: DecisionsChange) => void): Promise<Unsubscribe>;
}

// ===========================================================================
// Errors.
// ===========================================================================

/** A failed call, as core's `ApiError` body, thrown by every implementation. */
export class DecisionsError extends Error implements ApiError {
  readonly code: ErrorCode;
  readonly problems: Problem[];
  readonly currentVersion: number | null;
  readonly retryAfterSeconds: number | null;

  constructor(body: Partial<ApiError> & { code: ErrorCode; message: string }) {
    super(body.message);
    this.name = "DecisionsError";
    this.code = body.code;
    this.problems = Array.isArray(body.problems) ? body.problems : [];
    this.currentVersion = typeof body.currentVersion === "number" ? body.currentVersion : null;
    this.retryAfterSeconds = typeof body.retryAfterSeconds === "number" ? body.retryAfterSeconds : null;
  }
}

const ERROR_CODES: readonly ErrorCode[] = [
  "not_found",
  "version_conflict",
  "not_allowed",
  "not_the_decider",
  "invalid_transition",
  "invalid_input",
  "rate_limited",
  "unauthorized",
  "unavailable",
];

function isApiErrorBody(value: unknown): value is Partial<ApiError> & { code: ErrorCode; message: string } {
  if (!value || typeof value !== "object") return false;
  const v = value as { code?: unknown; message?: unknown };
  return typeof v.code === "string" && ERROR_CODES.includes(v.code as ErrorCode) && typeof v.message === "string";
}

/**
 * Reads whatever a call rejected with as a `DecisionsError`: an `ApiError`
 * body (as an object or as JSON text), an `Error`, or a plain sentence. A
 * plain sentence or a failed request counts as `unavailable`.
 */
export function toDecisionsError(e: unknown): DecisionsError {
  if (e instanceof DecisionsError) return e;
  if (isApiErrorBody(e)) return new DecisionsError(e);
  if (typeof e === "string") {
    try {
      const parsed: unknown = JSON.parse(e);
      if (isApiErrorBody(parsed)) return new DecisionsError(parsed);
    } catch {
      // A plain sentence.
    }
    return new DecisionsError({ code: "unavailable", message: e });
  }
  if (e instanceof Error) return new DecisionsError({ code: "unavailable", message: e.message });
  return new DecisionsError({ code: "unavailable", message: "Something went wrong." });
}

/** True when `e` is a failed call with this code. */
export function hasCode(e: unknown, code: ErrorCode): e is DecisionsError {
  return e instanceof DecisionsError && e.code === code;
}

// ===========================================================================
// Tauri.
// ===========================================================================

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const ALL_FEATURES: DecisionsFeatures = {
  local: true,
  followUp: true,
  runner: true,
  connectionSettings: true,
  expectations: true,
  questions: true,
  prepareQuestion: true,
  taskExpectation: true,
  roadmap: true,
  groupRoadmap: true,
  meetings: true,
  bringInMeeting: true,
};

export function createTauriDecisionsApi(): DecisionsApi {
  const call = async <K extends TauriCommand>(
    command: K,
    args: TauriContract[K]["args"],
  ): Promise<TauriContract[K]["result"]> => {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke<TauriContract[K]["result"]>(command, args as Record<string, unknown>);
    } catch (e) {
      throw toDecisionsError(e);
    }
  };
  const view = async (pending: Promise<DecisionResponse>) => (await pending).decision;

  return {
    kind: "tauri",
    features: ALL_FEATURES,
    signInUrl: null,
    whoAmI: () => call("decisions_who_am_i", {}),
    needsMe: () => call("decisions_needs_me", {}),
    list: (query) => call("decisions_list", { query }),
    read: (id) => view(call("decisions_read", { id })),
    find: async (query) => (await call("decisions_find", { query })).decisions,
    file: (request) => call("decisions_file", { request }),
    update: (id, request) => view(call("decisions_update", { id, request })),
    addOption: (id, request) => view(call("decisions_add_option", { id, request })),
    editOption: (id, option, request) => view(call("decisions_edit_option", { id, option, request })),
    removeOption: (id, option, query) => view(call("decisions_remove_option", { id, option, query })),
    addLink: (id, request) => call("decisions_add_link", { id, request }),
    removeLink: (id, link, query) => view(call("decisions_remove_link", { id, link, query })),
    previewPlan: (id, request) => call("decisions_preview_plan", { id, request }),
    recordOutcome: (id, request) => call("decisions_record_outcome", { id, request }),
    decideTogether: (id, request) => call("decisions_decide_together", { id, request }),
    confirmPlan: async (id, request) => (await call("decisions_confirm_plan", { id, request })).actions,
    actions: async (id) => (await call("decisions_actions", { id })).actions,
    defer: (id, request) => view(call("decisions_defer", { id, request })),
    resume: (id, request) => view(call("decisions_resume", { id, request })),
    withdraw: (id, request) => view(call("decisions_withdraw", { id, request })),
    replace: (id, request) => view(call("decisions_replace", { id, request })),
    notADecision: (id, request) => view(call("decisions_not_a_decision", { id, request })),
    requestRegrade: (id, request) => call("decisions_request_regrade", { id, request }),
    cancelGrading: (id, request) => view(call("decisions_cancel_grading", { id, request })),
    changeType: (id, request) => view(call("decisions_change_type", { id, request })),
    previewMove: (id, to) => call("decisions_preview_move", { id, to }),
    askFollowUp: async (id, request) => {
      await call("decisions_ask_follow_up", { id, request });
    },
    comment: async (id, request) => (await call("decisions_comment", { id, request })).event,
    events: (query) => call("decisions_events", { query }),
    inbox: (query) => call("decisions_inbox", { query }),
    confirmDraft: (draft, request) => call("decisions_confirm_draft", { draft, request }),
    dismissDraft: async (draft, request) => (await call("decisions_dismiss_draft", { draft, request })).draft,
    people: async () => (await call("decisions_people", {})).people,
    addPerson: async (request) => (await call("decisions_add_person", { request })).person,
    removePerson: async (login) => {
      await call("decisions_remove_person", { login });
    },
    devices: async (query = {}) => (await call("decisions_devices", { query })).devices,
    createDevice: (request) => call("decisions_create_device", { request }),
    revokeDevice: async (device) => {
      await call("decisions_revoke_device", { device });
    },
    expectations: (query) => call("decisions_expectations", { query }),
    expectation: async (id) => (await call("decisions_expectation", { id })).expectation,
    fileExpectation: (request) => call("decisions_file_expectation", { request }),
    moveExpectation: async (id, request) => (await call("decisions_move_expectation", { id, request })).expectation,
    traceExpectation: (id) => call("decisions_trace_expectation", { id }),
    teams: async () => (await call("decisions_teams", {})).teams,
    putTeam: async (team, request) => (await call("decisions_put_team", { team, request })).team,
    removeTeam: async (team) => {
      await call("decisions_remove_team", { team });
    },
    questions: (query) => call("decisions_questions", { query }),
    question: async (id) => (await call("decisions_question", { id })).question,
    fileQuestion: (request) => call("decisions_file_question", { request }),
    moveQuestion: async (id, request) => (await call("decisions_move_question", { id, request })).question,
    prepareQuestion: (request) => call("decisions_prepare_question", { request }),
    expectationTasking: (id) => call("decisions_expectation_tasking", { id }),
    taskExpectation: (request) => call("decisions_task_expectation", { request }),
    roadmap: (query) => call("decisions_roadmap", { query }),
    epic: async (id) => (await call("decisions_epic", { id })).epic,
    createEpic: (request) => call("decisions_create_epic", { request }),
    updateEpic: (id, request) => call("decisions_update_epic", { id, request }),
    joinEpic: (id, request) => call("decisions_join_epic", { id, request }),
    leaveEpic: async (id, request) => (await call("decisions_leave_epic", { id, request })).epic,
    putCategory: async (category, request) => (await call("decisions_put_category", { category, request })).category,
    removeCategory: async (category) => {
      await call("decisions_remove_category", { category });
    },
    groupRoadmapNow: async () => {
      await call("decisions_group_roadmap_now", {});
    },
    askRoadmapRun: (request) => call("decisions_ask_roadmap_run", { request }),
    roadmapRuns: async (query) => (await call("decisions_roadmap_runs", { query })).scopes,
    roadmapRun: async (id) => (await call("decisions_roadmap_run", { id })).run,
    stopRoadmapRun: async (id) => (await call("decisions_stop_roadmap_run", { id })).run,
    qaCoverage: (query) => call("decisions_qa_coverage", { query }),
    nudgeSettings: () => call("decisions_nudge_settings", {}),
    putNudgeSettings: (request) => call("decisions_put_nudge_settings", { request }),
    meetings: (query) => call("decisions_meetings", { query }),
    meeting: async (id) => (await call("decisions_meeting", { id })).meeting,
    editMeetingDraft: async (meeting, draft, request) => (await call("decisions_edit_meeting_draft", { meeting, draft, request })).meeting,
    confirmMeetingDraft: (meeting, draft, request) => call("decisions_confirm_meeting_draft", { meeting, draft, request }),
    discardMeetingDraft: async (meeting, draft, request) => (await call("decisions_discard_meeting_draft", { meeting, draft, request })).meeting,
    bringInMeeting: (request) => call("decisions_bring_in_meeting", { request }),
    meetingQueue: async () => (await call("decisions_meeting_queue", {})).entries,
    draftMeeting: (id) => call("decisions_draft_meeting", { id }),
    forgetMeeting: async (id) => {
      await call("decisions_forget_meeting", { id });
    },
    google: () => call("decisions_google", {}),
    googleSignIn: () => call("decisions_google_sign_in", {}),
    googleSignOut: () => call("decisions_google_sign_out", {}),
    setGoogleReading: (settings) => call("decisions_set_google_reading", { settings }),
    connection: () => call("decisions_connection", {}),
    setAddress: (address) => call("decisions_set_address", { address }),
    signIn: (token) => call("decisions_sign_in", { token }),
    signOut: () => call("decisions_sign_out", {}),
    runnerSettings: () => call("decisions_runner_settings", {}),
    setRunnerSettings: (settings) => call("decisions_set_runner_settings", { settings }),
    onChange: async (cb) => {
      const { listen } = await import("@tauri-apps/api/event");
      return listen<DecisionsChange>(TAURI_EVENT, (e) => cb(e.payload));
    },
  };
}

// ===========================================================================
// HTTP: the web page served by the decisions service.
// ===========================================================================

/**
 * Core's `api::routes` constants, verbatim. A name in braces is one path
 * segment filled with an id (`fillRoute`).
 */
export const ROUTES = {
  PREFIX: "/api/v1",
  DECISIONS: "/api/v1/decisions",
  DECISIONS_FIND: "/api/v1/decisions/find",
  DECISION: "/api/v1/decisions/{decision}",
  DECISION_OPTIONS: "/api/v1/decisions/{decision}/options",
  DECISION_OPTION: "/api/v1/decisions/{decision}/options/{option}",
  DECISION_LINKS: "/api/v1/decisions/{decision}/links",
  DECISION_LINK: "/api/v1/decisions/{decision}/links/{link}",
  DECISION_GRADING: "/api/v1/decisions/{decision}/grading",
  DECISION_REGRADE: "/api/v1/decisions/{decision}/regrade",
  DECISION_GRADING_CANCEL: "/api/v1/decisions/{decision}/grading/cancel",
  DECISION_PLAN: "/api/v1/decisions/{decision}/plan",
  DECISION_OUTCOME: "/api/v1/decisions/{decision}/outcome",
  DECISION_TOGETHER: "/api/v1/decisions/{decision}/together",
  DECISION_ACTIONS: "/api/v1/decisions/{decision}/actions",
  DECISION_ACTIONS_CONFIRM: "/api/v1/decisions/{decision}/actions/confirm",
  DECISION_DEFER: "/api/v1/decisions/{decision}/defer",
  DECISION_RESUME: "/api/v1/decisions/{decision}/resume",
  DECISION_WITHDRAW: "/api/v1/decisions/{decision}/withdraw",
  DECISION_REPLACE: "/api/v1/decisions/{decision}/replace",
  DECISION_COMMENTS: "/api/v1/decisions/{decision}/comments",
  DECISION_TYPE: "/api/v1/decisions/{decision}/type",
  DECISION_NOT_A_DECISION: "/api/v1/decisions/{decision}/not-a-decision",
  ACTIONS: "/api/v1/actions",
  ACTION_CLAIM: "/api/v1/actions/{action}/claim",
  ACTION_COMPLETE: "/api/v1/actions/{action}/complete",
  ACTION_FAIL: "/api/v1/actions/{action}/fail",
  JOBS: "/api/v1/jobs",
  JOB_CLAIM: "/api/v1/jobs/{job}/claim",
  JOB_COMPLETE: "/api/v1/jobs/{job}/complete",
  JOB_FAIL: "/api/v1/jobs/{job}/fail",
  INBOX: "/api/v1/inbox",
  INBOX_CONFIRM: "/api/v1/inbox/{draft}/confirm",
  INBOX_DISMISS: "/api/v1/inbox/{draft}/dismiss",
  EXPECTATIONS: "/api/v1/expectations",
  EXPECTATION: "/api/v1/expectations/{expectation}",
  EXPECTATION_MOVES: "/api/v1/expectations/{expectation}/moves",
  EXPECTATION_TRACE: "/api/v1/expectations/{expectation}/trace",
  TEAMS: "/api/v1/teams",
  TEAM: "/api/v1/teams/{team}",
  QUESTIONS: "/api/v1/questions",
  QUESTION: "/api/v1/questions/{question}",
  QUESTION_MOVES: "/api/v1/questions/{question}/moves",
  QUESTION_NOTICE_CLAIM: "/api/v1/questions/{question}/notice/claim",
  QUESTION_NOTICE_RELEASE: "/api/v1/questions/{question}/notice/release",
  ROADMAP: "/api/v1/roadmap",
  EPICS: "/api/v1/epics",
  EPIC: "/api/v1/epics/{epic}",
  EPIC_ITEMS: "/api/v1/epics/{epic}/items",
  EPIC_ITEMS_REMOVE: "/api/v1/epics/{epic}/items/remove",
  EPICS_OBSERVED: "/api/v1/epics/observed",
  EPIC_ITEMS_OBSERVED: "/api/v1/epics/observed/items",
  CATEGORY: "/api/v1/categories/{category}",
  ROADMAP_GROUPING_CLAIM: "/api/v1/roadmap/grouping/claim",
  ROADMAP_GROUPING_COMPLETE: "/api/v1/roadmap/grouping/{run}/complete",
  ROADMAP_GROUPING_FAIL: "/api/v1/roadmap/grouping/{run}/fail",
  ROADMAP_RUNS: "/api/v1/roadmap/runs",
  ROADMAP_RUN: "/api/v1/roadmap/runs/{run}",
  ROADMAP_RUN_CLAIM: "/api/v1/roadmap/runs/{run}/claim",
  ROADMAP_RUN_COMPLETE: "/api/v1/roadmap/runs/{run}/complete",
  ROADMAP_RUN_FAIL: "/api/v1/roadmap/runs/{run}/fail",
  ROADMAP_RUN_STOP: "/api/v1/roadmap/runs/{run}/stop",
  ROADMAP_QA: "/api/v1/roadmap/qa",
  FEED: "/api/v1/feed",
  MY_NUDGES: "/api/v1/me/nudges",
  GOOGLE_CLIENT: "/api/v1/google-client",
  MEETINGS: "/api/v1/meetings",
  MEETING: "/api/v1/meetings/{meeting}",
  MEETING_DRAFT: "/api/v1/meetings/{meeting}/drafts/{draft}",
  MEETING_DRAFT_CONFIRM: "/api/v1/meetings/{meeting}/drafts/{draft}/confirm",
  MEETING_DRAFT_DISCARD: "/api/v1/meetings/{meeting}/drafts/{draft}/discard",
  PULL_REQUESTS_OBSERVED: "/api/v1/pull-requests/observed",
  EVENTS: "/api/v1/events",
  STREAM: "/api/v1/stream",
  ME: "/api/v1/me",
  PEOPLE: "/api/v1/people",
  PERSON: "/api/v1/people/{login}",
  DEVICES: "/api/v1/devices",
  DEVICE: "/api/v1/devices/{device}",
  HEALTH: "/api/v1/health",
  EXPORT: "/api/v1/export",
} as const;

/** Core's `routes::STREAM_EVENT_NAME`: the server-sent event that carries a `ChangeEvent`. */
export const STREAM_EVENT_NAME = "change";

/** Where the web page sends a person to sign in with GitHub. Not under the API prefix. */
export const SIGN_IN_PATH = "/auth/login";

/** Fills a route's placeholders in order, as core's `port::fill` does. Each segment is escaped. */
export function fillRoute(route: string, ...segments: string[]): string {
  let i = 0;
  return route.replace(/\{[^}]+\}/g, (placeholder) =>
    i < segments.length ? encodeURIComponent(segments[i++]) : placeholder,
  );
}

/**
 * A query string for a flat request type, as axum's `Query` reads it:
 * missing, null and empty values are left out. Starts with `?` when there is
 * anything to send.
 */
export function queryString(query: object): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value == null || value === "") continue;
    params.append(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

const HTTP_STATUS_CODES: Record<number, ErrorCode> = {
  400: "invalid_input",
  401: "unauthorized",
  403: "not_allowed",
  404: "not_found",
  409: "invalid_transition",
  422: "invalid_input",
  429: "rate_limited",
  503: "unavailable",
};

/** The error for an answer that is not a success: its `ApiError` body, or one made from the status. */
export function httpError(status: number, body: string): DecisionsError {
  try {
    const parsed: unknown = JSON.parse(body);
    if (isApiErrorBody(parsed)) return new DecisionsError(parsed);
  } catch {
    // Not JSON: a proxy's page, or nothing.
  }
  const code = HTTP_STATUS_CODES[status] ?? "unavailable";
  const message =
    code === "unauthorized"
      ? "You are signed out. Sign in with GitHub to see the team's decisions."
      : code === "not_found"
        ? "The decisions service has no such thing."
        : `The decisions service answered ${status}.`;
  return new DecisionsError({ code, message });
}

export const UNREACHABLE_MESSAGE = "The decisions service could not be reached. Check your connection and try again.";

export interface HttpOptions {
  /** The service's origin. Default: the page's own (`""`, relative paths). */
  baseUrl?: string;
  fetch?: typeof fetch;
  /** The `EventSource` constructor, or null where there is none. */
  eventSource?: (new (url: string) => EventSource) | null;
}

const WEB_FEATURES: DecisionsFeatures = {
  local: false,
  followUp: false,
  runner: false,
  connectionSettings: false,
  expectations: true,
  questions: true,
  prepareQuestion: false,
  taskExpectation: false,
  roadmap: true,
  groupRoadmap: false,
  meetings: true,
  bringInMeeting: false,
};

function notOnTheWeb(what: string): Promise<never> {
  return Promise.reject(new DecisionsError({ code: "not_allowed", message: `${what} is only in the PR Status app.` }));
}

export function createHttpDecisionsApi(options: HttpOptions = {}): DecisionsApi {
  const base = options.baseUrl ?? "";
  const doFetch = options.fetch ?? ((input: RequestInfo | URL, init?: RequestInit) => fetch(input, init));
  const Source =
    options.eventSource !== undefined ? options.eventSource : typeof EventSource === "undefined" ? null : EventSource;
  let me: Promise<MeResponse> | null = null;

  const request = async <T>(method: string, path: string, body?: unknown): Promise<T> => {
    let response: Response;
    try {
      response = await doFetch(`${base}${path}`, {
        method,
        credentials: "same-origin",
        headers: body === undefined ? { Accept: "application/json" } : { Accept: "application/json", "Content-Type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch {
      throw new DecisionsError({ code: "unavailable", message: UNREACHABLE_MESSAGE });
    }
    const text = await response.text();
    if (!response.ok) {
      if (response.status === 401) me = null;
      throw httpError(response.status, text);
    }
    return (text ? JSON.parse(text) : {}) as T;
  };
  const get = <T>(path: string, query?: object) => request<T>("GET", `${path}${query ? queryString(query) : ""}`);
  const post = <T>(path: string, body: unknown) => request<T>("POST", path, body);
  const decision = (route: string, id: DecisionId) => fillRoute(route, id);
  const view = async (pending: Promise<DecisionResponse>) => (await pending).decision;
  const withoutQueue = (actions: ActionsResponse): ActionView[] =>
    actions.actions.map((action) => ({ action, queuedReason: null }));
  const whoAmI = () => {
    me ??= get<MeResponse>(ROUTES.ME).catch((e: unknown) => {
      me = null;
      throw e;
    });
    return me;
  };
  const connection = async (): Promise<DecisionsConnection> => {
    const address = typeof window === "undefined" ? base || null : base || window.location.origin;
    try {
      const who = await whoAmI();
      return { address, state: "connected", login: who.login, message: null };
    } catch (e) {
      const error = toDecisionsError(e);
      if (error.code === "unauthorized") {
        return { address, state: "signedOut", login: null, message: "Sign in with GitHub to see the team's decisions." };
      }
      return { address, state: "unreachable", login: null, message: error.message };
    }
  };

  return {
    kind: "http",
    features: WEB_FEATURES,
    signInUrl: `${base}${SIGN_IN_PATH}`,
    whoAmI,
    needsMe: async () => {
      const { login } = await whoAmI();
      const page = await get<Page<DecisionView>>(ROUTES.DECISIONS, {
        waitsOn: login,
        status: "needsYou",
        order: "importance",
        limit: 200,
      });
      return page.items;
    },
    list: (query) => get(ROUTES.DECISIONS, query),
    read: (id) => view(get(decision(ROUTES.DECISION, id))),
    find: async (query) => (await get<FindDecisionsResponse>(ROUTES.DECISIONS_FIND, query)).decisions,
    file: (body) => post(ROUTES.DECISIONS, body),
    update: (id, body) => view(request("PATCH", decision(ROUTES.DECISION, id), body)),
    addOption: (id, body) => view(post(decision(ROUTES.DECISION_OPTIONS, id), body)),
    editOption: (id, option, body) => view(request("PUT", fillRoute(ROUTES.DECISION_OPTION, id, option), body)),
    removeOption: (id, option, query) =>
      view(request("DELETE", `${fillRoute(ROUTES.DECISION_OPTION, id, option)}${queryString(query)}`)),
    addLink: (id, body) => post(decision(ROUTES.DECISION_LINKS, id), body),
    removeLink: (id, link, query) =>
      view(request("DELETE", `${fillRoute(ROUTES.DECISION_LINK, id, link)}${queryString(query)}`)),
    previewPlan: (id, body) => post(decision(ROUTES.DECISION_PLAN, id), body),
    recordOutcome: (id, body) => post(decision(ROUTES.DECISION_OUTCOME, id), body),
    decideTogether: (id, body) => post(decision(ROUTES.DECISION_TOGETHER, id), body),
    confirmPlan: async (id, body) => withoutQueue(await post(decision(ROUTES.DECISION_ACTIONS_CONFIRM, id), body)),
    actions: async (id) => withoutQueue(await get(decision(ROUTES.DECISION_ACTIONS, id))),
    defer: (id, body) => view(post(decision(ROUTES.DECISION_DEFER, id), body)),
    resume: (id, body) => view(post(decision(ROUTES.DECISION_RESUME, id), body)),
    withdraw: (id, body) => view(post(decision(ROUTES.DECISION_WITHDRAW, id), body)),
    replace: (id, body) => view(post(decision(ROUTES.DECISION_REPLACE, id), body)),
    notADecision: (id, body) => view(post(decision(ROUTES.DECISION_NOT_A_DECISION, id), body)),
    requestRegrade: (id, body) => post(decision(ROUTES.DECISION_REGRADE, id), body),
    cancelGrading: (id, body) => view(post(decision(ROUTES.DECISION_GRADING_CANCEL, id), body)),
    changeType: (id, body) => view(post(decision(ROUTES.DECISION_TYPE, id), body)),
    // The page keeps no decisions of its own, so it has none to move.
    previewMove: () => notOnTheWeb("Moving a decision off a computer"),
    askFollowUp: () => notOnTheWeb("Asking the grader a follow-up"),
    comment: async (id, body) =>
      (await post<CommentResponse>(decision(ROUTES.DECISION_COMMENTS, id), body)).event,
    events: (query) => get(ROUTES.EVENTS, query),
    inbox: (query) => get(ROUTES.INBOX, query),
    confirmDraft: (draft, body) => post(fillRoute(ROUTES.INBOX_CONFIRM, draft), body),
    dismissDraft: async (draft, body) => (await post<DraftResponse>(fillRoute(ROUTES.INBOX_DISMISS, draft), body)).draft,
    people: async () => (await get<PeopleResponse>(ROUTES.PEOPLE)).people,
    addPerson: async (body) => (await post<PersonResponse>(ROUTES.PEOPLE, body)).person,
    removePerson: async (login) => {
      await request<Empty>("DELETE", fillRoute(ROUTES.PERSON, login));
    },
    devices: async (query = {}) => (await get<DevicesResponse>(ROUTES.DEVICES, query)).devices,
    createDevice: (body) => post(ROUTES.DEVICES, body),
    revokeDevice: async (device) => {
      await request<Empty>("DELETE", fillRoute(ROUTES.DEVICE, device));
    },
    expectations: (query) => get(ROUTES.EXPECTATIONS, query),
    expectation: async (id) => (await get<ExpectationResponse>(fillRoute(ROUTES.EXPECTATION, id))).expectation,
    fileExpectation: (body) => post(ROUTES.EXPECTATIONS, body),
    moveExpectation: async (id, body) =>
      (await post<ExpectationResponse>(fillRoute(ROUTES.EXPECTATION_MOVES, id), body)).expectation,
    traceExpectation: (id) => get(fillRoute(ROUTES.EXPECTATION_TRACE, id)),
    teams: async () => (await get<TeamsResponse>(ROUTES.TEAMS)).teams,
    putTeam: async (team, body) => (await request<TeamResponse>("PUT", fillRoute(ROUTES.TEAM, team), body)).team,
    removeTeam: async (team) => {
      await request<Empty>("DELETE", fillRoute(ROUTES.TEAM, team));
    },
    questions: (query) => get(ROUTES.QUESTIONS, query),
    question: async (id) => (await get<QuestionResponse>(fillRoute(ROUTES.QUESTION, id))).question,
    fileQuestion: (body) => post(ROUTES.QUESTIONS, body),
    moveQuestion: async (id, body) => (await post<QuestionResponse>(fillRoute(ROUTES.QUESTION_MOVES, id), body)).question,
    prepareQuestion: () => notOnTheWeb("Having an agent prepare a question as a decision"),
    expectationTasking: () => notOnTheWeb("Tasking an agent with an expectation"),
    taskExpectation: () => notOnTheWeb("Tasking an agent with an expectation"),
    roadmap: (query) => get(ROUTES.ROADMAP, query),
    epic: async (id) => (await get<EpicResponse>(fillRoute(ROUTES.EPIC, id))).epic,
    createEpic: (body) => post(ROUTES.EPICS, body),
    updateEpic: (id, body) => request("PATCH", fillRoute(ROUTES.EPIC, id), body),
    joinEpic: (id, body) => post(fillRoute(ROUTES.EPIC_ITEMS, id), body),
    leaveEpic: async (id, body) => (await post<EpicResponse>(fillRoute(ROUTES.EPIC_ITEMS_REMOVE, id), body)).epic,
    putCategory: async (category, body) =>
      (await request<CategoryResponse>("PUT", fillRoute(ROUTES.CATEGORY, category), body)).category,
    removeCategory: async (category) => {
      await request<Empty>("DELETE", fillRoute(ROUTES.CATEGORY, category));
    },
    // The page never starts a thread, and never hands in a grouping.
    groupRoadmapNow: () => notOnTheWeb("Grouping the roadmap"),
    // Asking from the page is fine: the run waits for the person's own
    // computer. The page never takes one or hands an answer in.
    askRoadmapRun: (body) => post(ROUTES.ROADMAP_RUNS, body),
    roadmapRuns: async (query) => (await get<RoadmapRunsResponse>(ROUTES.ROADMAP_RUNS, query)).scopes,
    roadmapRun: async (id) => (await get<RoadmapRunResponse>(fillRoute(ROUTES.ROADMAP_RUN, id))).run,
    stopRoadmapRun: async (id) => (await post<RoadmapRunResponse>(fillRoute(ROUTES.ROADMAP_RUN_STOP, id), {})).run,
    qaCoverage: (query) => get(ROUTES.ROADMAP_QA, query),
    nudgeSettings: () => get(ROUTES.MY_NUDGES),
    putNudgeSettings: (body) => request("PUT", ROUTES.MY_NUDGES, body),
    meetings: (query) => get(ROUTES.MEETINGS, query),
    meeting: async (id) => (await get<MeetingResponse>(fillRoute(ROUTES.MEETING, id))).meeting,
    editMeetingDraft: async (meeting, draft, body) =>
      (await request<MeetingResponse>("PUT", fillRoute(ROUTES.MEETING_DRAFT, meeting, draft), body)).meeting,
    confirmMeetingDraft: (meeting, draft, body) => post(fillRoute(ROUTES.MEETING_DRAFT_CONFIRM, meeting, draft), body),
    discardMeetingDraft: async (meeting, draft, body) =>
      (await post<MeetingResponse>(fillRoute(ROUTES.MEETING_DRAFT_DISCARD, meeting, draft), body)).meeting,
    // The meeting text is only ever on the owner's own computer, never on this page.
    bringInMeeting: () => notOnTheWeb("Bringing in a meeting"),
    meetingQueue: () => notOnTheWeb("Meetings on this computer"),
    forgetMeeting: () => notOnTheWeb("Meetings on this computer"),
    draftMeeting: () => notOnTheWeb("Meetings on this computer"),
    google: () => notOnTheWeb("Reading Google Meet"),
    googleSignIn: () => notOnTheWeb("Reading Google Meet"),
    googleSignOut: () => notOnTheWeb("Reading Google Meet"),
    setGoogleReading: () => notOnTheWeb("Reading Google Meet"),
    connection,
    setAddress: () => notOnTheWeb("Setting the service's address"),
    signIn: () => notOnTheWeb("Signing in with a device token"),
    signOut: () => notOnTheWeb("Signing out a device"),
    runnerSettings: () => notOnTheWeb("Carrying out decisions"),
    setRunnerSettings: () => notOnTheWeb("Carrying out decisions"),
    onChange: async (cb) => {
      if (!Source) return () => undefined;
      // The browser reconnects by itself and sends the last `seq` it saw as
      // Last-Event-ID, which the service reads as `after`.
      const source = new Source(`${base}${ROUTES.STREAM}`);
      const onMessage = (e: MessageEvent<string>) => {
        try {
          cb(JSON.parse(e.data) as ChangeEvent);
        } catch {
          // A message that is not a change is ignored.
        }
      };
      source.addEventListener(STREAM_EVENT_NAME, onMessage as EventListener);
      return () => {
        source.removeEventListener(STREAM_EVENT_NAME, onMessage as EventListener);
        source.close();
      };
    },
  };
}
