// The Decisions area's state: what the backend last said, refreshed on its
// change events. Components read it with `useDecisions(selector)`.
//
// Without a `DecisionsProvider` (the existing pull request tests, and any
// screen that never wires the area in) the hooks read an inert store whose
// `enabled` is false, so nothing about decisions shows.
//
// Every mutation passes the version the person was looking at, and rejects
// with a `DecisionsError`. On `version_conflict` the store reads the decision
// again and keeps one plain sentence for it in `notices`.
//
// Expectations live in the team's service only. Reading them never fails the
// rest: without the service the lists are empty and `expectationList` says
// that it is unavailable. An `expectation` change event reads again what the
// screens hold: the list, what needs the viewer, and (through
// `expectationChanges`, which the open page follows) the one that is open.
//
// Questions live in the team's service only too, and are held the same way:
// `questionList`, `needsMeQuestions`, `questions`, and `questionChanges` for
// the open page. A `question` change event reads them again.
//
// The roadmap lives in the team's service only as well: `roadmap` (every
// category with its epics, as the backend lays it out) and `epics` (the ones
// read one by one). `roadmapChanges` goes up with a `roadmap` change event
// and with every decision, question and expectation change, because what is
// in an epic's way comes from those; the Roadmap screen and an open epic's
// page read themselves again when it does. The Roadmap screen's area
// (`roadmap.area`, `setRoadmapArea`) is remembered between runs, as the
// pull request lists' filters are; the backend filters by it.
//
// Goals is the same roadmap read another way, so it is held apart: `goals`
// is every epic laid out by version (`RoadmapView.releases`), in the area the
// Roadmap screen shows, which the two screens share, and in the category
// chosen on Goals (`goals.category`, `setGoalsCategory`), when one is. Goals
// reads it again when `roadmapChanges` goes up, as the Roadmap screen does.
//
// Meetings live in the team's service only, and each is its owner's alone:
// `meetingList` (the Meetings screen), `meetingDrafts` (how many drafts wait
// for the viewer, for the sidebar), `meetings` (read one by one), and
// `meetingChanges` for the open page. A `meeting` change event reads them
// again. What is on this computer before it is drafted (`meetingQueue`) and
// Google Meet (`google`) are the desktop app's own.

import { createContext, createElement, useContext, type ReactNode } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import { toDecisionsError, type DecisionsApi, type DecisionsFeatures, type Unsubscribe } from "../api";
import type {
  ChangeTypeRequest,
  ActionView,
  Answer,
  Category,
  CategoryName,
  DecisionId,
  DecisionOption,
  DecisionView,
  DecisionsChange,
  DecisionsConnection,
  DeferUntil,
  Device,
  CreateDeviceResponse,
  BringInMeetingRequest,
  ConfirmMeetingDraftResponse,
  DraftFiling,
  DraftProposal,
  GoogleMeetStatus,
  GoogleReadingSettings,
  MeetingDraftId,
  MeetingId,
  MeetingQueueEntry,
  MeetingView,
  MoveWarnings,
  Visibility,
  EpicChange,
  EpicId,
  EpicItem,
  EpicView,
  ExpectationId,
  ExpectationView,
  IdempotencyKey,
  InboxDraft,
  JoinEpicResponse,
  Level,
  LinkId,
  LogEntry,
  MeResponse,
  Move,
  NewDecision,
  NewEpic,
  NewExpectation,
  NewLink,
  NewQuestion,
  NudgeSettingsView,
  Person,
  PlanResponse,
  PrepareQuestionRequest,
  PrepareQuestionResponse,
  ExpectationTasking,
  TaskExpectationRequest,
  TaskExpectationResponse,
  PutCategoryRequest,
  PutNudgeSettingsRequest,
  PutTeamRequest,
  QuestionId,
  QuestionMove,
  QuestionView,
  RecordOutcomeResponse,
  DecideTogetherResponse,
  TogetherStep,
  RoadmapArea,
  RoadmapView,
  RoadmapRunId,
  RoadmapRunView,
  RunScope,
  RunnerSettings,
  ScopeRuns,
  EpicQa,
  ListRoadmapRunsQuery,
  QaAsk,
  QaCoverageQuery,
  QaCoverageResponse,
  RunKind,
  Standing,
  Team,
  Trace,
} from "../types";
import { ROADMAP_AREAS } from "../types";
import { OPEN_STATUS_FILTER } from "../lib/text";

/** What the decision page says after an edit lost to someone else's. */
export const CHANGED_NOTICE = "This decision changed while you had it open, so it now shows the latest version.";

/** What the expectation page says after a move lost to someone else's. */
export const EXPECTATION_CHANGED_NOTICE = "This expectation changed while you had it open, so it now shows the latest version.";

/** The one line shown where expectations cannot be read because the team's service does not answer. */
export const EXPECTATIONS_NEED_SERVICE = "Expectations need the team's decisions service, which is not connected.";

/** What the question page says after a move lost to someone else's. */
export const QUESTION_CHANGED_NOTICE = "This question changed while you had it open, so it now shows the latest version.";

/** The one line shown where questions cannot be read because the team's service does not answer. */
export const QUESTIONS_NEED_SERVICE = "Questions need the team's decisions service, which is not connected.";

/** What a screen knows of the runs of one scope ("What's left?" about an epic or a category). */
export interface RoadmapRunsState {
  /** The latest run and the last answer, or null when nobody asked yet. */
  runs: ScopeRuns | null;
  loaded: boolean;
  /** True when the team's service did not answer: runs live there only. */
  unavailable: boolean;
  error: string | null;
}

/** How runs of one scope are kept in `roadmapRuns` and `qaRuns`: `epic:R-3`, `category:pqai`, `everything` or `everything:mobile` (as the register's `scope` column). */
export function runScopeKey(scope: RunScope): string {
  if (scope.kind === "everything") return scope.area ? `everything:${scope.area}` : "everything";
  return scope.kind === "epic" ? `epic:${scope.epic}` : `category:${scope.category}`;
}

/** The list query for the runs of `kind` about `scope`. */
function runsQuery(scope: RunScope, kind: RunKind): ListRoadmapRunsQuery {
  if (scope.kind === "epic") return { epic: scope.epic, kind };
  if (scope.kind === "category") return { category: scope.category, kind };
  return { about: "everything", kind };
}

/** What QA has shown of the epics of one scope, as core's `readQaCoverage` sent it. */
export interface QaCoverageState {
  coverage: QaCoverageResponse | null;
  loaded: boolean;
  /** True when the team's service did not answer: runs live there only. */
  unavailable: boolean;
  error: string | null;
}

/** What an epic's page says after a change lost to someone else's. */
export const EPIC_CHANGED_NOTICE = "This epic changed while you had it open, so it now shows the latest version.";

/** The one line shown where the roadmap cannot be read because the team's service does not answer. */
export const ROADMAP_NEEDS_SERVICE = "The roadmap needs the team's decisions service, which is not connected.";

/** What a meeting's page says after a change lost to someone else's. */
export const MEETING_CHANGED_NOTICE = "This meeting changed while you had it open, so it now shows the latest version.";

/** The one line shown where meetings cannot be read because the team's service does not answer. */
export const MEETINGS_NEED_SERVICE = "Meetings need the team's decisions service.";

/** How often the meetings on this computer are read again while the Meetings screen shows. */
export const MEETING_QUEUE_POLL_MS = 10_000;

/** True for a failure that means the team's service is not connected: away, not set up, or signed out. */
export function needsTheService(e: unknown): boolean {
  const code = toDecisionsError(e).code;
  return code === "unavailable" || code === "unauthorized";
}

/** The standings a trace explains, so the ones it is read for: something is wrong, or was. */
export const TRACED_STANDINGS: readonly Standing[] = ["atRisk", "late", "metLate", "notMet"];

/** The most pages of one list of expectations that are read. */
const MAX_EXPECTATION_PAGES = 5;

/** A list of something that lives only in the team's service: expectations, or questions. */
export interface TeamListState<T> {
  /** Which ones the list holds: those still open between the two, or those that are over. */
  show: "open" | "closed";
  /** Newest first, as the backend lists them. */
  items: T[];
  loading: boolean;
  loaded: boolean;
  /** True when the team's service did not answer: there is none of these without it. */
  unavailable: boolean;
  error: string | null;
}

export type ExpectationListState = TeamListState<ExpectationView>;

export type QuestionListState = TeamListState<QuestionView>;

/** The roadmap as the backend last laid it out. */
export interface RoadmapState {
  /** Which epics it holds: those still open, or those that are done or dropped. */
  show: "open" | "closed";
  /** Only the epics in this area, set or guessed; null for every area. Remembered between runs. */
  area: RoadmapArea | null;
  /** Every category with its epics, then the epics in none. null until it is read. */
  view: RoadmapView | null;
  loading: boolean;
  loaded: boolean;
  /** True when the team's service did not answer: there is no roadmap without it. */
  unavailable: boolean;
  error: string | null;
}

/** The Goals screen: every epic, laid out by version. Its area is `RoadmapState.area`. */
export interface GoalsState {
  /** Every category with its epics, the epics in none, and all of them by version (`releases`). null until it is read. */
  view: RoadmapView | null;
  /** The one category whose epics are laid out by version. null for every category. */
  category: CategoryName | null;
  loading: boolean;
  loaded: boolean;
  /** True when the team's service did not answer: there are no goals without it. */
  unavailable: boolean;
  error: string | null;
}

/** The Meetings screen's list: the viewer's own meetings. */
export interface MeetingListState {
  /** Those with drafts that wait for the viewer, or all of them. */
  show: "open" | "all";
  /** Newest first, as the backend lists them. */
  items: MeetingView[];
  loading: boolean;
  loaded: boolean;
  /** True when the team's service did not answer: there is no meeting without it. */
  unavailable: boolean;
  error: string | null;
}

/** The meetings whose text is on this computer: the desktop app's own. */
export interface MeetingQueueState {
  entries: MeetingQueueEntry[];
  loaded: boolean;
  error: string | null;
}

