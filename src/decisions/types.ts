// The decisions register's contract, as the UI receives and sends it.
//
// Mirrors `crates/decisions-core` field for field: the record
// (`decision.rs`, `link.rs`, `outcome.rs`, `grading.rs`, `filing.rs`), the
// status rules' types (`status.rs`), what runs after an answer
// (`action.rs`, `job.rs`, `claim.rs`), history and inbox (`event.rs`,
// `inbox.rs`) and every request and answer body (`api/`). JSON is
// camelCase exactly as serde writes it; a Rust `Option` is `T | null`; times
// are RFC 3339 strings in UTC. Change core first, then this file.
//
// A few types have no counterpart in core yet. They are marked "Defined by
// the UI" and listed in the contract table at the top of `api.ts`; the
// backend implements them as written here.

// ---------------------------------------------------------------------------
// Ids (ids.rs). Checked strings in core; plain strings here.
// ---------------------------------------------------------------------------

/** `D-<number>` in the team's service, `L-<number>` in the restricted store on one computer. */
export type DecisionId = string;
/** A GitHub login. Compare without regard to letter case. */
export type Login = string;
/** `owner/name`. Compare without regard to letter case. */
export type Repo = string;
export type OptionId = string;
export type LinkId = string;
export type ThreadId = string;
export type CardId = string;
export type CommitSha = string;
export type ActionId = string;
export type EventId = string;
export type DraftId = string;
export type DeviceId = string;
export type JobId = string;
/** 8 to 128 characters: letters, digits, `.`, `_`, `:` and `-`. */
export type IdempotencyKey = string;

// ---------------------------------------------------------------------------
// The record (decision.rs).
// ---------------------------------------------------------------------------

export interface Decision {
  id: DecisionId;
  question: string;
  whyItMatters: string;
  decider: Login;
  filedBy: Actor;
  project: Repo | null;
  area: string | null;
  importance: Importance;
  cannotBeUndone: boolean;
  options: DecisionOption[];
  authorPick: Pick | null;
  links: Link[];
  linkedDecisions: DecisionId[];
  readAt: ReadAt[];
  dueAt: string | null;
  visibility: Visibility;
  status: Status;
  outcome: Outcome | null;
  grading: Grading | null;
  version: number;
  createdAt: string;
  updatedAt: string;
}

export interface Actor {
  login: Login;
  thread: ThreadId | null;
}

export interface Importance {
  level: Level;
  overridden: LevelOverride | null;
}

export interface LevelOverride {
  level: Level;
  by: Login;
  at: string;
}

export type Level = "critical" | "high" | "medium" | "low";

export interface DecisionOption {
  id: OptionId;
  title: string;
  whatItMeans: string;
  pros: string[];
  cons: string[];
  whatHappensNext: string;
  effort: OptionEffort;
  canBeUndone: boolean;
  source: OptionSource;
}

export type OptionEffort = "none" | "small" | "medium" | "large";
export type OptionSource = "filer" | "grader" | "person";

export interface Pick {
  option: OptionId;
  reason: string;
}

export type ReadAt =
  | { kind: "commit"; repo: Repo; commit: CommitSha }
  | { kind: "pullRequest"; repo: Repo; number: number; head: CommitSha };

export type Visibility = "team" | "restricted";

// ---------------------------------------------------------------------------
// Status (status.rs).
// ---------------------------------------------------------------------------

export type Status =
  | { state: "draft" }
  | { state: "grading" }
  | { state: "needsYou" }
  | { state: "decided" }
  | { state: "carriedOut" }
  | { state: "done" }
  | { state: "deferred"; until: DeferUntil; returnTo: ResumeStatus }
  | { state: "withdrawn" }
  | { state: "replaced"; by: DecisionId }
  | { state: "notADecision" };

export type DeferUntil = { kind: "date"; at: string } | { kind: "event"; name: string };

export type ResumeStatus = "draft" | "grading" | "needsYou";

export type StatusKind = Status["state"];

// ---------------------------------------------------------------------------
// Links (link.rs).
// ---------------------------------------------------------------------------

export interface Link {
  id: LinkId;
  target: LinkTarget;
  direction: Direction;
  onChoice: OnChoice[];
  addedBy: Login;
}

export interface NewLink {
  target: LinkTarget;
  direction: Direction;
  onChoice: OnChoice[];
}

export type Direction = "blocks" | "blockedBy";

export type LinkTarget =
  | { kind: "pullRequest"; repo: Repo; number: number; observed: PullRequestObserved | null }
  | { kind: "issue"; repo: Repo; number: number }
  | { kind: "epic"; repo: Repo; number: number; release: boolean; nextStep: boolean }
  | { kind: "thread"; thread: ThreadId }
  | { kind: "questionCard"; thread: ThreadId; card: CardId }
  | { kind: "work"; brief: WorkBrief; started: ThreadId | null }
  | { kind: "decision"; decision: DecisionId };

export interface PullRequestObserved {
  state: PullRequestState;
  head: CommitSha | null;
  observedAt: string;
}

export type PullRequestState = "open" | "merged" | "closed";

export interface WorkBrief {
  title: string;
  t3Project: string;
  baseBranch: string;
  provider: string;
  model: string;
  effort: ThreadEffort;
  prompt: string;
}

export type ThreadEffort = "low" | "medium" | "high" | "xhigh";

export interface OnChoice {
  option: OptionId;
  effect: Effect;
}

export type Effect = { do: "skip" } | { do: "run"; text: string | null };

// ---------------------------------------------------------------------------
// Outcome (outcome.rs).
// ---------------------------------------------------------------------------

export interface Outcome {
  answer: Answer;
  note: string | null;
  decidedBy: Login;
  decidedAt: string;
}

export type Answer = { kind: "option"; option: OptionId } | { kind: "other"; text: string };

// ---------------------------------------------------------------------------
// Grading (grading.rs).
// ---------------------------------------------------------------------------

export interface Grading {
  report: GradingReport;
  model: string;
  effort: GradingEffort;
  readAt: ReadAt[];
  thread: ThreadId;
  gradedAt: string;
}

export interface GradingReport {
  grades: OptionGrade[];
  addedOptions: ProposedOption[];
  pick: Pick;
  confidence: Confidence;
  verified: VerifiedFact[];
  unverified: string[];
  wouldChangeMind: string[];
  conflicts: PickConflict[];
  proposedLevel: Level;
  proposedCannotBeUndone: boolean;
}

export interface OptionGrade {
  option: OptionId;
  scores: Scores;
  pros: string[];
  cons: string[];
}

/** Six whole numbers from 0 to 10; 10 is the good end of each. */
export interface Scores {
  fit: number;
  safety: number;
  undo: number;
  effort: number;
  speed: number;
  rules: number;
}

export interface ProposedOption {
  id: OptionId;
  title: string;
  whatItMeans: string;
  whatHappensNext: string;
  effort: OptionEffort;
  canBeUndone: boolean;
}

export interface VerifiedFact {
  fact: string;
  links: string[];
}

export interface PickConflict {
  decision: DecisionId;
  explanation: string;
}

export type Confidence = "low" | "medium" | "high";
export type GradingEffort = "high" | "xhigh";
export type Letter = "A" | "B" | "C" | "D" | "F";

export type StaleReason =
  | { reason: "readAtChanged" }
  | { reason: "pullRequestMoved"; repo: Repo; number: number; head: CommitSha }
  | { reason: "optionNotGraded"; option: OptionId }
  | { reason: "optionGone"; option: OptionId };

export type PickAgreement = "agree" | "disagree" | "noAuthorPick" | "notGraded";

// ---------------------------------------------------------------------------
// Importance (importance.rs).
// ---------------------------------------------------------------------------

export interface Frees {
  pullRequests: number;
  threads: number;
  questionCards: number;
  workToStart: number;
  issues: number;
  epics: number;
  releaseEpics: number;
  epicNextSteps: number;
  decisions: number;
}

// ---------------------------------------------------------------------------
// Filing (filing.rs).
// ---------------------------------------------------------------------------

export interface NewDecision {
  question: string;
  whyItMatters: string;
  decider: Login | null;
  project: Repo | null;
  area: string | null;
  cannotBeUndone: boolean;
  options: DecisionOption[];
  authorPick: Pick | null;
  links: NewLink[];
  linkedDecisions: DecisionId[];
  readAt: ReadAt[];
  dueAt: string | null;
  visibility: Visibility;
}

// ---------------------------------------------------------------------------
// What runs after an answer (action.rs, claim.rs, job.rs).
// ---------------------------------------------------------------------------

export interface Action {
  id: ActionId;
  decision: DecisionId;
  kind: ActionKind;
  runBy: Login;
  state: ActionState;
  attempts: number;
  createdAt: string;
  updatedAt: string;
}

export type ActionKind =
  | { kind: "messageThread"; thread: ThreadId; text: string }
  | { kind: "answerCard"; thread: ThreadId; card: CardId; answer: string }
  | { kind: "startThread"; link: LinkId; brief: WorkBrief }
  | { kind: "comment"; repo: Repo; number: number; body: string }
  | { kind: "releaseDecision"; target: DecisionId };