export interface LogFilters {
  person: string;
  project: string;
  area: string;
  /** `YYYY-MM-DD`, inclusive. */
  from: string;
  /** `YYYY-MM-DD`, inclusive. */
  to: string;
  text: string;
}

export const NO_LOG_FILTERS: LogFilters = { person: "", project: "", area: "", from: "", to: "", text: "" };

export interface LogState {
  filters: LogFilters;
  entries: LogEntry[];
  cursor: string | null;
  loading: boolean;
  loaded: boolean;
  error: string | null;
}

export type DecisionsDialog =
  | { kind: "new"; draft?: InboxDraft }
  | { kind: "settings" }
  /** New expectation. With `parent`, a sub-expectation of that one. */
  | { kind: "newExpectation"; parent?: ExpectationView }
  /** Ask a question of another person or of a team. */
  | { kind: "askQuestion" }
  /** Make an epic of the roadmap by hand. With `category`, it starts in that one. */
  | { kind: "newEpic"; category?: string }
  /** Make a category of the roadmap. With `category`, edit that one. */
  | { kind: "category"; category?: Category }
  /** Paste a meeting's transcript or notes, kept on this computer until a thread drafts it. Desktop only. */
  | { kind: "bringInMeeting" };

/**
 * Moving decisions off this Mac: what the person chose for each and how it went. It is kept here, not on the screen,
 * so that opening a decision to read it loses no choice and leaving the screen loses no result.
 */
export interface LocalMoves {
  /** Who can read each from now on. One that is not here stays on this Mac. */
  choices: Record<DecisionId, Visibility>;
  /** The one being moved now. */
  moving: DecisionId | null;
  /** The ones moved since the app started, with the id each has now. */
  moved: { from: DecisionId; to: DecisionId }[];
  /** Why a move did not finish, by id. */
  failed: Record<DecisionId, string>;
  /** Why the ones after it were not tried. */
  stopped: string | null;
}

const NO_LOCAL_MOVES: LocalMoves = { choices: {}, moving: null, moved: [], failed: {}, stopped: null };

export interface DecisionsState {
  /** False in the inert store: the area is not wired in. */
  enabled: boolean;
  mode: "app" | "web";
  features: DecisionsFeatures;
  /** The web page's "Sign in with GitHub" address; null in the app. */
  signInUrl: string | null;
  status: "loading" | "ready" | "error";
  loadError: string | null;
  connection: DecisionsConnection | null;
  me: MeResponse | null;
  /** The viewer's decisions waiting for them, in the backend's order. */
  needsMe: DecisionView[];
  /** Every open decision (draft, grading, needs you, deferred), in importance order. */
  open: DecisionView[];
  /** Decisions read one by one, by id. */
  views: Record<DecisionId, DecisionView>;
  /** Why a decision could not be read, by id. */
  missing: Record<DecisionId, string>;
  actions: Record<DecisionId, ActionView[]>;
  /** Each decision's history, oldest first. */
  history: Record<DecisionId, LogEntry[]>;
  notices: Record<DecisionId, string>;
  localMoves: LocalMoves;
  /** New inbox drafts, newest first. */
  inbox: InboxDraft[];
  runner: RunnerSettings | null;
  log: LogState;
  dialog: DecisionsDialog | null;
  /** The Expectations list. */
  expectationList: ExpectationListState;
  /** The expectations that belong above every decision for the viewer (`criticalForMe`), as the backend orders them. */
  needsMeExpectations: ExpectationView[];
  /** Expectations read one by one, by id. */
  expectations: Record<ExpectationId, ExpectationView>;
  /** Why an expectation could not be read, by id. */
  expectationMissing: Record<ExpectationId, string>;
  /** The sub-expectations of an expectation that was read, soonest date first. */
  subExpectations: Record<ExpectationId, ExpectationView[]>;
  /** Why an expectation is late or was not met, for the ones that stand so. */
  traces: Record<ExpectationId, Trace>;
  /** Why a trace could not be read, by id. */
  traceMissing: Record<ExpectationId, string>;
  expectationNotices: Record<ExpectationId, string>;
  /** Goes up with every `expectation` change event, and when the connection changes. The open page reads itself again when it does. */
  expectationChanges: number;
  /** The Questions list. */
  questionList: QuestionListState;
  /** The questions that wait on the viewer (`needsMe`), newest first. */
  needsMeQuestions: QuestionView[];
  /** Questions read one by one, by id. */
  questions: Record<QuestionId, QuestionView>;
  /** Why a question could not be read, by id. */
  questionMissing: Record<QuestionId, string>;
  questionNotices: Record<QuestionId, string>;
  /** Goes up with every `question` change event, and when the connection changes. The open page reads itself again when it does. */
  questionChanges: number;
  /** The Roadmap screen. */
  roadmap: RoadmapState;
  /** The Goals screen: the roadmap by version, in `roadmap.area`. */
  goals: GoalsState;
  /** Epics read one by one, by id. */
  epics: Record<EpicId, EpicView>;
  /** Why an epic could not be read, by id. */
  epicMissing: Record<EpicId, string>;
  epicNotices: Record<EpicId, string>;
  /**
   * Goes up with every `roadmap` change event, with every decision, question
   * and expectation change, and when the connection changes. The Roadmap
   * screen, Goals and an open epic's page read themselves again when it does.
   */
  roadmapChanges: number;
  /** "What's left?" runs a screen shows, by `runScopeKey`. */
  roadmapRuns: Record<string, RoadmapRunsState>;
  /** Goes up with every `roadmapRun` change event, and when the connection changes. The screens that show runs read them again. */
  roadmapRunChanges: number;
  /** QA runs a screen shows, by `runScopeKey`: the latest QA run of each scope, with the last answer beside it. */
  qaRuns: Record<string, RoadmapRunsState>;
  /** What QA has shown of the epics of a scope, by `runScopeKey` of the scope read (`epic:R-3`, `category:pqai`, `everything`, `everything:mobile`). */
  qaCoverage: Record<string, QaCoverageState>;
  /** What QA has shown of each epic, by epic id, from every coverage read: what a card or a line shows of one epic. */
  epicQa: Record<EpicId, EpicQa>;
  /** QA runs read by id (the run an epic's QA line names, whatever its scope), for their checks. */
  qaRunViews: Record<RoadmapRunId, RoadmapRunView>;
  /** The Meetings screen. */
  meetingList: MeetingListState;
  /** How many drafts of the viewer's meetings wait for them, for the sidebar. */
  meetingDrafts: number;
  /** Meetings read one by one, by id. */
  meetings: Record<MeetingId, MeetingView>;
  /** Why a meeting could not be read, by id. */
  meetingMissing: Record<MeetingId, string>;
  meetingNotices: Record<MeetingId, string>;
  /** Goes up with every `meeting` change event, and when the connection changes. The open page reads itself again when it does. */
  meetingChanges: number;
  /** The meetings whose text is on this computer. Desktop only. */
  meetingQueue: MeetingQueueState;
  /** How reading Google Meet goes on this computer. null until it is read. Desktop only. */
  google: GoogleMeetStatus | null;

  init(): Promise<Unsubscribe>;
  /** Reads the connection, who the viewer is, Needs me, the open decisions and the inbox again. */
  reload(): Promise<void>;
  /** Reads one decision, its actions and its history. Never rejects. */
  load(id: DecisionId): Promise<void>;
  loadLog(filters?: LogFilters): Promise<void>;
  loadMoreLog(): Promise<void>;
  loadInbox(): Promise<void>;
  loadRunner(): Promise<void>;
  setDialog(dialog: DecisionsDialog | null): void;
  dismissNotice(id: DecisionId): void;
  /** Reads the Expectations list, open or closed. Never rejects. */
  loadExpectations(show?: "open" | "closed"): Promise<void>;
  /** Reads one expectation, its sub-expectations and, when it is late or at risk, its trace. Never rejects. */
  loadExpectation(id: ExpectationId): Promise<void>;
  dismissExpectationNotice(id: ExpectationId): void;
  /** Reads the Questions list, open or closed. Never rejects. */
  loadQuestions(show?: "open" | "closed"): Promise<void>;
  /** Reads one question. Never rejects. */
  loadQuestion(id: QuestionId): Promise<void>;
  dismissQuestionNotice(id: QuestionId): void;
  /** Reads the roadmap, open or closed epics. Never rejects. */
  loadRoadmap(show?: "open" | "closed"): Promise<void>;
  /** Shows the roadmap and Goals of one area, or of every area (null): remembered, and each screen that was read is read again. Never rejects. */
  setRoadmapArea(area: RoadmapArea | null): Promise<void>;
  /** Reads Goals: every epic by version, in `roadmap.area` and `goals.category`. Never rejects. */
  loadGoals(): Promise<void>;
  /** Shows Goals of one category, or of every category (null). The screen reads again because it changed. */
  setGoalsCategory(category: CategoryName | null): void;
  /** Reads one epic, and the questions and expectations in its way, so its page can show them as rows. Never rejects. */
  loadEpic(id: EpicId): Promise<void>;
  dismissEpicNotice(id: EpicId): void;
  /** Reads the Meetings list: those with drafts that wait, or all. Never rejects. */
  loadMeetings(show?: "open" | "all"): Promise<void>;
  /** Reads one meeting. Never rejects. */
  loadMeeting(id: MeetingId): Promise<void>;
  dismissMeetingNotice(id: MeetingId): void;
  /** Reads the meetings on this computer. Never rejects. */
  loadMeetingQueue(): Promise<void>;
  /** Reads how reading Google Meet goes. Never rejects. */
  loadGoogle(): Promise<void>;