export type ActionState =
  | { state: "awaitingConfirmation" }
  | { state: "planned" }
  | { state: "claimed"; claim: Claim }
  | { state: "done"; result: ActionResult; at: string }
  | { state: "failed"; error: string; at: string };

export type ActionResult =
  | { kind: "sent" }
  | { kind: "answered" }
  | { kind: "threadStarted"; thread: ThreadId }
  | { kind: "commented"; url: string | null }
  | { kind: "released" };

export interface Claim {
  device: DeviceId;
  computer: string;
  claimedAt: string;
  expiresAt: string;
}

export interface PlannedAction {
  kind: ActionKind;
  runBy: Login;
}

export interface ActionPlan {
  actions: PlannedAction[];
}

export interface GradingJob {
  id: JobId;
  decision: DecisionId;
  effort: GradingEffort;
  runBy: Login;
  state: JobState;
  attempts: number;
  createdAt: string;
  updatedAt: string;
}

export type JobState =
  | { state: "queued" }
  | { state: "claimed"; claim: Claim }
  | { state: "done"; at: string }
  | { state: "failed"; error: string; at: string }
  | { state: "cancelled"; reason: string };

// ---------------------------------------------------------------------------
// History (event.rs) and the inbox (inbox.rs).
// ---------------------------------------------------------------------------

export interface Event {
  id: EventId;
  decision: DecisionId;
  who: Actor;
  at: string;
  kind: EventKind;
  summary: string;
  /** Its shape depends on the kind and is not a contract. */
  detail: unknown;
}

/**
 * Core's `EventKind`, in its order. A `commented` event carries the whole
 * comment as `detail.text`, and `detail.kind` (`question` or `reply`) when it
 * is part of asking the grader.
 */
export type EventKind =
  | "filed"
  | "updated"
  | "optionsChanged"
  | "linksChanged"
  | "gradingRequested"
  | "graded"
  | "statusChanged"
  | "decided"
  | "planConfirmed"
  | "actionDone"
  | "actionFailed"
  | "deferred"
  | "resumed"
  | "withdrawn"
  | "replaced"
  | "notADecision"
  | "pullRequestObserved"
  | "commented";

export interface InboxDraft {
  id: DraftId;
  filing: NewDecision;
  sourceThread: ThreadId;
  quote: string;
  owner: Login;
  foundAt: string;
  state: DraftState;
}

export type DraftState =
  | { state: "new" }
  | { state: "confirmed"; decision: DecisionId; at: string }
  | { state: "dismissed"; reason: string; at: string };

// ---------------------------------------------------------------------------
// Request and answer bodies (api/).
// ---------------------------------------------------------------------------

/** `{}`. */
export type Empty = Record<string, never>;

export interface Page<T> {
  items: T[];
  nextCursor: string | null;
}

/** A decision with everything worked out from it. Every call that answers with a decision answers with this. */
export interface DecisionView {
  decision: Decision;
  level: Level;
  computedLevel: Level;
  frees: Frees;
  /** "Frees: 3 pull requests, 1 epic", or "Frees nothing right now". */
  freesText: string;
  letters: OptionLetter[];
  picks: PickAgreement;
  stale: StaleReason[];
  nextStatuses: StatusKind[];
}

export interface OptionLetter {
  option: OptionId;
  letter: Letter;
}

export interface DecisionResponse {
  decision: DecisionView;
}

export interface FileDecisionRequest {
  key: IdempotencyKey;
  filing: NewDecision;
  thread: ThreadId | null;
}

export interface FileDecisionResponse {
  decision: DecisionView;
  alreadyExisted: boolean;
}

/** Sent as a query string. */
export interface FindDecisionsQuery {
  text: string;
  project?: Repo | null;
  decider?: Login | null;
  includeClosed?: boolean | null;
  limit?: number | null;
}

export interface FindDecisionsResponse {
  decisions: DecisionView[];
}

/** Sent as a query string. `status` is comma separated: `needsYou,grading`. */
export interface ListDecisionsQuery {
  decider?: Login | null;
  status?: string | null;
  project?: Repo | null;
  text?: string | null;
  order?: ListOrder | null;
  cursor?: string | null;
  limit?: number | null;
}

export type ListOrder = "importance" | "recent";

export type FieldChange =
  | { field: "question"; value: string }
  | { field: "whyItMatters"; value: string }
  | { field: "decider"; value: Login }
  | { field: "project"; value: Repo | null }
  | { field: "area"; value: string | null }
  | { field: "cannotBeUndone"; value: boolean }
  | { field: "authorPick"; value: Pick | null }
  | { field: "linkedDecisions"; value: DecisionId[] }
  | { field: "readAt"; value: ReadAt[] }
  | { field: "dueAt"; value: string | null }
  | { field: "level"; value: Level | null };

export interface UpdateDecisionRequest {
  expectedVersion: number;
  changes: FieldChange[];
}

export interface AddOptionRequest {
  expectedVersion: number;
  option: DecisionOption;
}

export interface EditOptionRequest {
  expectedVersion: number;
  option: DecisionOption;
}

/** Sent as a query string. */
export interface VersionQuery {
  expectedVersion: number;
}

export interface AddLinkRequest {
  expectedVersion: number;
  link: NewLink;
}

export interface AddLinkResponse {
  decision: DecisionView;
  link: LinkId;
}

export interface RegradeRequest {
  reason: string | null;
}

export interface RegradeResponse {
  decision: DecisionView;
  job: GradingJob;
}

export interface PreviewPlanRequest {
  answer: Answer;
  note: string | null;
}

export interface PlanResponse {
  plan: ActionPlan;
  /** "Choosing B messages 1 thread and starts 2 new threads." */
  summary: string;
}

export interface RecordOutcomeRequest {
  expectedVersion: number;
  answer: Answer;
  note: string | null;
}

export interface RecordOutcomeResponse {
  decision: DecisionView;
  /** Each awaits confirmation; nothing runs until the decider confirms. */
  actions: Action[];
  summary: string;
}

export interface DeferRequest {
  expectedVersion: number;
  until: DeferUntil;
}

export interface ResumeRequest {
  expectedVersion: number;
}

export interface WithdrawRequest {
  expectedVersion: number;
  reason: string | null;
}

export interface ReplaceRequest {
  expectedVersion: number;
  by: DecisionId;
}

export interface NotADecisionRequest {
  expectedVersion: number;
  reason: string | null;
}

export interface ActionsResponse {
  actions: Action[];
}

export interface ConfirmPlanRequest {
  expectedVersion: number;
}

/**
 * Sent as a query string. Answers with a `Page<LogEntry>`, newest first.
 * `area` is defined by the UI: core's query has no area filter yet. The UI
 * also filters the rows it receives by area, so a backend that ignores it is
 * still correct, only less efficient.
 */
export interface ListEventsQuery {
  decision?: DecisionId | null;
  person?: Login | null;
  project?: Repo | null;
  kind?: EventKind | null;
  text?: string | null;
  from?: string | null;
  to?: string | null;
  cursor?: string | null;
  limit?: number | null;
  /** Defined by the UI. */
  area?: string | null;
}

export interface LogEntry {
  event: Event;
  question: string;
  project: Repo | null;
  area: string | null;
}

export type ChangeEvent =
  | { subject: "decision"; seq: number; at: string; decision: DecisionId; version: number; change: ChangeKind }
  | { subject: "inbox"; seq: number; at: string; draft: DraftId };

export type ChangeKind =
  | "filed"
  | "edited"
  | "graded"
  | "statusChanged"
  | "decided"
  | "actionsChanged"
  | "jobsChanged"
  | "observed"
  | "commented";

/** Sent as a query string. */
export interface ListDraftsQuery {
  state?: DraftFilter | null;
  cursor?: string | null;
  limit?: number | null;
}

export type DraftFilter = "new" | "confirmed" | "dismissed";

export interface ConfirmDraftRequest {
  filing: NewDecision | null;
}

export interface ConfirmDraftResponse {
  draft: InboxDraft;
  decision: DecisionView;
}

export interface DismissDraftRequest {
  reason: string;
}

export interface DraftResponse {
  draft: InboxDraft;
}

/** Core's `CommentKind`: a note, a question to the grader, or the grader's reply to one. */
export type CommentKind = "note" | "question" | "reply";

export interface AddCommentRequest {
  text: string;
  /** Left out for a note. */
  kind?: CommentKind;
}

/**
 * The comment, as the history event it became: kind `commented`, the whole
 * text as `detail.text`, and `detail.kind` when it is a question or a reply.
 */
export interface CommentResponse {
  event: Event;
}

export interface MeResponse {
  login: Login;
  admin: boolean;
  device: Device | null;
}

export interface Person {
  login: Login;
  admin: boolean;
  addedBy: Login | null;
  addedAt: string;
}

export interface PeopleResponse {
  people: Person[];
}

export interface AddPersonRequest {
  login: Login;
}

export interface PersonResponse {
  person: Person;
}