  // These reject with a `DecisionsError`.
  previewPlan(id: DecisionId, answer: Answer, note: string | null): Promise<PlanResponse>;
  /** `trustedGrading` records the answer as "Not sure, trusting AI grading"; it must then be the grader's pick. */
  recordOutcome(id: DecisionId, version: number, answer: Answer, note: string | null, trustedGrading?: boolean): Promise<RecordOutcomeResponse>;
  /** One step of deciding with colleagues, at the version the person was looking at. */
  decideTogether(id: DecisionId, version: number, step: TogetherStep): Promise<DecideTogetherResponse>;
  confirmPlan(id: DecisionId, version: number): Promise<void>;
  defer(id: DecisionId, version: number, until: DeferUntil): Promise<void>;
  resume(id: DecisionId, version: number): Promise<void>;
  withdraw(id: DecisionId, version: number, reason: string | null): Promise<void>;
  replace(id: DecisionId, version: number, by: DecisionId, reason?: string | null): Promise<void>;
  notADecision(id: DecisionId, version: number, reason: string | null): Promise<void>;
  regrade(id: DecisionId, reason: string | null): Promise<void>;
  /** Cancels the grading that waits for a computer, so that none takes it. */
  cancelGrading(id: DecisionId, reason: string | null): Promise<void>;
  /** Changes who can read a decision. Answers with it under its new id. */
  changeType(id: DecisionId, version: number, visibility: ChangeTypeRequest["visibility"]): Promise<DecisionView>;
  /** What to look at before a local decision is moved to the team's register for these readers. Sends nothing. */
  previewMove(id: DecisionId, to: Visibility): Promise<MoveWarnings>;
  /** Says who can read these local decisions from now on. Sends nothing: `moveLocal` does. */
  chooseLocal(ids: DecisionId[], to: Visibility): void;
  /**
   * Moves local decisions to the team's register one after the other, each at the version the person confirmed, and
   * keeps a result for each in `localMoves`. One that fails does not stop the others, unless the service itself does
   * not answer. Never rejects. Does nothing while another run is under way.
   */
  moveLocal(items: { id: DecisionId; version: number; to: Visibility }[]): Promise<void>;
  handTo(id: DecisionId, version: number, login: string): Promise<void>;
  addOption(id: DecisionId, version: number, option: DecisionOption): Promise<void>;
  addLink(id: DecisionId, version: number, link: NewLink): Promise<void>;
  removeLink(id: DecisionId, version: number, link: LinkId): Promise<void>;
  askFollowUp(id: DecisionId, text: string): Promise<void>;
  comment(id: DecisionId, text: string): Promise<void>;
  /** Resolves to the decision in the team register. */
  /** Files a decision; `level`, when given, is set right after (the decider's own override). */
  file(key: IdempotencyKey, filing: NewDecision, level: Level | null): Promise<DecisionView>;
  confirmDraft(draft: InboxDraft, filing: NewDecision, level: Level | null): Promise<DecisionView>;
  dismissDraft(draft: InboxDraft, reason: string): Promise<void>;
  find(text: string): Promise<DecisionView[]>;
  people(): Promise<Person[]>;
  addPerson(login: string): Promise<Person>;
  /** Says whether someone on the list is a DCG team member, who reads every restricted decision. */
  setDcg(login: string, dcg: boolean): Promise<Person>;
  /** Says whether someone on the list may agree to override a deadlock, or is the CTO. */
  setRole(login: string, role: { overrides?: boolean; cto?: boolean }): Promise<Person>;
  removePerson(login: string): Promise<void>;
  devices(): Promise<Device[]>;
  createDevice(name: string): Promise<CreateDeviceResponse>;
  revokeDevice(id: string): Promise<void>;
  setAddress(address: string | null): Promise<void>;
  /** The token goes to the backend and is not kept here. */
  signIn(token: string): Promise<void>;
  signOut(): Promise<void>;
  setRunner(settings: RunnerSettings): Promise<void>;
  /** Makes one move at the version the person was looking at. On a version conflict it reads the expectation again. */
  moveExpectation(id: ExpectationId, version: number, move: Move): Promise<ExpectationView>;
  /** Files an expectation; the viewer is who expects it. */
  fileExpectation(key: IdempotencyKey, expectation: NewExpectation): Promise<ExpectationView>;
  teams(): Promise<Team[]>;
  putTeam(name: string, request: PutTeamRequest): Promise<Team>;
  removeTeam(name: string): Promise<void>;
  /** The viewer's own Slack nudge settings, from the team's service. */
  nudgeSettings(): Promise<NudgeSettingsView>;
  /** Changes them at the version the viewer read. A version conflict rejects; the caller reads them again. */
  putNudgeSettings(request: PutNudgeSettingsRequest): Promise<NudgeSettingsView>;
  /** Makes one move at the version the person was looking at. On a version conflict it reads the question again. */
  moveQuestion(id: QuestionId, version: number, move: QuestionMove): Promise<QuestionView>;
  /** Asks a question; the viewer is who asks. */
  fileQuestion(key: IdempotencyKey, question: NewQuestion): Promise<QuestionView>;
  /** Starts one thread that prepares the question as a decision for whoever is asked. No question is asked. */
  prepareQuestion(request: PrepareQuestionRequest): Promise<PrepareQuestionResponse>;
  /** What "Task an agent" has to offer for one expectation on this computer. Desktop app only. */
  expectationTasking(id: ExpectationId): Promise<ExpectationTasking>;
  /** Starts one thread that works on an expectation of the viewer's. The thread may make the viewer's moves on it. */
  taskExpectation(request: TaskExpectationRequest): Promise<TaskExpectationResponse>;
  /** Makes an epic by hand; the viewer is who made it. */
  createEpic(key: IdempotencyKey, epic: NewEpic): Promise<EpicView>;
  /** Sets fields at the version the person was looking at. On a version conflict it reads the epic again. */
  updateEpic(id: EpicId, version: number, changes: EpicChange[]): Promise<EpicView>;
  /** Joins an item. With `move`, an issue or a pull request leaves the epic it is in. */
  joinEpic(id: EpicId, version: number, item: EpicItem, move?: boolean): Promise<JoinEpicResponse>;
  leaveEpic(id: EpicId, version: number, item: EpicItem): Promise<EpicView>;
  putCategory(name: string, request: PutCategoryRequest): Promise<Category>;
  removeCategory(name: string): Promise<void>;
  /** "Group now": this computer takes a grouping run of the roadmap. Rejects with the one sentence that says why not. */
  groupRoadmapNow(): Promise<void>;
  /** Reads the "What's left?" runs of one epic or category. Never rejects. */
  loadRoadmapRuns(scope: RunScope): Promise<void>;
  /** Reads the "What's left?" runs of every category, in one call, for the Roadmap screen. Never rejects. */
  loadCategoryRuns(): Promise<void>;
  /** "What's left?": asks for a run about an epic or a category. Rejects with the one sentence that says why not. */
  askWhatsLeft(scope: RunScope): Promise<void>;
  /** Stops a run that waits or runs. Rejects with the one sentence that says why not. */
  stopRoadmapRun(scope: RunScope, id: RoadmapRunId): Promise<void>;
  /** Reads the QA runs of one epic, category or everything. Never rejects. */
  loadQaRuns(scope: RunScope): Promise<void>;
  /** Reads the QA runs of every category, in one call, for the Roadmap's headings. Never rejects. */
  loadCategoryQaRuns(): Promise<void>;
  /** Reads what QA has shown of the epics of one epic, category or everything, and the branch a run of it would test. Never rejects. */
  loadQaCoverage(scope: RunScope): Promise<void>;
  /** "Start QA" and "Test everything": asks for a QA run with what to test. Rejects with the one sentence that says why not. */
  askQa(scope: RunScope, ask: QaAsk): Promise<void>;
  /** Stops a QA run that waits or runs. Rejects with the one sentence that says why not. */
  stopQaRun(scope: RunScope, id: RoadmapRunId): Promise<void>;
  /** Reads one QA run by id into `qaRunViews`. Never rejects. */
  loadQaRun(id: RoadmapRunId): Promise<void>;
  /** Replaces what a draft proposes, at the version the page showed. On a version conflict it reads the meeting again. */
  editMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, version: number, proposal: DraftProposal): Promise<MeetingView>;
  /** Files the record a draft proposes, as the viewer: the proposal as it stands (`filing` null) or as completed. On a version conflict it reads the meeting again. */
  confirmMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, version: number, filing: DraftFiling | null): Promise<ConfirmMeetingDraftResponse>;
  /** Throws a draft away, at the version the page showed. On a version conflict it reads the meeting again. */
  discardMeetingDraft(meeting: MeetingId, draft: MeetingDraftId, version: number): Promise<MeetingView>;
  /** Keeps pasted meeting text on this computer until a thread drafts it. */
  bringInMeeting(request: BringInMeetingRequest): Promise<MeetingQueueEntry>;
  /** Deletes a meeting's text from this computer now. */
  forgetMeeting(id: string): Promise<void>;
  /** "Draft it": a meeting read from Google Meet may be drafted now. */
  draftMeeting(id: string): Promise<void>;
  googleSignIn(): Promise<void>;
  googleSignOut(): Promise<void>;
  setGoogleReading(settings: GoogleReadingSettings): Promise<void>;
}

export type DecisionsStore = StoreApi<DecisionsState>;

const NO_FEATURES: DecisionsFeatures = {
  local: false,
  followUp: false,
  runner: false,
  connectionSettings: false,
  expectations: false,
  questions: false,
  prepareQuestion: false,
  taskExpectation: false,
  roadmap: false,
  groupRoadmap: false,
  meetings: false,
  bringInMeeting: false,
};

/** A list of the team's service that no screen has asked for yet. */
const NOT_READ = { show: "open", items: [], loading: false, loaded: false, unavailable: false, error: null } as const;
const NO_EXPECTATIONS: ExpectationListState = { ...NOT_READ, items: [] };
const NO_QUESTIONS: QuestionListState = { ...NOT_READ, items: [] };
const NO_ROADMAP: RoadmapState = { show: "open", area: null, view: null, loading: false, loaded: false, unavailable: false, error: null };
const NO_GOALS: GoalsState = { view: null, category: null, loading: false, loaded: false, unavailable: false, error: null };

/** Where the Roadmap screen's area is kept between runs, beside the app's other list filters. */
export const ROADMAP_AREA_KEY = "pr-status.roadmap-area.v1";

/** The area last chosen, or null for every area (also when storage cannot be read). */
export function loadRoadmapArea(): RoadmapArea | null {
  try {
    const saved = localStorage.getItem(ROADMAP_AREA_KEY);
    return ROADMAP_AREAS.find((area) => area === saved) ?? null;
  } catch {
    return null;
  }
}

function saveRoadmapArea(area: RoadmapArea | null): void {
  try {
    if (area) localStorage.setItem(ROADMAP_AREA_KEY, area);
    else localStorage.removeItem(ROADMAP_AREA_KEY);
  } catch {
    // Storage can be unavailable; the choice then lasts for this session only.
  }
}
const NO_MEETINGS: MeetingListState = { show: "open", items: [], loading: false, loaded: false, unavailable: false, error: null };
const NO_QUEUE: MeetingQueueState = { entries: [], loaded: false, error: null };

function replaceMeeting(list: MeetingView[], view: MeetingView): MeetingView[] {
  return list.map((v) => (v.meeting.id === view.meeting.id ? view : v));
}

/** The roadmap with `view` in place of the epic of the same id, wherever it is listed. */
function replaceEpic(roadmap: RoadmapView | null, view: EpicView): RoadmapView | null {
  if (!roadmap) return roadmap;
  const swap = (list: EpicView[]) => list.map((v) => (v.epic.id === view.epic.id ? view : v));
  return {
    ...roadmap,
    categories: roadmap.categories.map((c) => ({ ...c, epics: swap(c.epics) })),
    uncategorized: swap(roadmap.uncategorized),
  };
}

function replaceQuestion(list: QuestionView[], view: QuestionView): QuestionView[] {
  return list.map((v) => (v.question.id === view.question.id ? view : v));
}

/** Every page of one list of the team's service, up to `MAX_EXPECTATION_PAGES` pages. */
async function everyPage<T>(read: (cursor: string | null) => Promise<{ items: T[]; nextCursor: string | null }>): Promise<T[]> {
  const items: T[] = [];
  let cursor: string | null = null;
  for (let page = 0; page < MAX_EXPECTATION_PAGES; page++) {
    const answer = await read(cursor);
    items.push(...answer.items);
    cursor = answer.nextCursor;
    if (!cursor) break;
  }
  return items;
}

/**
 * Reads one list of the team's service again, open or closed. Another list
 * than the one shown starts empty; the same one keeps its rows meanwhile. An
 * answer to an earlier read (`latest` says so) is dropped. Never rejects:
 * without the service the list is empty and says that it is unavailable.
 */
async function readTeamList<T>(
  before: TeamListState<T>,
  show: "open" | "closed",
  put: (list: TeamListState<T>) => void,
  latest: () => boolean,
  read: () => Promise<T[]>,
): Promise<void> {
  put({ ...before, show, items: show === before.show ? before.items : [], loading: true });
  let items: T[] = [];
  let away = false;
  let error: string | null = null;
  try {
    items = await read();
  } catch (e) {
    away = needsTheService(e);
    if (!away) error = toDecisionsError(e).message;
  }
  if (latest()) put({ show, items, loading: false, loaded: true, unavailable: away, error });
}

function replaceExpectation(list: ExpectationView[], view: ExpectationView): ExpectationView[] {
  return list.some((v) => v.expectation.id === view.expectation.id)
    ? list.map((v) => (v.expectation.id === view.expectation.id ? view : v))
    : list;
}

function replaceIn(list: DecisionView[], view: DecisionView): DecisionView[] {
  return list.some((v) => v.decision.id === view.decision.id)
    ? list.map((v) => (v.decision.id === view.decision.id ? view : v))
    : list;
}

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

/** A day as an RFC 3339 time: the start of `from`, or the end of `to`, in local time. */
export function dayBound(day: string, end: boolean): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) return null;
  const [y, m, d] = day.split("-").map(Number);
  const t = new Date(y, m - 1, end ? d + 1 : d);
  return Number.isNaN(t.getTime()) ? null : t.toISOString();
}

export interface DecisionsStoreOptions {
  mode?: "app" | "web";
}