/** Who holds a device's token. An agent's token cannot answer a decision. */
export type DeviceKind = "person" | "agent";

export interface Device {
  id: DeviceId;
  name: string;
  owner: Login;
  kind: DeviceKind;
  createdAt: string;
  lastSeenAt: string | null;
  revokedAt: string | null;
}

/** Sent as a query string. `all`: every person's devices, for an admin. */
export interface ListDevicesQuery {
  all?: boolean | null;
}

export interface DevicesResponse {
  devices: Device[];
}

export interface CreateDeviceRequest {
  name: string;
  /** Left out, the service makes a person's device. */
  kind?: DeviceKind;
}

/** The only time a device's token is ever sent. Show it once; never keep it. */
export interface CreateDeviceResponse {
  device: Device;
  token: string;
}

export type ErrorCode =
  | "not_found"
  | "version_conflict"
  | "not_allowed"
  | "not_the_decider"
  | "invalid_transition"
  | "invalid_input"
  | "rate_limited"
  | "unauthorized"
  | "unavailable";

export interface Problem {
  /** A path into the JSON that was sent, such as `options[1].title`. */
  field: string;
  message: string;
}

/** The body of every failed call. */
export interface ApiError {
  code: ErrorCode;
  message: string;
  problems: Problem[];
  currentVersion: number | null;
  retryAfterSeconds: number | null;
}

// ---------------------------------------------------------------------------
// Defined by the UI. Core has no counterpart yet; the contract table in
// `api.ts` lists the commands that carry these.
// ---------------------------------------------------------------------------

/** Defined by the UI. Answer of `decisions_goals`. */
export interface GoalsView {
  goals: Goal[];
  /** The three open decisions that free the most, most first. */
  topDecisions: DecisionId[];
}

/** Defined by the UI. A roadmap epic or a milestone, and what stands in its way. */
export interface Goal {
  id: string;
  kind: "epic" | "milestone";
  title: string;
  url: string;
  repo: Repo;
  pullRequests: GoalPullRequest[];
  /** Open decisions in its way, already ordered. */
  decisions: DecisionId[];
  /** The viewer's next step towards it, as one sentence, or null. */
  nextStep: string | null;
  /** True when the viewer owns it. */
  yours: boolean;
}

/** Defined by the UI. */
export interface GoalPullRequest {
  repo: Repo;
  number: number;
  title: string;
  url: string;
  state: PullRequestState;
}

/** Defined by the UI. Core's `Action` with whether a start waits for a free pull request slot. */
export interface ActionView {
  action: Action;
  /**
   * Set when the action is confirmed but a start is held back by the five
   * open pull requests per repository rule, as one sentence ("dashpay/platform
   * has 5 open pull requests of yours."). null otherwise.
   */
  queuedReason: string | null;
}

/** Defined by the UI. Answer of `decisions_actions`. */
export interface DecisionActionsResponse {
  actions: ActionView[];
}


/** Defined by the UI. Body of `decisions_ask_follow_up`. */
export interface FollowUpRequest {
  text: string;
}

/** Defined by the UI. Body of `decisions_move_to_team`. */
export interface MoveToTeamRequest {
  expectedVersion: number;
}

/**
 * Defined by the UI. How the app reaches the team's decisions service.
 * `connected`: signed in and answering. `signedOut`: no device token, or
 * the service refused it. `unreachable`: the address did not answer.
 * `notSetUp`: no address yet. Restricted decisions work in every state.
 */
export type ConnectionState = "connected" | "signedOut" | "unreachable" | "notSetUp";

/** Defined by the UI. */
export interface DecisionsConnection {
  /** The service's address, such as `https://decisions.example.org`, or null when not set up. */
  address: string | null;
  state: ConnectionState;
  /** Who the service knows the device as, when connected. */
  login: Login | null;
  /** For every state but `connected`: one plain sentence saying what is wrong and what to do. */
  message: string | null;
}

/** Defined by the UI. The desktop app's "This computer carries out decisions" switch. Off by default. */
export interface RunnerSettings {
  /** When true, this computer may message T3 threads, start prepared threads, answer question cards and start gradings. */
  enabled: boolean;
  /** At most this many new threads a day. 1 to 50. */
  maxStartsPerDay: number;
  /** Grade new decisions filed from this computer here. */
  gradeNewDecisions: boolean;
}

/**
 * Defined by the UI. The payload of the Tauri event `decisions-changed`:
 * core's `ChangeEvent` (for the team's service and the restricted store
 * alike), or a change of the connection.
 */
export type DecisionsChange = ChangeEvent | { subject: "connection"; connection: DecisionsConnection };