export function createDecisionsStore(api: DecisionsApi, options: DecisionsStoreOptions = {}): DecisionsStore {
  return createStore<DecisionsState>()((set, get) => {
    let listsInFlight: Promise<void> | null = null;
    let listsAgain = false;

    /** Every open decision, in importance order. The local ones come last, so a single page could cut them off. */
    const allOpen = () => everyPage((cursor) => api.list({ status: OPEN_STATUS_FILTER, order: "importance", cursor, limit: 200 }));

    /** Reads Needs me and the open decisions again; calls that overlap run once more after. */
    const refreshLists = async (): Promise<void> => {
      if (listsInFlight) {
        listsAgain = true;
        return listsInFlight;
      }
      listsInFlight = (async () => {
        do {
          listsAgain = false;
          try {
            const [needsMe, open] = await Promise.all([
              api.needsMe(),
              allOpen(),
            ]);
            set({ needsMe, open });
          } catch {
            // Keep what is shown; the next change or reload tries again.
          }
        } while (listsAgain);
      })();
      try {
        await listsInFlight;
      } finally {
        listsInFlight = null;
      }
    };

    /** Shows a decision the backend just answered with, everywhere it is listed. */
    const accept = (view: DecisionView) => {
      const id = view.decision.id;
      const s = get();
      set({
        views: { ...s.views, [id]: view },
        missing: without(s.missing, id),
        needsMe: replaceIn(s.needsMe, view),
        open: replaceIn(s.open, view),
      });
      void refreshLists();
    };

    /** Forgets a decision that is no longer there under this id. */
    const letGo = (id: DecisionId) => {
      const s = get();
      const others = (views: DecisionView[]) => views.filter((v) => v.decision.id !== id);
      set({ views: without(s.views, id), history: without(s.history, id), needsMe: others(s.needsMe), open: others(s.open) });
    };

    const versionOf = (id: DecisionId, version: number) => version ?? get().views[id]?.decision.version;

    /** Runs an edit of one decision: on a version conflict, says so and reads it again. */
    const edit = async <T>(id: DecisionId, run: () => Promise<T>): Promise<T> => {
      try {
        const result = await run();
        set({ notices: without(get().notices, id) });
        return result;
      } catch (e) {
        const error = toDecisionsError(e);
        if (error.code === "version_conflict") {
          set({ notices: { ...get().notices, [id]: CHANGED_NOTICE } });
          await get().load(id);
        }
        throw error;
      }
    };

    const loadHistory = async (id: DecisionId) => {
      try {
        const page = await api.events({ decision: id, limit: 200 });
        set({ history: { ...get().history, [id]: [...page.items].reverse() } });
      } catch {
        // The page shows the decision without its history.
      }
    };

    const loadActions = async (id: DecisionId) => {
      try {
        set({ actions: { ...get().actions, [id]: await api.actions(id) } });
      } catch {
        // The page shows the outcome without the actions' states.
      }
    };

    /** Every page of one list of expectations, up to a few pages. */
    const allExpectations = (query: { show: "open" | "closed" | "all"; involves?: string; parent?: ExpectationId }) =>
      everyPage((cursor) => api.expectations({ ...query, cursor, limit: 200 }));

    /**
     * Makes the reader of what needs the viewer in one list of the team's
     * service. An answer to an earlier read is dropped. Away or signed out,
     * nothing of the team's can need anyone; any other failure keeps what is
     * shown.
     */
    const needsMeReader = <T>(read: (me: string) => Promise<T[]>, put: (items: T[]) => void) => {
      let latest = 0;
      return async (): Promise<void> => {
        const me = get().me?.login;
        if (!me) return;
        const run = ++latest;
        try {
          const items = await read(me);
          if (run === latest) put(items);
        } catch (e) {
          if (run === latest && needsTheService(e)) put([]);
        }
      };
    };
    /** Reads the expectations that need the viewer. */
    const loadNeedsMeExpectations = needsMeReader(
      // Everything that can need the viewer is open and is theirs on one side or the other.
      async (me) => (await allExpectations({ show: "open", involves: me })).filter((v) => v.criticalForMe),
      (needsMeExpectations) => set({ needsMeExpectations }),
    );

    let listRun = 0;
    /** The latest read of each expectation: an answer to an earlier one is dropped. */
    const pageRuns = new Map<ExpectationId, number>();

    /** Reads again what the screens hold of expectations. */
    const refreshExpectations = () => {
      if (!get().features.expectations) return;
      void loadNeedsMeExpectations();
      if (get().expectationList.loaded) void get().loadExpectations();
    };

    /** Shows an expectation the backend just answered with, everywhere it is listed. */
    const acceptExpectation = (view: ExpectationView) => {
      const id = view.expectation.id;
      const s = get();
      set({
        expectations: { ...s.expectations, [id]: view },
        expectationMissing: without(s.expectationMissing, id),
        expectationList: { ...s.expectationList, items: replaceExpectation(s.expectationList.items, view) },
        needsMeExpectations: replaceExpectation(s.needsMeExpectations, view).filter((v) => v.criticalForMe),
      });
    };

    /** Every page of one list of questions, up to a few pages. */
    const allQuestions = (query: { show: "open" | "closed"; waitsOn?: string }) =>
      everyPage((cursor) => api.questions({ ...query, cursor, limit: 200 }));

    /** Reads the questions that wait on the viewer. Whatever waits on them is open. */
    const loadNeedsMeQuestions = needsMeReader(
      async (me) => (await allQuestions({ show: "open", waitsOn: me })).filter((v) => v.needsMe),
      (needsMeQuestions) => set({ needsMeQuestions }),
    );

    let questionListRun = 0;
    /** The latest read of each question: an answer to an earlier one is dropped. */
    const questionRuns = new Map<QuestionId, number>();

    /** Reads again what the screens hold of questions. */
    const refreshQuestions = () => {
      if (!get().features.questions) return;
      void loadNeedsMeQuestions();
      if (get().questionList.loaded) void get().loadQuestions();
    };

    /** Shows a question the backend just answered with, everywhere it is listed. */
    const acceptQuestion = (view: QuestionView) => {
      const id = view.question.id;
      const s = get();
      set({
        questions: { ...s.questions, [id]: view },
        questionMissing: without(s.questionMissing, id),
        questionList: { ...s.questionList, items: replaceQuestion(s.questionList.items, view) },
        needsMeQuestions: replaceQuestion(s.needsMeQuestions, view).filter((v) => v.needsMe),
      });
    };

    let roadmapRun = 0;
    /** The latest read of each scope's runs: an answer to an older one is dropped. */
    const runsReads = new Map<string, number>();
    let categoryRunsRead = 0;
    let categoryRunsPending: Promise<void> | null = null;
    /** `roadmapRunChanges` when the categories' runs were last asked for: a change after it reads them again. */
    let categoryRunsAt = -1;
    const qaRunsReads = new Map<string, number>();
    let categoryQaRunsRead = 0;
    let categoryQaRunsPending: Promise<void> | null = null;
    const qaCoverageReads = new Map<string, number>();
    let goalsRun = 0;
    /** The latest read of each epic: an answer to an earlier one is dropped. */
    const epicRuns = new Map<EpicId, number>();

    /** Shows an epic the backend just answered with, everywhere it is listed. */
    const acceptEpic = (view: EpicView) => {
      const id = view.epic.id;
      const s = get();
      set({
        epics: { ...s.epics, [id]: view },
        epicMissing: without(s.epicMissing, id),
        roadmap: { ...s.roadmap, view: replaceEpic(s.roadmap.view, view) },
        goals: { ...s.goals, view: replaceEpic(s.goals.view, view) },
      });
    };

    /** Runs a change of one epic: on a version conflict, says so and reads it again. */
    const editEpic = async <T>(id: EpicId, run: () => Promise<T>): Promise<T> => {
      try {
        const result = await run();
        set({ epicNotices: without(get().epicNotices, id) });
        return result;
      } catch (e) {
        const error = toDecisionsError(e);
        if (error.code === "version_conflict") {
          set({ epicNotices: { ...get().epicNotices, [id]: EPIC_CHANGED_NOTICE } });
          await get().loadEpic(id);
        }
        throw error;
      }
    };

    /** Reads the roadmap again when a screen has read it: an epic may have moved between its sections, or to another version. */
    const refreshRoadmap = () => {
      if (get().roadmap.loaded) void get().loadRoadmap();
      if (get().goals.loaded) void get().loadGoals();
    };

    /** The screens that show the roadmap read it again: what is in an epic's way may be different now. */
    const roadmapChanged = () => {
      if (get().features.roadmap) set({ roadmapChanges: get().roadmapChanges + 1 });
    };

    let meetingListRun = 0;
    /** The latest read of each meeting: an answer to an earlier one is dropped. */
    const meetingRuns = new Map<MeetingId, number>();
    let meetingDraftsRun = 0;

    /** Reads how many drafts wait for the viewer, over every one of their meetings that has one. */
    const loadMeetingDrafts = async () => {
      if (!get().features.meetings) return;
      const run = ++meetingDraftsRun;
      try {
        const open = await everyPage((cursor) => api.meetings({ show: "open", cursor, limit: 200 }));
        if (run === meetingDraftsRun) set({ meetingDrafts: open.reduce((n, v) => n + v.newDrafts, 0) });
      } catch (e) {
        // Away or signed out, nothing waits; any other failure keeps what is shown.
        if (run === meetingDraftsRun && needsTheService(e)) set({ meetingDrafts: 0 });
      }
    };

    /** Reads again what the screens hold of meetings. */
    const refreshMeetings = () => {
      if (!get().features.meetings) return;
      void loadMeetingDrafts();
      if (get().meetingList.loaded) void get().loadMeetings();
    };

    /** Shows a meeting the backend just answered with, everywhere it is listed. */
    const acceptMeeting = (view: MeetingView) => {
      const id = view.meeting.id;
      const s = get();
      set({
        meetings: { ...s.meetings, [id]: view },
        meetingMissing: without(s.meetingMissing, id),
        meetingList: { ...s.meetingList, items: replaceMeeting(s.meetingList.items, view) },
      });
    };

    /** Runs a change of one meeting's draft: on a version conflict, says so and reads the meeting again. */
    const editMeeting = async <T>(id: MeetingId, run: () => Promise<T>): Promise<T> => {
      try {
        const result = await run();
        set({ meetingNotices: without(get().meetingNotices, id) });
        return result;
      } catch (e) {
        const error = toDecisionsError(e);
        if (error.code === "version_conflict") {
          set({ meetingNotices: { ...get().meetingNotices, [id]: MEETING_CHANGED_NOTICE } });
          await get().loadMeeting(id);
        }
        throw error;
      }
    };

    const onChange = (change: DecisionsChange) => {
      if (change.subject === "connection") {
        // An open expectation, question, epic or meeting reads itself again too: the service may be back, or gone.
        set({
          connection: change.connection,
          expectationChanges: get().expectationChanges + 1,
          questionChanges: get().questionChanges + 1,
          meetingChanges: get().meetingChanges + 1,
          roadmapRunChanges: get().roadmapRunChanges + 1,
        });
        roadmapChanged();
        void get().reload();
        return;
      }
      if (change.subject === "roadmap") {
        roadmapChanged();
        return;
      }
      if (change.subject === "roadmapRun") {
        if (get().features.roadmap) set({ roadmapRunChanges: get().roadmapRunChanges + 1 });
        return;
      }
      if (change.subject === "meeting") {
        set({ meetingChanges: get().meetingChanges + 1 });
        refreshMeetings();
        return;
      }
      if (change.subject === "question") {
        set({ questionChanges: get().questionChanges + 1 });
        refreshQuestions();
        roadmapChanged();
        return;
      }
      if (change.subject === "inbox") {
        void get().loadInbox();
        return;
      }
      if (change.subject === "expectation") {
        set({ expectationChanges: get().expectationChanges + 1 });
        refreshExpectations();
        roadmapChanged();
        return;
      }
      roadmapChanged();
      const id = change.decision;
      if (get().views[id]) void get().load(id);
      void refreshLists();
      if (get().log.loaded && change.change === "decided") void get().loadLog();
    };

    const logQuery = (filters: LogFilters, cursor: string | null) => ({
      kind: "decided" as const,
      person: filters.person.trim().replace(/^@/, "") || null,
      project: filters.project.trim() || null,
      area: filters.area.trim() || null,
      text: filters.text.trim() || null,
      from: dayBound(filters.from, false),
      to: dayBound(filters.to, true),
      cursor,
      limit: 50,
    });
    /** The backend may not know `area` yet: the rows are filtered here too. */
    const byArea = (entries: LogEntry[], area: string) =>
      area.trim() ? entries.filter((e) => (e.area ?? "").toLowerCase() === area.trim().toLowerCase()) : entries;

    return {
      enabled: true,
      mode: options.mode ?? "app",
      features: api.features,
      signInUrl: api.signInUrl,
      status: "loading",
      loadError: null,
      connection: null,
      me: null,
      needsMe: [],
      open: [],
      views: {},
      missing: {},
      actions: {},
      history: {},
      notices: {},
      localMoves: NO_LOCAL_MOVES,
      inbox: [],
      runner: null,
      log: { filters: NO_LOG_FILTERS, entries: [], cursor: null, loading: false, loaded: false, error: null },
      dialog: null,
      expectationList: NO_EXPECTATIONS,
      needsMeExpectations: [],
      expectations: {},
      expectationMissing: {},
      subExpectations: {},
      traces: {},
      traceMissing: {},
      expectationNotices: {},
      expectationChanges: 0,
      questionList: NO_QUESTIONS,
      needsMeQuestions: [],
      questions: {},
      questionMissing: {},
      questionNotices: {},
      questionChanges: 0,
      roadmap: { ...NO_ROADMAP, area: loadRoadmapArea() },
      goals: NO_GOALS,
      epics: {},
      epicMissing: {},
      epicNotices: {},
      roadmapChanges: 0,
      roadmapRuns: {},
      roadmapRunChanges: 0,
      qaRuns: {},
      qaCoverage: {},
      epicQa: {},
      qaRunViews: {},
      meetingList: NO_MEETINGS,
      meetingDrafts: 0,
      meetings: {},
      meetingMissing: {},
      meetingNotices: {},
      meetingChanges: 0,
      meetingQueue: NO_QUEUE,
      google: null,

      async init() {
        const unsubscribe = await api.onChange(onChange);
        await get().reload();
        return unsubscribe;
      },

      async reload() {
        const connection = await api.connection().catch(() => null);
        set({ connection });
        try {
          const me = await api.whoAmI();
          const [needsMe, open] = await Promise.all([
            api.needsMe(),
            allOpen(),
          ]);
          set({ me, needsMe, open, status: "ready", loadError: null });
        } catch (e) {
          const error = toDecisionsError(e);
          if (error.code === "unauthorized" && connection?.state !== "signedOut") {
            set({ connection: { address: connection?.address ?? null, state: "signedOut", login: null, message: error.message } });
          }
          set({ status: "error", loadError: error.message });
          return;
        }
        void get().loadInbox();
        if (get().features.runner) void get().loadRunner();
        refreshExpectations();
        refreshQuestions();
        refreshMeetings();
      },

      async load(id) {
        try {
          const view = await api.read(id);
          set({ views: { ...get().views, [id]: view }, missing: without(get().missing, id) });
        } catch (e) {
          const error = toDecisionsError(e);
          // Made restricted, or taken away: what was read before is not shown any longer.
          if (error.code === "not_found") letGo(id);
          set({ missing: { ...get().missing, [id]: error.message } });
          return;
        }
        await Promise.all([loadActions(id), loadHistory(id)]);
      },

      async loadLog(filters) {
        const f = filters ?? get().log.filters;
        set({ log: { ...get().log, filters: f, loading: true, error: null } });
        try {
          const page = await api.events(logQuery(f, null));
          if (get().log.filters !== f) return;
          set({ log: { filters: f, entries: byArea(page.items, f.area), cursor: page.nextCursor, loading: false, loaded: true, error: null } });
        } catch (e) {
          if (get().log.filters !== f) return;
          set({ log: { ...get().log, loading: false, loaded: true, error: toDecisionsError(e).message } });
        }
      },

      async loadMoreLog() {
        const log = get().log;
        if (!log.cursor || log.loading) return;
        set({ log: { ...log, loading: true, error: null } });
        try {
          const page = await api.events(logQuery(log.filters, log.cursor));
          const now = get().log;
          if (now.filters !== log.filters) return;
          set({ log: { ...now, entries: [...now.entries, ...byArea(page.items, log.filters.area)], cursor: page.nextCursor, loading: false } });
        } catch (e) {
          set({ log: { ...get().log, loading: false, error: toDecisionsError(e).message } });
        }
      },

      async loadInbox() {
        try {
          const page = await api.inbox({ state: "new", limit: 200 });
          set({ inbox: page.items });
        } catch {
          // Keep what is shown.
        }
      },

      async loadRunner() {
        try {
          set({ runner: await api.runnerSettings() });
        } catch {
          set({ runner: null });
        }
      },

      setDialog: (dialog) => set({ dialog }),
      dismissNotice: (id) => set({ notices: without(get().notices, id) }),

      loadExpectations(show) {
        const before = get().expectationList;
        const wanted = show ?? before.show;
        const run = ++listRun;
        return readTeamList(
          before,
          wanted,
          (expectationList) => set({ expectationList }),
          () => run === listRun,
          () => allExpectations({ show: wanted }),
        );
      },

      async loadExpectation(id) {
        const run = (pageRuns.get(id) ?? 0) + 1;
        pageRuns.set(id, run);
        const stale = () => pageRuns.get(id) !== run;
        let view: ExpectationView;
        try {
          view = await api.expectation(id);
        } catch (e) {
          if (stale()) return;
          const message = needsTheService(e) ? EXPECTATIONS_NEED_SERVICE : toDecisionsError(e).message;
          set({ expectationMissing: { ...get().expectationMissing, [id]: message } });
          return;
        }
        if (stale()) return;
        acceptExpectation(view);
        const traced = TRACED_STANDINGS.includes(view.standing);
        const [subs, trace] = await Promise.all([
          view.subExpectations.length > 0 ? allExpectations({ show: "all", parent: id }).catch(() => null) : Promise.resolve([]),
          traced ? api.traceExpectation(id).catch((e: unknown) => toDecisionsError(e)) : Promise.resolve(null),
        ]);
        if (stale()) return;
        // Sub-expectations that could not be read keep the rows that are shown.
        if (subs) {
          const order = view.subExpectations;
          const sorted = [...subs].sort((a, b) => order.indexOf(a.expectation.id) - order.indexOf(b.expectation.id));
          set({ subExpectations: { ...get().subExpectations, [id]: sorted } });
        }
        // A trace that is no longer due goes away; one that could not be read says why.
        if (trace == null) set({ traces: without(get().traces, id), traceMissing: without(get().traceMissing, id) });
        else if (trace instanceof Error) set({ traceMissing: { ...get().traceMissing, [id]: needsTheService(trace) ? EXPECTATIONS_NEED_SERVICE : trace.message } });
        else set({ traces: { ...get().traces, [id]: trace }, traceMissing: without(get().traceMissing, id) });
      },

      dismissExpectationNotice: (id) => set({ expectationNotices: without(get().expectationNotices, id) }),

      loadQuestions(show) {
        const before = get().questionList;
        const wanted = show ?? before.show;
        const run = ++questionListRun;
        return readTeamList(
          before,
          wanted,
          (questionList) => set({ questionList }),
          () => run === questionListRun,
          () => allQuestions({ show: wanted }),
        );
      },

      async loadQuestion(id) {
        const run = (questionRuns.get(id) ?? 0) + 1;
        questionRuns.set(id, run);
        try {
          const view = await api.question(id);
          if (questionRuns.get(id) === run) acceptQuestion(view);
        } catch (e) {
          if (questionRuns.get(id) !== run) return;
          const message = needsTheService(e) ? QUESTIONS_NEED_SERVICE : toDecisionsError(e).message;
          set({ questionMissing: { ...get().questionMissing, [id]: message } });
        }
      },

      dismissQuestionNotice: (id) => set({ questionNotices: without(get().questionNotices, id) }),

      async loadRoadmap(show) {
        const before = get().roadmap;
        const wanted = show ?? before.show;
        const run = ++roadmapRun;
        // The other half starts empty; the same one keeps what it shows meanwhile.
        set({ roadmap: { ...before, show: wanted, view: wanted === before.show ? before.view : null, loading: true } });
        const area = get().roadmap.area;
        let view: RoadmapView | null = null;
        let away = false;
        let error: string | null = null;
        try {
          view = await api.roadmap(area ? { show: wanted, area } : { show: wanted });
        } catch (e) {
          away = needsTheService(e);
          if (!away) error = toDecisionsError(e).message;
        }
        if (run === roadmapRun) set({ roadmap: { show: wanted, area, view, loading: false, loaded: true, unavailable: away, error } });
      },

      async setRoadmapArea(area) {
        saveRoadmapArea(area);
        const { roadmap, goals } = get();
        const same = area === roadmap.area;
        // Another area's view is another list: it starts empty. Nothing is read here: the screen on view reads
        // again because its area changed, and a screen that is not on view reads when it next opens.
        set({ roadmap: { ...roadmap, area, view: same ? roadmap.view : null }, goals: { ...goals, view: same ? goals.view : null } });
      },

      async loadGoals() {
        const run = ++goalsRun;
        set({ goals: { ...get().goals, loading: true } });
        const area = get().roadmap.area;
        const category = get().goals.category;
        let view: RoadmapView | null = null;
        let away = false;
        let error: string | null = null;
        try {
          view = await api.roadmap({ show: "all", releases: true, ...(area ? { area } : {}), ...(category ? { category } : {}) });
        } catch (e) {
          away = needsTheService(e);
          if (!away) error = toDecisionsError(e).message;
        }
        // The category chosen meanwhile is kept: only what was read is replaced.
        if (run === goalsRun) set({ goals: { view, category: get().goals.category, loading: false, loaded: true, unavailable: away, error } });
      },

      setGoalsCategory(category) {
        const goals = get().goals;
        // The versions shown are another category's until it is read again: the view stays, so the screen does not blink.
        if (category !== goals.category) set({ goals: { ...goals, category } });
      },

      async loadEpic(id) {
        const run = (epicRuns.get(id) ?? 0) + 1;
        epicRuns.set(id, run);
        const stale = () => epicRuns.get(id) !== run;
        let view: EpicView;
        try {
          view = await api.epic(id);
        } catch (e) {
          if (stale()) return;
          const message = needsTheService(e) ? ROADMAP_NEEDS_SERVICE : toDecisionsError(e).message;
          set({ epicMissing: { ...get().epicMissing, [id]: message } });
          return;
        }
        if (stale()) return;
        acceptEpic(view);
        // What is in its way is shown as rows: read the ones the lists do not hold.
        const open = get().open;
        await Promise.all([
          ...view.inTheWay.decisions.filter((d) => !open.some((v) => v.decision.id === d) && !get().views[d]).map((d) => get().load(d)),
          ...view.inTheWay.questions.map((q) => get().loadQuestion(q)),
          ...view.inTheWay.expectations.map(async (e) => {
            try {
              acceptExpectation(await api.expectation(e));
            } catch {
              // The page shows its id without the row.
            }
          }),
        ]);
      },

      dismissEpicNotice: (id) => set({ epicNotices: without(get().epicNotices, id) }),

      async loadMeetings(show) {
        const before = get().meetingList;
        const wanted = show ?? before.show;
        const run = ++meetingListRun;
        // The other list starts empty; the same one keeps its rows meanwhile.
        set({ meetingList: { ...before, show: wanted, items: wanted === before.show ? before.items : [], loading: true } });
        let items: MeetingView[] = [];
        let away = false;
        let error: string | null = null;
        try {
          items = await everyPage((cursor) => api.meetings({ show: wanted, cursor, limit: 200 }));
        } catch (e) {
          away = needsTheService(e);
          if (!away) error = toDecisionsError(e).message;
        }
        if (run === meetingListRun) set({ meetingList: { show: wanted, items, loading: false, loaded: true, unavailable: away, error } });
      },

      async loadMeeting(id) {
        const run = (meetingRuns.get(id) ?? 0) + 1;
        meetingRuns.set(id, run);
        try {
          const view = await api.meeting(id);
          if (meetingRuns.get(id) === run) acceptMeeting(view);
        } catch (e) {
          if (meetingRuns.get(id) !== run) return;
          const message = needsTheService(e) ? MEETINGS_NEED_SERVICE : toDecisionsError(e).message;
          set({ meetingMissing: { ...get().meetingMissing, [id]: message } });
        }
      },

      dismissMeetingNotice: (id) => set({ meetingNotices: without(get().meetingNotices, id) }),

      async loadMeetingQueue() {
        try {
          set({ meetingQueue: { entries: await api.meetingQueue(), loaded: true, error: null } });
        } catch (e) {
          set({ meetingQueue: { ...get().meetingQueue, loaded: true, error: toDecisionsError(e).message } });
        }
      },

      async loadGoogle() {
        try {
          set({ google: await api.google() });
        } catch (e) {
          const message = toDecisionsError(e).message;
          set({
            google: { state: "unavailable", email: null, notes: false, reading: { organized: false, series: [] }, lastReadAt: null, message, signInKept: false },
          });
        }
      },

      previewPlan: (id, answer, note) => api.previewPlan(id, { answer, note }),

      async recordOutcome(id, version, answer, note, trustedGrading = false) {
        // Sent only when asked for, so every other answer is the request it always was.
        const trust = trustedGrading ? { trustedGrading: true } : {};
        const result = await edit(id, () => api.recordOutcome(id, { expectedVersion: versionOf(id, version), answer, note, ...trust }));
        accept(result.decision);
        set({ actions: { ...get().actions, [id]: result.actions.map((action) => ({ action, queuedReason: null })) } });
        void loadHistory(id);
        return result;
      },

      async decideTogether(id, version, step) {
        const result = await edit(id, () => api.decideTogether(id, { expectedVersion: versionOf(id, version), ...step }));
        accept(result.decision);
        if (step.step === "makeFinal") {
          set({ actions: { ...get().actions, [id]: result.actions.map((action) => ({ action, queuedReason: null })) } });
        }
        void loadHistory(id);
        return result;
      },

      async confirmPlan(id, version) {
        const actions = await edit(id, () => api.confirmPlan(id, { expectedVersion: versionOf(id, version) }));
        set({ actions: { ...get().actions, [id]: actions } });
        void get().load(id);
      },

      async defer(id, version, until) {
        accept(await edit(id, () => api.defer(id, { expectedVersion: version, until })));
        void loadHistory(id);
      },
      async resume(id, version) {
        accept(await edit(id, () => api.resume(id, { expectedVersion: version })));
        void loadHistory(id);
      },
      async withdraw(id, version, reason) {
        accept(await edit(id, () => api.withdraw(id, { expectedVersion: version, reason })));
        void loadHistory(id);
      },
      async replace(id, version, by, reason) {
        accept(await edit(id, () => api.replace(id, { expectedVersion: version, by, ...(reason ? { reason } : {}) })));
        void loadHistory(id);
      },
      async notADecision(id, version, reason) {
        accept(await edit(id, () => api.notADecision(id, { expectedVersion: version, reason })));
        void loadHistory(id);
      },
      async regrade(id, reason) {
        const result = await edit(id, () => api.requestRegrade(id, { reason }));
        accept(result.decision);
        void loadHistory(id);
      },
      async changeType(id, version, visibility) {
        const changed = await edit(id, () => api.changeType(id, { expectedVersion: version, visibility }));
        if (id.startsWith("L-") === changed.decision.id.startsWith("L-")) {
          // The same decision under another letter: the old id is let go, so that no screen shows both.
          letGo(id);
        } else {
          // Moved. The one it was stays, closed, and says where it went.
          void get().load(id);
        }
        accept(changed);
        void loadHistory(changed.decision.id);
        return changed;
      },
      previewMove: (id, to) => api.previewMove(id, to),
      chooseLocal(ids, to) {
        const moves = get().localMoves;
        set({ localMoves: { ...moves, choices: { ...moves.choices, ...Object.fromEntries(ids.map((id) => [id, to])) } } });
      },
      async moveLocal(items) {
        if (get().localMoves.moving !== null) return;
        const put = (change: Partial<LocalMoves>) => set({ localMoves: { ...get().localMoves, ...change } });
        put({ failed: {}, stopped: null });
        for (const [i, { id, version, to }] of items.entries()) {
          put({ moving: id });
          try {
            const there = await get().changeType(id, version, to);
            const { moved, choices } = get().localMoves;
            put({ moved: [...moved, { from: id, to: there.decision.id }], choices: without(choices, id) });
          } catch (e) {
            const error = toDecisionsError(e);
            put({ failed: { ...get().localMoves.failed, [id]: error.code === "version_conflict" ? CHANGED_NOTICE : error.message } });
            // Every one after it would fail the same way.
            if (needsTheService(e) || error.code === "rate_limited") {
              const left = items.length - i - 1;
              if (left > 0) put({ stopped: `Stopped at ${id}. ${left === 1 ? "1 decision was" : `${left} decisions were`} not tried, and what you chose is kept.` });
              break;
            }
          }
        }
        put({ moving: null });
      },

      async cancelGrading(id, reason) {
        accept(await edit(id, () => api.cancelGrading(id, { reason })));
        // The page reads "a grading waits" from the history, so it is read
        // again before this is done.
        await loadHistory(id);
      },
      async handTo(id, version, login) {
        accept(await edit(id, () => api.update(id, { expectedVersion: version, changes: [{ field: "decider", value: login.trim().replace(/^@/, "") }] })));
        void loadHistory(id);
      },
      async addOption(id, version, option) {
        accept(await edit(id, () => api.addOption(id, { expectedVersion: version, option })));
        void loadHistory(id);
      },
      async addLink(id, version, link) {
        const result = await edit(id, () => api.addLink(id, { expectedVersion: version, link }));
        accept(result.decision);
        void loadHistory(id);
      },
      async removeLink(id, version, link) {
        accept(await edit(id, () => api.removeLink(id, link, { expectedVersion: version })));
        void loadHistory(id);
      },
      async askFollowUp(id, text) {
        await api.askFollowUp(id, { text });
        // The question is on the decision's history now.
        void loadHistory(id);
      },
      async comment(id, text) {
        const event = await api.comment(id, { text });
        const view = get().views[id];
        const entry: LogEntry = {
          event,
          question: view?.decision.question ?? "",
          project: view?.decision.project ?? null,
          area: view?.decision.area ?? null,
        };
        const history = get().history[id] ?? [];
        if (!history.some((h) => h.event.id === event.id)) set({ history: { ...get().history, [id]: [...history, entry] } });
      },

      async file(key, filing, level) {
        const result = await api.file({ key, filing, thread: null });
        let view = result.decision;
        if (level && !result.alreadyExisted) {
          view = await api.update(view.decision.id, { expectedVersion: view.decision.version, changes: [{ field: "level", value: level }] });
        }
        accept(view);
        return view;
      },
      async confirmDraft(draft, filing, level) {
        const result = await api.confirmDraft(draft.id, { filing });
        let view = result.decision;
        if (level) {
          view = await api.update(view.decision.id, { expectedVersion: view.decision.version, changes: [{ field: "level", value: level }] });
        }
        set({ inbox: get().inbox.filter((d) => d.id !== draft.id) });
        accept(view);
        return view;
      },
      async dismissDraft(draft, reason) {
        const before = get().inbox;
        // Safe to show at once: on a failure the draft comes back.
        set({ inbox: before.filter((d) => d.id !== draft.id) });
        try {
          await api.dismissDraft(draft.id, { reason });
        } catch (e) {
          set({ inbox: get().inbox.some((d) => d.id === draft.id) ? get().inbox : before });
          throw toDecisionsError(e);
        }
      },
      find: (text) => api.find({ text, limit: 5, includeClosed: true }),

      people: () => api.people(),
      addPerson: (login) => api.addPerson({ login: login.trim().replace(/^@/, "") }),
      setDcg: (login, dcg) => api.addPerson({ login, dcg }),
      setRole: (login, role) => api.addPerson({ login, ...role }),
      removePerson: (login) => api.removePerson(login),
      devices: () => api.devices(),
      createDevice: (name) => api.createDevice({ name: name.trim() }),
      revokeDevice: (id) => api.revokeDevice(id),

      async setAddress(address) {
        set({ connection: await api.setAddress(address) });
      },
      async signIn(token) {
        set({ connection: await api.signIn(token) });
        void get().reload();
      },
      async signOut() {
        set({ connection: await api.signOut() });
        void get().reload();
      },
      async moveExpectation(id, version, move) {
        let view: ExpectationView;
        try {
          view = await api.moveExpectation(id, { version, ...move });
        } catch (e) {
          const error = toDecisionsError(e);
          if (error.code === "version_conflict") {
            set({ expectationNotices: { ...get().expectationNotices, [id]: EXPECTATION_CHANGED_NOTICE } });
            await get().loadExpectation(id);
          }
          throw error;
        }
        set({ expectationNotices: without(get().expectationNotices, id) });
        acceptExpectation(view);
        // Its trace and what is above it may stand differently now.
        void get().loadExpectation(id);
        refreshExpectations();
        return view;
      },

      async fileExpectation(key, expectation) {
        const result = await api.fileExpectation({ key, expectation });
        const view = result.expectation;
        acceptExpectation(view);
        // A sub-expectation is listed on its parent's page.
        if (view.expectation.parent && get().expectations[view.expectation.parent]) void get().loadExpectation(view.expectation.parent);
        refreshExpectations();
        return view;
      },

      teams: () => api.teams(),
      putTeam: (name, request) => api.putTeam(name.trim(), request),
      removeTeam: (name) => api.removeTeam(name),
      nudgeSettings: () => api.nudgeSettings(),
      putNudgeSettings: (request) => api.putNudgeSettings(request),

      async moveQuestion(id, version, move) {
        let view: QuestionView;
        try {
          view = await api.moveQuestion(id, { version, ...move });
        } catch (e) {
          const error = toDecisionsError(e);
          if (error.code === "version_conflict") {
            set({ questionNotices: { ...get().questionNotices, [id]: QUESTION_CHANGED_NOTICE } });
            await get().loadQuestion(id);
          }
          throw error;
        }
        set({ questionNotices: without(get().questionNotices, id) });
        acceptQuestion(view);
        refreshQuestions();
        return view;
      },

      async fileQuestion(key, question) {
        const result = await api.fileQuestion({ key, question });
        acceptQuestion(result.question);
        refreshQuestions();
        return result.question;
      },

      prepareQuestion: (request) => api.prepareQuestion(request),
      expectationTasking: (id) => api.expectationTasking(id),
      taskExpectation: (request) => api.taskExpectation(request),

      async createEpic(key, epic) {
        const result = await api.createEpic({ key, epic });
        acceptEpic(result.epic);
        refreshRoadmap();
        return result.epic;
      },

      async updateEpic(id, version, changes) {
        const result = await editEpic(id, () => api.updateEpic(id, { version, changes }));
        acceptEpic(result.epic);
        refreshRoadmap();
        return result.epic;
      },

      async joinEpic(id, version, item, move = false) {
        const result = await editEpic(id, () => api.joinEpic(id, { version, item, move }));
        acceptEpic(result.epic);
        return result;
      },

      async leaveEpic(id, version, item) {
        const view = await editEpic(id, () => api.leaveEpic(id, { version, item }));
        acceptEpic(view);
        return view;
      },

      async putCategory(name, request) {
        const category = await api.putCategory(name.trim(), request);
        refreshRoadmap();
        return category;
      },
      async removeCategory(name) {
        await api.removeCategory(name);
        refreshRoadmap();
      },
      async groupRoadmapNow() {
        try {
          await api.groupRoadmapNow();
        } catch (e) {
          throw toDecisionsError(e);
        } finally {
          // Started or refused, what the roadmap says of the last run may be different now.
          refreshRoadmap();
        }
      },

      async loadRoadmapRuns(scope) {
        const key = runScopeKey(scope);
        const run = (runsReads.get(key) ?? 0) + 1;
        runsReads.set(key, run);
        let next: RoadmapRunsState;
        try {
          const found = await api.roadmapRuns(runsQuery(scope, "whatsLeft"));
          next = { runs: found[0] ?? null, loaded: true, unavailable: false, error: null };
        } catch (e) {
          const away = needsTheService(e);
          next = { runs: get().roadmapRuns[key]?.runs ?? null, loaded: true, unavailable: away, error: away ? null : toDecisionsError(e).message };
        }
        if (runsReads.get(key) === run) set({ roadmapRuns: { ...get().roadmapRuns, [key]: next } });
      },
      loadCategoryRuns() {
        // Every heading asks at once: one read answers them all. A run that
        // changes while it is out is read once more after it, so no heading
        // stays on what it was before.
        const readOnce = async () => {
          const run = ++categoryRunsRead;
          categoryRunsAt = get().roadmapRunChanges;
          let found: ScopeRuns[];
          try {
            found = await api.roadmapRuns({ about: "category", kind: "whatsLeft" });
          } catch {
            // The headings show no state; a category's own dialog reads it again.
            return;
          }
          if (run !== categoryRunsRead) return;
          const next = { ...get().roadmapRuns };
          for (const key of Object.keys(next)) if (key.startsWith("category:")) delete next[key];
          for (const scope of found) next[runScopeKey(scope.scope)] = { runs: scope, loaded: true, unavailable: false, error: null };
          set({ roadmapRuns: next });
        };
        categoryRunsPending ??= (async () => {
          do await readOnce();
          while (get().roadmapRunChanges !== categoryRunsAt);
        })().finally(() => {
          categoryRunsPending = null;
        });
        return categoryRunsPending;
      },
      async askWhatsLeft(scope) {
        try {
          await api.askRoadmapRun({ kind: "whatsLeft", scope });
        } catch (e) {
          throw toDecisionsError(e);
        } finally {
          await get().loadRoadmapRuns(scope);
        }
      },
      async stopRoadmapRun(scope, id) {
        try {
          await api.stopRoadmapRun(id);
        } catch (e) {
          throw toDecisionsError(e);
        } finally {
          await get().loadRoadmapRuns(scope);
        }
      },
      async loadQaRuns(scope) {
        const key = runScopeKey(scope);
        const run = (qaRunsReads.get(key) ?? 0) + 1;
        qaRunsReads.set(key, run);
        let next: RoadmapRunsState;
        try {
          const found = await api.roadmapRuns(runsQuery(scope, "qa"));
          next = { runs: found.find((held) => runScopeKey(held.scope) === key) ?? null, loaded: true, unavailable: false, error: null };
        } catch (e) {
          const away = needsTheService(e);
          next = { runs: get().qaRuns[key]?.runs ?? null, loaded: true, unavailable: away, error: away ? null : toDecisionsError(e).message };
        }
        if (qaRunsReads.get(key) === run) set({ qaRuns: { ...get().qaRuns, [key]: next } });
      },
      loadCategoryQaRuns() {
        // Every heading asks at once: one read answers them all.
        categoryQaRunsPending ??= (async () => {
          const run = ++categoryQaRunsRead;
          let found: ScopeRuns[];
          try {
            found = await api.roadmapRuns({ about: "category", kind: "qa" });
          } catch {
            // The headings show no state; a category's own dialog reads it again.
            return;
          }
          if (run !== categoryQaRunsRead) return;
          const next = { ...get().qaRuns };
          for (const key of Object.keys(next)) if (key.startsWith("category:")) delete next[key];
          for (const scope of found) next[runScopeKey(scope.scope)] = { runs: scope, loaded: true, unavailable: false, error: null };
          set({ qaRuns: next });
        })().finally(() => {
          categoryQaRunsPending = null;
        });
        return categoryQaRunsPending;
      },
      async loadQaCoverage(scope) {
        const key = runScopeKey(scope);
        const run = (qaCoverageReads.get(key) ?? 0) + 1;
        qaCoverageReads.set(key, run);
        const query: QaCoverageQuery =
          scope.kind === "epic" ? { epic: scope.epic } : scope.kind === "category" ? { category: scope.category } : scope.area ? { area: scope.area } : {};
        let next: QaCoverageState;
        let epics: Record<EpicId, EpicQa> | null = null;
        try {
          const coverage = await api.qaCoverage(query);
          next = { coverage, loaded: true, unavailable: false, error: null };
          epics = Object.fromEntries(coverage.epics.map((held) => [held.epic, held]));
        } catch (e) {
          const away = needsTheService(e);
          next = { coverage: get().qaCoverage[key]?.coverage ?? null, loaded: true, unavailable: away, error: away ? null : toDecisionsError(e).message };
        }
        if (qaCoverageReads.get(key) !== run) return;
        set({ qaCoverage: { ...get().qaCoverage, [key]: next }, ...(epics ? { epicQa: { ...get().epicQa, ...epics } } : {}) });
      },
      async askQa(scope, ask) {
        try {
          await api.askRoadmapRun({ kind: "qa", scope, qa: ask });
        } catch (e) {
          throw toDecisionsError(e);
        } finally {
          await get().loadQaRuns(scope);
        }
      },
      async stopQaRun(scope, id) {
        try {
          await api.stopRoadmapRun(id);
        } catch (e) {
          throw toDecisionsError(e);
        } finally {
          await get().loadQaRuns(scope);
        }
      },
      async loadQaRun(id) {
        try {
          const view = await api.roadmapRun(id);
          set({ qaRunViews: { ...get().qaRunViews, [id]: view } });
        } catch {
          // The line above it still says what it can; the checks wait for the next read.
        }
      },

      async editMeetingDraft(meeting, draft, version, proposal) {
        const view = await editMeeting(meeting, () => api.editMeetingDraft(meeting, draft, { expectedVersion: version, proposal }));
        acceptMeeting(view);
        return view;
      },

      async confirmMeetingDraft(meeting, draft, version, filing) {
        const result = await editMeeting(meeting, () => api.confirmMeetingDraft(meeting, draft, { expectedVersion: version, filing }));
        acceptMeeting(result.meeting);
        refreshMeetings();
        // The record it became is listed where records of its kind are.
        if (result.decision) accept(result.decision);
        if (result.record.kind === "expectation") refreshExpectations();
        if (result.record.kind === "question") refreshQuestions();
        return result;
      },

      async discardMeetingDraft(meeting, draft, version) {
        const view = await editMeeting(meeting, () => api.discardMeetingDraft(meeting, draft, { expectedVersion: version }));
        acceptMeeting(view);
        refreshMeetings();
        return view;
      },

      async bringInMeeting(request) {
        const entry = await api.bringInMeeting(request);
        void get().loadMeetingQueue();
        return entry;
      },

      async forgetMeeting(id) {
        try {
          await api.forgetMeeting(id);
        } finally {
          // Gone, or gone already: the list says which.
          void get().loadMeetingQueue();
        }
      },

      async draftMeeting(id) {
        try {
          await api.draftMeeting(id);
        } finally {
          void get().loadMeetingQueue();
        }
      },

      async googleSignIn() {
        set({ google: await api.googleSignIn() });
      },
      async googleSignOut() {
        set({ google: await api.googleSignOut() });
      },
      async setGoogleReading(settings) {
        set({ google: await api.setGoogleReading(settings) });
      },

      async setRunner(settings) {
        const before = get().runner;
        // Shown at once so the switch answers the click; put back on a failure.
        set({ runner: settings });
        try {
          set({ runner: await api.setRunnerSettings(settings) });
        } catch (e) {
          set({ runner: before });
          throw toDecisionsError(e);
        }
      },
    };
  });
}

/** A store that is never initialised: what the hooks read without a provider. */
function inertStore(): DecisionsStore {
  const nothing = () => Promise.reject(new Error("The Decisions area is not set up here."));
  const store = createDecisionsStore(
    new Proxy({} as DecisionsApi, {
      get: (_target, key) => (key === "features" ? NO_FEATURES : key === "signInUrl" ? null : nothing),
    }),
  );
  store.setState({ enabled: false, status: "ready" });
  return store;
}

const INERT = inertStore();

const DecisionsContext = createContext<DecisionsStore | null>(null);

export function DecisionsProvider({ store, children }: { store: DecisionsStore; children: ReactNode }) {
  return createElement(DecisionsContext.Provider, { value: store }, children);
}

export function useDecisions<T>(selector: (state: DecisionsState) => T): T {
  const store = useContext(DecisionsContext) ?? INERT;
  return useStore(store, selector);
}

/** The store itself, for effects that read it without re-rendering. */
export function useDecisionsStore(): DecisionsStore {
  return useContext(DecisionsContext) ?? INERT;
}
