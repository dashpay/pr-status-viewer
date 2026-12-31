// The decisions register's contract, as the UI receives and sends it.
//
// Mirrors `crates/decisions-core` field for field: the record
// (`decision.rs`, `link.rs`, `outcome.rs`, `grading.rs`, `filing.rs`), the
// status rules' types (`status.rs`), what runs after an answer
// (`action.rs`, `job.rs`, `claim.rs`), history and inbox (`event.rs`,
// `inbox.rs`), expectations (`expectation/`), questions (`question/`), the
// roadmap (`roadmap/`), Slack nudges (`nudge/`) and every request and
// answer body (`api/`). JSON is camelCase exactly as serde writes it; a
// Rust `Option` is `T | null`; times are RFC 3339 strings in UTC. Change
// core first, then this file.
//
// A few types have no counterpart in core yet. They are marked "Defined by
// the UI" and listed in the contract table at the top of `api.ts`; the
// backend implements them as written here.

// ---------------------------------------------------------------------------
// Ids (ids.rs). Checked strings in core; plain strings here.
// ---------------------------------------------------------------------------

/**
 * `D-<number>` for a team decision and `S-<number>` for a restricted one, both in the team's service and numbered
 * together (a decision keeps its number when its type changes); `L-<number>` in the local store on one computer.
 */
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
/** `E-<number>`, given by the team's service. An expectation has no local form. */
export type ExpectationId = string;
/** A team's short name, such as `mobile`: lower-case letters, digits and hyphens. */
export type TeamName = string;
/** `Q-<number>`, given by the team's service. A question has no local form. */
export type QuestionId = string;
/** `R-<number>`, given by the team's service: a roadmap epic. `E-` is an expectation. */
export type EpicId = string;
/** A roadmap category's short name, such as `pqai`: lower-case letters, digits and hyphens. */
export type CategoryName = string;
/** A Slack member ID, such as `U012AB3CD`: `U` (or `W`) and then capital letters and digits. Never a name. */
export type SlackUserId = string;
/** `M-<number>`, given by the team's service. A meeting has no local form, and only its owner sees it. */
export type MeetingId = string;
/** `d<number>`: one draft within its meeting, numbered from 1 in the order the drafting thread reported them. */
export type MeetingDraftId = string;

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
  /** How much thought grading needs. `full` when whoever filed it said nothing. */
  gradingDepth: GradingDepth;
  options: DecisionOption[];
  authorPick: Pick | null;
  links: Link[];
  linkedDecisions: DecisionId[];
  readAt: ReadAt[];
  dueAt: string | null;
  visibility: Visibility;
  status: Status;
  /** The agent that closed it in its decider's name, when one did. Absent while it is open and when a person closed it. */
  closedByAgent?: ClosedByAgent | null;
  /** The agent that moved it here from its decider's computer, when one did. Absent when it was filed here and when a person moved it. */
  movedByAgent?: MovedByAgent | null;
  /** The colleagues its decider involved, and what each party chose. Absent while its decider answers it alone. */
  together?: Together | null;
  outcome: Outcome | null;
  grading: Grading | null;
  version: number;
  createdAt: string;
  updatedAt: string;
}

// ---------------------------------------------------------------------------
// Deciding together (together.rs).
// ---------------------------------------------------------------------------

export interface Together {
  /** Never empty, and never the decider. */
  colleagues: Colleague[];
  /** One entry a party, in the order they first chose. */
  choices: Choice[];
  /** Absent when none is asked for, and when something it rested on changed since. */
  overrideAsked?: OverrideAsked | null;
  textChangedAt?: string | null;
}

export interface Colleague {
  login: Login;
  involvedAt: string;
}

/** What one party would decide. It runs nothing. */
export interface Choice {
  by: Login;
  answer: Answer;
  note: string | null;
  at: string;
}

/** A request to make one of the chosen options final over the others. */
export interface OverrideAsked {
  option: OptionId;
  by: Login;
  reason: string;
  at: string;
  /** How many of `asked` have to agree. */
  needs: number;
  asked: Login[];
  answers: OverrideAnswer[];
}

export interface OverrideAnswer {
  by: Login;
  agrees: boolean;
  note: string | null;
  at: string;
}

export type TogetherState = "waiting" | "agreed" | "deadlock" | "overrideAsked" | "overrideAgreed";

export type TogetherStep =
  | { step: "involve"; login: Login }
  | { step: "remove"; login: Login }
  | { step: "choose"; answer: Answer; note: string | null }
  | { step: "askOverride"; option: OptionId; reason: string }
  | { step: "answerOverride"; agrees: boolean; note: string | null }
  | { step: "makeFinal"; note: string | null };

/** The agent that withdrew a decision, marked it "not a decision" or said another one replaced it, in its decider's name. */
export interface ClosedByAgent {
  /** The name of the device whose token made the call, such as "decide on Sam's Mac". */
  computer: string | null;
  /** The T3 Code thread the agent ran in, when it said. */
  thread: ThreadId | null;
  /** Why, as the agent wrote it. */
  reason: string;
}

/** The agent that moved a decision from its decider's computer to the team's register, in the decider's name. */
export interface MovedByAgent {
  /** The id it had on that computer, such as `L-3`. */
  from: DecisionId;
  /** The name of the device whose token made the call, such as "decide on Sam's Mac". */
  computer: string | null;
  /** The T3 Code thread the agent ran in, when it said. */
  thread: ThreadId | null;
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

export type Visibility = "team" | "restricted" | "local";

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
  /** The agent that recorded this answer for the decider. Absent on one the decider recorded themselves. */
  recordedByAgent?: RecordedByAgent | null;
  /** True when the decider was not sure and went with the grading; left out otherwise. */
  trustedGrading?: boolean;
}

/** The agent that recorded a decider's answer for them, after the decider gave it somewhere else. Only on a decision that only its decider reads. */
export interface RecordedByAgent {
  /** The name of the device whose token made the call, such as "decide on Sam's Mac". */
  computer: string | null;
  /** The T3 Code thread the agent ran in, when it said. */
  thread: ThreadId | null;
  /** What the decider wrote that gave the answer, as the agent copied it. */
  personSaid: string;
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
  /** Who handed it in, and from which computer. The register fills it in. Absent on a grading kept before it was recorded. */
  gradedBy?: GradedBy | null;
  /** When the job it came from was queued. Absent on one handed in without a job. */
  askedAt?: string | null;
}

export interface GradedBy {
  login: Login;
  /** That computer's name. Null when it was handed in without a computer. */
  computer: string | null;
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

/**
 * Seven whole numbers from 0 to 10; 10 is the good end of each. A grading
 * made before the long term value existed has no `longTerm`.
 */
export interface Scores {
  fit: number;
  longTerm?: number;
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
export type GradingEffort = "medium" | "high" | "xhigh";
/** How much thought grading a decision needs, as whoever filed it said. */
export type GradingDepth = "full" | "simple" | "trivial";
/** Which of a computer's two grading models grades a decision. */
export type GraderTier = "top" | "standard";
export type Letter = "A" | "B" | "C" | "D" | "F";

export type StaleReason =
  | { reason: "readAtChanged" }
  | { reason: "pullRequestMoved"; repo: Repo; number: number; head: CommitSha }
  | { reason: "optionNotGraded"; option: OptionId }
  | { reason: "optionGone"; option: OptionId }
  /** Only in a view: a decision this one must agree with was answered after the grading. */
  | { reason: "linkedDecisionAnswered"; decision: DecisionId };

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
  /** How much thought grading needs. `full` unless the filer says otherwise. */
  gradingDepth: GradingDepth;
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
  /** Which grading model grades it. A job stored before there were two reads as `top`. */
  grader: GraderTier;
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
  /**
   * Its shape depends on the kind and is not a contract, but for two: a
   * `commented` event's `text`, and `gradingCancelled: true` on the
   * `statusChanged` event that says the grading that waited was cancelled
   * (core's `Event::grading_cancelled`).
   */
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
// Expectations (expectation/mod.rs, moves.rs, trace.rs). A due date is a
// day, written `2027-01-20`; it is over when that day ends in UTC.
// ---------------------------------------------------------------------------

/** One thing a person expects of another person or of a team, by a date. */
export interface Expectation {
  id: ExpectationId;
  /** What is expected, as one plain sentence. */
  what: string;
  /** Why, or what "complete" means here. May be empty. */
  why: string;
  expectedBy: Login;
  /** The agent that set it in that person's name, when one did. Absent when the person set it themselves. */
  setByAgent?: SetByAgent | null;
  expectedOf: Party;
  /** The date in force: the one asked for until the two agree, then the one agreed. */
  due: string;
  /** The date first asked for. */
  firstDue: string;
  /** The expectation this one serves, when it is a sub-expectation. */
  parent: ExpectationId | null;
  project: Repo | null;
  about: About[];
  state: State;
  /** Everything the two said to each other, oldest first. The first step is the proposal. */
  exchange: Step[];
  version: number;
  createdAt: string;
  updatedAt: string;
}

/** The agent that set or moved an expectation in a person's name. The person may not have seen the words before they were sent. */
export interface SetByAgent {
  /** The name of the device whose token made the call, such as "decide on Sam's Mac". */
  computer: string | null;
  /** The T3 Code thread the agent ran in, when it said. */
  thread: ThreadId | null;
}

/** Who an expectation is of. For a team, `answers` is its lead when it was filed. */
export type Party = { kind: "person"; login: Login } | { kind: "team"; team: TeamName; answers: Login };

export interface Team {
  name: TeamName;
  /** Its name as people write it, such as "Mobile". */
  title: string;
  lead: Login;
  /** The other people on it. The lead need not be listed. */
  members: Login[];
}

export type About =
  | { kind: "epic"; repo: Repo; number: number }
  | { kind: "issue"; repo: Repo; number: number }
  | { kind: "pullRequest"; repo: Repo; number: number }
  | { kind: "decision"; decision: DecisionId };

/** Where an expectation stands between the two parties. */
export type State =
  | { state: "proposed" }
  | { state: "asked" }
  /** `agreed`: the two had already agreed, and this asks to move the agreed date. */
  | { state: "countered"; due: string; agreed: boolean }
  | { state: "agreed" }
  | { state: "delivered" }
  | { state: "met"; on: string }
  | { state: "notMet" }
  | { state: "declined" }
  | { state: "withdrawn" };

/** How an expectation is doing. Worked out by the backend, never stored. */
export type Standing =
  | "unanswered"
  | "onTrack"
  | "atRisk"
  | "late"
  | "met"
  | "metLate"
  | "notMet"
  | "declined"
  | "withdrawn";

/** One thing either party said or did. */
export interface Step {
  setByAgent?: SetByAgent | null;
  kind: StepKind;
  by: Login;
  at: string;
  /** The date the step names: the one proposed, agreed, offered or kept. */
  due: string | null;
  /** What they wrote: a reason, a follow-up, a reply or a note. */
  note: string | null;
  /** What an explanation points at as the cause, when it names one. */
  because: Cause | null;
}

export type StepKind =
  | "proposed"
  | "agreed"
  | "declined"
  | "countered"
  | "asked"
  | "answered"
  | "accepted"
  | "held"
  | "delivered"
  | "confirmed"
  | "notYet"
  | "missed"
  | "explained"
  | "withdrawn";

export type Cause = { kind: "expectation"; expectation: ExpectationId } | { kind: "decision"; decision: DecisionId };

export interface NewExpectation {
  what: string;
  why: string;
  expectedOf: NewParty;
  due: string;
  parent: ExpectationId | null;
  project: Repo | null;
  about: About[];
}

/** For a team the store fills in who answers: the team's lead. */
export type NewParty = { kind: "person"; login: Login } | { kind: "team"; team: TeamName };

/** One move on an expectation. Each is one side's alone (moves.rs has the table). */
export type Move =
  | { move: "agree" }
  | { move: "decline"; reason: string }
  | { move: "ask"; question: string }
  | { move: "counter"; due: string; reason: string | null }
  | { move: "answer"; text: string }
  | { move: "accept" }
  | { move: "hold"; reason: string | null }
  | { move: "propose"; due: string; note: string | null }
  | { move: "deliver"; note: string | null }
  | { move: "notYet"; reason: string }
  | { move: "confirm" }
  | { move: "miss"; note: string | null }
  | { move: "explain"; note: string; because: Cause | null }
  | { move: "withdraw"; reason: string | null };

export type MoveKind = Move["move"];

/** One of the two sides of an expectation. */
export type Role = "expectedBy" | "expectedOf";

/** What is wrong with one expectation, seen from the one it serves. */
export type Trouble = "late" | "notMet" | "metLate" | "declined" | "neverAgreed" | "dateMoved" | "dueAfterParent";

/** Why an expectation is late or was not met, down to where it slipped first. */
export interface Trace {
  of: ExpectationId;
  /** The expectation, then the sub-expectations in trouble beneath it, each right after the one it serves. */
  steps: TraceStep[];
  /** Where the trace ends: the expectations in trouble with nothing in trouble beneath them. */
  causes: ExpectationId[];
  /** The decisions named as a cause anywhere in the trace. */
  decisions: DecisionId[];
  /** True when the chain goes deeper than the trace follows. */
  truncated: boolean;
}

export interface TraceStep {
  expectation: ExpectationId;
  /** 0 for the expectation asked about, 1 for its sub-expectations. */
  depth: number;
  what: string;
  expectedBy: Login;
  expectedOf: Party;
  due: string;
  firstDue: string;
  standing: Standing;
  daysLate: number | null;
  troubles: Trouble[];
  /** True when the expectation it serves named it as the cause. */
  named: boolean;
  explanations: Explanation[];
}

export interface Explanation {
  setByAgent?: SetByAgent | null;
  by: Login;
  at: string;
  note: string;
  because: Cause | null;
}

// ---------------------------------------------------------------------------
// Questions (question/mod.rs, moves.rs, notice.rs). Core's names with
// `Question` in front where an expectation has a type of the same name
// (`State`, `Step`, `Move`, `Role`), and `QuestionAnswer` for core's
// `question::Answer`, because a decision's `Answer` has the plain name.
// ---------------------------------------------------------------------------

/** One plain question a person asks another person or a team. */
export interface Question {
  id: QuestionId;
  /** The question, as one line that ends in a question mark. */
  question: string;
  /** What whoever is asked needs to know to answer. May be empty. */
  context: string;
  askedBy: Login;
  /** For a team, `answers` is its lead when the question was asked. */
  askedOf: Party;
  /** Short answers to pick from, such as "Yes" and "No". May be empty. */
  choices: string[];
  project: Repo | null;
  /** What waits on the answer. */
  blocks: About[];
  /** The T3 Code threads to tell when it is answered. */
  threads: ThreadId[];
  state: QuestionState;
  /** Everything the two said about it, oldest first. The first step is the asking. */
  exchange: QuestionStep[];
  /** How many times it has been answered: one more each time the answer is changed. */
  answers: number;
  /** Which answer the threads were told of, and by which computer. null until one takes that on. */
  told: Told | null;
  version: number;
  createdAt: string;
  updatedAt: string;
}

/** Where a question stands between the two. */
export type QuestionState =
  | { state: "asked" }
  /** Whoever is asked asked something back. It waits on the asker. */
  | { state: "clarifying" }
  | { state: "answered"; answer: QuestionAnswer }
  | { state: "withdrawn" };

/** The answer: one of the choices, the answerer's own words, or a choice with a note. */
export interface QuestionAnswer {
  /** The choice picked, as its place in `choices`: 0 for the first. null for their own words. */
  choice: number | null;
  /** Their own words, or a note beside the choice. null for a choice alone. */
  text: string | null;
  by: Login;
  at: string;
}

/** Which answer the threads of a question were told of. */
export interface Told {
  /** The question's `answers` count when a computer took it. */
  answer: number;
  /** The computer that took it. */
  by: DeviceId;
  at: string;
  /** What was told before this, kept so that a failed sending can be given back. */
  before: ToldBefore | null;
}

export interface ToldBefore {
  answer: number;
  by: DeviceId;
  at: string;
}

/** One thing either of the two said or did. */
export interface QuestionStep {
  kind: QuestionStepKind;
  by: Login;
  at: string;
  /** The choice an answer picked. null for every other step. */
  choice: number | null;
  /** What they wrote: an answer, a note, what was asked back, a reply, added context or a reason. */
  text: string | null;
}

export type QuestionStepKind = "asked" | "answered" | "askedBack" | "clarified" | "context" | "withdrawn";

export interface NewQuestion {
  question: string;
  context: string;
  askedOf: NewParty;
  choices: string[];
  project: Repo | null;
  blocks: About[];
  threads: ThreadId[];
}

/** One move on a question. Each is one side's alone (moves.rs has the table). */
export type QuestionMove =
  | { move: "answer"; choice: number | null; text: string | null }
  | { move: "askBack"; question: string }
  | { move: "clarify"; text: string }
  | { move: "addContext"; text: string }
  | { move: "withdraw"; reason: string | null };

export type QuestionMoveKind = QuestionMove["move"];

/** One of the two sides of a question. */
export type QuestionRole = "asker" | "asked";

// ---------------------------------------------------------------------------
// The roadmap (roadmap/mod.rs, area.rs, change.rs, way.rs, progress.rs).
// Core's names, with `Epic` or `Roadmap` in front where another record has a
// type or a field of the same name (`Source`, `Item`, `Join`, `Held`,
// `Observed`, `Skipped`, `StateKind`, `Area`: a decision's `area` is a part
// of a project).
// ---------------------------------------------------------------------------

/** Who made an epic, a category or a join: a person, the import of a GitHub epic issue, or the automatic grouping. */
export type RoadmapSource = { kind: "person"; login: Login } | { kind: "import" } | { kind: "machine" };

/** One GitHub issue. */
export interface IssueRef {
  repo: Repo;
  number: number;
}

/** Something that belongs to an epic. An issue or a pull request is on GitHub; the rest are in this register. */
export type EpicItem =
  | { kind: "issue"; repo: Repo; number: number }
  | { kind: "pullRequest"; repo: Repo; number: number }
  | { kind: "decision"; decision: DecisionId }
  | { kind: "question"; question: QuestionId }
  | { kind: "expectation"; expectation: ExpectationId };

/** One of the three areas of the team's work. `ROADMAP_AREA_LABEL` has the words. */
export type RoadmapArea = "mobile" | "platform" | "core";

/** Every area, in the order they are listed (core's `Area::ALL`). */
export const ROADMAP_AREAS: readonly RoadmapArea[] = ["mobile", "platform", "core"];

/** Where an issue or a pull request stands on GitHub, as an app saw it. */
export type GithubState = "open" | "completed" | "notPlanned" | "duplicate" | "merged" | "closed";

/** What an app last saw of an issue or a pull request that belongs to an epic. Not the truth, only the last thing seen. */
export interface Sighting {
  title: string;
  state: GithubState;
  /** When it was merged or closed, while it is and GitHub said. */
  closedAt: string | null;
  /** When this was first seen. */
  observedAt: string;
}

/** One item that belongs to an epic, with who joined it and when. */
export interface EpicJoin {
  item: EpicItem;
  by: RoadmapSource;
  at: string;
  /** For an issue or a pull request: what an app last saw of it. Left out until one reported it, and for the register's own records. */
  seen?: Sighting;
}

/** Tagged by `state`. */
export type EpicState = { state: "open" } | { state: "done"; at: string } | { state: "dropped"; at: string };

/** The three states an epic can be put in, without the time. */
export type EpicStateKind = EpicState["state"];

/** Which fields a person has set by hand. The import and the automatic grouping never change a held field. */
export interface EpicHeld {
  title: boolean;
  summary: boolean;
  category: boolean;
  state: boolean;
  project: boolean;
  /** The GitHub issue that is the epic. */
  anchor: boolean;
  /** The areas it is in (or that it is in none, so they are guessed). */
  areas: boolean;
  /** The version it is planned for (or that it has none, so it is guessed from its milestone). */
  release: boolean;
}

/** Which fields of a category a person has set by hand. The automatic grouping never changes a held field. */
export interface CategoryHeld {
  title: boolean;
  summary: boolean;
}

export interface SubIssues {
  total: number;
  done: number;
}

/** What an app last saw of an epic's GitHub issue. Not the truth, only the last thing seen. */
export interface EpicObserved {
  title: string;
  open: boolean;
  milestone: string | null;
  subIssues: SubIssues | null;
  url: string;
  /** When this was first seen. */
  observedAt: string;
}

/** A category of the roadmap. */
export interface Category {
  name: CategoryName;
  /** Its name as people write it, such as "PQAI". */
  title: string;
  summary: string | null;
  madeBy: RoadmapSource;
  held: CategoryHeld;
  createdAt: string;
  updatedAt: string;
}

/** One epic of the roadmap. */
export interface Epic {
  id: EpicId;
  title: string;
  summary: string | null;
  category: CategoryName | null;
  project: Repo | null;
  /** The areas set for it, each once, in the order of `ROADMAP_AREAS`. Empty when none: a screen then shows the one guessed from its project (`EpicView.areas`). */
  areas: RoadmapArea[];
  /** The version it is planned for, as people say it ("Platform v5.2.0"). Null when none was set: a screen then shows the one guessed from its milestone (`EpicView.release`). Not `version`, which counts its changes. */
  release: string | null;
  /** The GitHub issue that IS this epic, when it has one. */
  anchor: IssueRef | null;
  /** What belongs to it, in the order it was joined. */
  items: EpicJoin[];
  /** Items a person took out, kept so that they are not joined again automatically. */
  leftOut: EpicItem[];
  state: EpicState;
  madeBy: RoadmapSource;
  held: EpicHeld;
  observed: EpicObserved | null;
  version: number;
  createdAt: string;
  updatedAt: string;
}

/** An epic as it is made by hand. */
export interface NewEpic {
  title: string;
  summary?: string | null;
  category?: CategoryName | null;
  project?: Repo | null;
  anchor?: IssueRef | null;
  areas?: RoadmapArea[];
  /** The version it is planned for: one line of at most 60 characters. */
  release?: string | null;
}

/** One field of an epic set to a new value: `{"field":"category","value":"pqai"}`. */
export type EpicChange =
  | { field: "title"; value: string }
  | { field: "summary"; value: string | null }
  | { field: "category"; value: CategoryName | null }
  | { field: "project"; value: Repo | null }
  | { field: "anchor"; value: IssueRef | null }
  | { field: "state"; value: EpicStateKind }
  | { field: "areas"; value: RoadmapArea[] }
  | { field: "release"; value: string | null };

/** A part of an epic that a change is about. */
export type EpicField = EpicChange["field"] | "items";

/** A change that was not made, because a person had set that part of the epic by hand. */
export interface EpicSkipped {
  field: EpicField;
  reason: string;
}

/** The open decisions, questions and expectations in an epic's way. Worked out by the backend, never stored. */
export interface InTheWay {
  decisions: DecisionId[];
  questions: QuestionId[];
  expectations: ExpectationId[];
}

// Why an epic slipped (roadmap/slip.rs). Worked out by the backend, never
// stored, and only in an answer about one epic.

/** How an epic stands by the expectations tied to it. `SLIP_LEVEL_LABEL` has the words. */
export type SlipLevel = "late" | "atRisk" | "metLate" | "onTrack" | "noDates";

/** Why an epic is late or at risk: the causes first, then who waits on whom, then what happened in time order. */
export interface EpicSlip {
  level: SlipLevel;
  /** Where it slipped first and what held it up, the earliest first. */
  causes: SlipCause[];
  /** Who waits on whose answer now, the longest wait first. */
  waits: SlipWait[];
  /** What happened, oldest first. */
  events: SlipEvent[];
  /** Every expectation the causes, the waits and the events name. */
  expectations: SlipExpectation[];
  /** The decisions in its way or that held it up, in the order filed. */
  decisions: SlipDecision[];
  /** True when a chain goes deeper than the trace follows, or the oldest events were left out. */
  truncated: boolean;
}

export type SlipCause =
  /** An expectation where it slipped first. `chain` runs from the one tied to the epic down to it. */
  | { kind: "expectation"; expectation: ExpectationId; at: string; chain: ExpectationId[] }
  /** A decision that held it up: named as a cause, answered late, or open past the day it was needed by. */
  | { kind: "decision"; decision: DecisionId; at: string };

export interface SlipExpectation {
  id: ExpectationId;
  what: string;
  expectedBy: Login;
  expectedOf: Party;
  parent: ExpectationId | null;
  /** True when it is tied to the epic itself, not only beneath one that is. */
  tied: boolean;
  due: string;
  firstDue: string;
  standing: Standing;
  daysLate: number | null;
  /** Seen from the expectation it serves; for one tied to the epic, by itself. */
  troubles: Trouble[];
}

export interface SlipDecision {
  id: DecisionId;
  question: string;
  decider: Login;
  open: boolean;
  /** Open, and joined to the epic or blocking its GitHub issue. */
  inTheWay: boolean;
  /** The expectations whose explanation named it as the cause. */
  namedBy: ExpectationId[];
  neededBy: string | null;
  decidedAt: string | null;
  /** Days after the day it was needed by that it was answered, or has been open. */
  daysLate: number | null;
}

/** Someone who waits on someone else's answer. */
export interface SlipWait {
  /** An expectation, a question or a decision. */
  about: EpicItem;
  what: string;
  on: Login;
  /** null for a decision, which the epic waits on. */
  by: Login | null;
  since: string;
  overdue: boolean;
}

/** One thing that happened. */
export type SlipEvent =
  | {
      kind: "dateMoved";
      expectation: ExpectationId;
      at: string;
      /** Who put the new date in force. */
      by: Login;
      /** Who offered the new date, when the other side offered it. */
      offeredBy: Login | null;
      from: string;
      to: string;
      /** Above zero when it moved later. */
      days: number;
      /** True when the two had agreed on the date before. */
      agreed: boolean;
      reason: string | null;
    }
  | { kind: "datePassed"; expectation: ExpectationId; at: string; due: string; agreed: boolean }
  | { kind: "declined"; expectation: ExpectationId; at: string; by: Login; reason: string | null }
  | { kind: "delivered"; expectation: ExpectationId; at: string; by: Login; daysLate: number | null }
  | { kind: "notYet"; expectation: ExpectationId; at: string; by: Login; reason: string | null }
  | { kind: "met"; expectation: ExpectationId; at: string; by: Login; on: string; daysLate: number | null }
  | { kind: "notMet"; expectation: ExpectationId; at: string; by: Login; note: string | null }
  | { kind: "explained"; expectation: ExpectationId; at: string; by: Login; note: string; because: Cause | null }
  | { kind: "decisionLate"; decision: DecisionId; at: string; neededBy: string }
  | { kind: "decided"; decision: DecisionId; at: string; by: Login; daysLate: number | null };

// ---------------------------------------------------------------------------
// Meetings (meeting/mod.rs): what was said in a meeting, drafted into
// decisions, expectations and questions for its owner to confirm. The meeting
// text never reaches a register; only the drafts do, each with a short quote.
// Core's `MeetingDraftState` and `DraftKind` keep their names here: an inbox
// draft's state is `DraftState`.
// ---------------------------------------------------------------------------

/** One meeting a person brought in, with the drafts a thread made of it. */
export interface Meeting {
  id: MeetingId;
  /** What the meeting was, as one line, such as "Platform standup". */
  title: string;
  /** When the meeting took place. */
  heldAt: string;
  source: MeetingSource;
  /** Who brought it in. Only this person sees it, and only this person confirms, edits or discards its drafts. */
  owner: Login;
  /** What the drafting thread said to the owner: what it left out and what it was unsure of. Plain text, never markup. Erased once no draft is new. */
  notes: string;
  /** How many things the drafting thread reported that were not kept. */
  skipped: number;
  /** In the order the thread reported them. */
  drafts: MeetingDraft[];
  /** Up by one with every edit, confirmation or discard. Expiry does not raise it. */
  version: number;
  createdAt: string;
  updatedAt: string;
}

/** Where a meeting's text came from. */
export type MeetingSource = "pasted" | "transcript" | "notes" | "transcriptAndNotes";

/** What kind of record a draft would become. */
export type DraftKind = "decision" | "expectation" | "question";

/** One draft of a meeting. */
export interface MeetingDraft {
  id: MeetingDraftId;
  kind: DraftKind;
  /** What it proposes and the words it came from, while it is new. null once it is confirmed, discarded or expired: then it is erased. */
  content: DraftContent | null;
  /** True when the owner changed the proposal. */
  edited: boolean;
  state: MeetingDraftState;
}

export interface DraftContent {
  proposal: DraftProposal;
  /** The words it came from, copied from the meeting text. */
  quote: string;
  /** Who said them, as the meeting text names them. May be empty. */
  saidBy: string;
}

/** Where a draft stands. Tagged by `state`. */
export type MeetingDraftState =
  | { state: "new" }
  | { state: "confirmed"; record: RecordRef; at: string }
  | { state: "discarded"; at: string }
  /** Nobody confirmed or discarded it within 14 days. */
  | { state: "expired"; at: string };

/** The record a confirmed draft became. Tagged by `kind`. */
export type RecordRef = { kind: "decision"; id: DecisionId } | { kind: "expectation"; id: ExpectationId } | { kind: "question"; id: QuestionId };

/** What a draft proposes: the parts of a decision, an expectation or a question that a meeting can say. A person completes the rest before confirming. */
export interface DraftProposal {
  kind: DraftKind;
  /** One line: the decision's question or the question (both end in a question mark), or what is expected. */
  text: string;
  /** Why it matters, what done means, or what the person asked needs to know. May be empty. */
  detail: string;
  /** The decider of a decision (a person only), whom an expectation is of, or whom a question is for. null when the meeting named nobody the register knows. */
  who: NewParty | null;
  /** That person as the meeting named them, such as "Bruno". May be empty. */
  whoNamed: string;
  /** By when, as a day (`2026-12-22`): an expectation's date, or when a decision's answer is needed. */
  due: string | null;
  /** A decision's options as the meeting named them, or a question's answers to pick. May be empty. */
  options: string[];
  project: Repo | null;
}

/** The record a person files from a draft, as they completed it. Tagged by `kind`, with the filing under `filing`. */
export type DraftFiling =
  | { kind: "decision"; filing: NewDecision }
  | { kind: "expectation"; filing: NewExpectation }
  | { kind: "question"; filing: NewQuestion };

/** A meeting as an app hands it in after its drafting thread finished: no meeting text, only the drafts. The UI never sends one. */
export interface NewMeeting {
  title: string;
  heldAt: string;
  source: MeetingSource;
  notes: string;
  skipped: number;
  drafts: NewMeetingDraft[];
}

export interface NewMeetingDraft {
  proposal: DraftProposal;
  quote: string;
  saidBy: string;
}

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
  /** Where deciding together stands. Only while colleagues are involved and it waits for its answer. */
  together?: TogetherView | null;
}

export interface TogetherView {
  state: TogetherState;
  /** The parties who have not chosen yet. */
  waitingFor: Login[];
  /** What making the final decision would record now. Null while no party can. */
  finalAnswer: Answer | null;
  /** The option an override can be asked for now. Only on a deadlock. */
  canOverride: OptionId | null;
  /** On a deadlock with no such option, why not, as one sentence. */
  overrideBlocked: string | null;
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
  /** Set by a tool for agents when it moves a decision from its person's computer. The app sends none. */
  moved?: MovedFrom | null;
}

/** Where a filing was moved from (moving.rs). Kept only for a call from an agent's device. */
export interface MovedFrom {
  from: DecisionId;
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
  /** Only decisions that wait on this person now, as decider or not: "Needs me". */
  waitsOn?: Login | null;
  status?: string | null;
  project?: Repo | null;
  text?: string | null;
  order?: ListOrder | null;
  cursor?: string | null;
  limit?: number | null;
}

/** `importance`: the team's decisions before the local ones, then the higher level, then the lower number. `frees`: what frees the most first, then as `importance`; "Decide these first" on Goals is the first few open decisions in it. */
export type ListOrder = "importance" | "recent" | "frees";

export type FieldChange =
  | { field: "question"; value: string }
  | { field: "whyItMatters"; value: string }
  | { field: "decider"; value: Login }
  | { field: "project"; value: Repo | null }
  | { field: "area"; value: string | null }
  | { field: "cannotBeUndone"; value: boolean }
  | { field: "gradingDepth"; value: GradingDepth }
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

/** Core's `CancelGradingRequest`: cancels the grading that waits for a computer. */
export interface CancelGradingRequest {
  reason: string | null;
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
  /** "Not sure, trusting AI grading": the answer must then be the option the grader picked. */
  trustedGrading?: boolean;
}

export interface RecordOutcomeResponse {
  decision: DecisionView;
  /** Each awaits confirmation; nothing runs until the decider confirms. */
  actions: Action[];
  summary: string;
}

/** One step of deciding with colleagues. The step's own fields sit beside `expectedVersion`. */
export type DecideTogetherRequest = { expectedVersion: number } & TogetherStep;

export interface DecideTogetherResponse {
  decision: DecisionView;
  /** What the final decision planned, awaiting confirmation. Empty after any other step. */
  actions: Action[];
  /** Null after any other step. */
  summary: string | null;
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
  /** The thread that closes it, for a call from an agent's device. The app never sends one. */
  thread?: ThreadId | null;
}

export interface ReplaceRequest {
  expectedVersion: number;
  by: DecisionId;
  /** Why, for the history. An agent has to give one, and so does anyone when colleagues decide it too. */
  reason?: string | null;
  /** The thread that closes it, for a call from an agent's device. The app never sends one. */
  thread?: ThreadId | null;
}

export interface NotADecisionRequest {
  expectedVersion: number;
  reason: string | null;
  /** The thread that closes it, for a call from an agent's device. The app never sends one. */
  thread?: ThreadId | null;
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
  | { subject: "inbox"; seq: number; at: string; draft: DraftId }
  /** An expectation was filed, or one of its two parties made a move. */
  | { subject: "expectation"; seq: number; at: string; expectation: ExpectationId; version: number }
  /** A question was asked, one of the two made a move on it, or a computer took its answer to tell its threads. */
  | { subject: "question"; seq: number; at: string; question: QuestionId; version: number }
  /** The roadmap changed: an epic, a category, what belongs to an epic, or a run of the automatic grouping. `epic` is set when the change was to that one epic only. Read the roadmap again. */
  | { subject: "roadmap"; seq: number; at: string; epic?: EpicId }
  /** One of the viewer's meetings was handed in, or a draft of it was edited, confirmed, discarded or expired. Sent only to its owner. */
  | { subject: "meeting"; seq: number; at: string; meeting: MeetingId }
  /** A run of a roadmap job ("What's left?") was asked for, taken, answered, failed or stopped. Read the runs a screen shows again. */
  | { subject: "roadmapRun"; seq: number; at: string; run: RoadmapRunId };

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
  /** A DCG team member, who reads every restricted decision. A service from before there were any leaves it out. */
  dcg?: boolean;
  device: Device | null;
}

export interface Person {
  login: Login;
  admin: boolean;
  /** A DCG team member, who reads every restricted decision. A service from before there were any leaves it out. */
  dcg?: boolean;
  /** May agree to override a deadlock. A service from before there were any leaves it out. */
  overrides?: boolean;
  /** The CTO: overriding their choice takes more people. */
  cto?: boolean;
  addedBy: Login | null;
  addedAt: string;
}

export interface PeopleResponse {
  people: Person[];
}

export interface AddPersonRequest {
  login: Login;
  /** Whether they are a DCG team member. Not given: as they are, and no for someone new. */
  dcg?: boolean;
  /** Whether they may agree to override a deadlock. Not given: as they are. */
  overrides?: boolean;
  /** Whether they are the CTO. Not given: as they are. */
  cto?: boolean;
}

export interface PersonResponse {
  person: Person;
}

/**
 * Who holds a device's token. An agent's token cannot answer a decision. A
 * feed token is another tool's, made by an admin: it reads the feed
 * (`GET /api/v1/feed`) and does nothing else.
 */
export type DeviceKind = "person" | "agent" | "feed";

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

/** An expectation with what is worked out about it for the caller. */
export interface ExpectationView {
  expectation: Expectation;
  /** How it is doing today, its sub-expectations taken into account. */
  standing: Standing;
  daysLate: number | null;
  /** Whose answer it waits on, when it waits on one. */
  waitsOn: Login | null;
  /** True when it has waited on that answer for too long. */
  responseOverdue: boolean;
  /** True when it belongs at the very top of what needs the caller, above every decision. */
  criticalForMe: boolean;
  /** Its sub-expectations, soonest date first. */
  subExpectations: ExpectationId[];
  /** The moves the caller can make now, in the order to offer them. */
  moves: MoveKind[];
}

export interface FileExpectationRequest {
  key: IdempotencyKey;
  expectation: NewExpectation;
  /** The thread that sets it, for a call from an agent's device. The app never sends one. */
  thread?: ThreadId | null;
}

export interface FileExpectationResponse {
  expectation: ExpectationView;
  alreadyExisted: boolean;
}

/** Sent as a query string. Answers with a `Page<ExpectationView>`, newest first. Open ones when `show` is not given. */
export interface ListExpectationsQuery {
  involves?: Login | null;
  waitsOn?: Login | null;
  team?: TeamName | null;
  parent?: ExpectationId | null;
  show?: ExpectationFilter | null;
  cursor?: string | null;
  limit?: number | null;
}

export type ExpectationFilter = "open" | "closed" | "all";

/** The move's own fields sit beside `version`: `{"version":3,"move":"counter","due":"2027-01-20"}`. */
export type MoveExpectationRequest = {
  version: number;
  /** The thread that makes the move, for a call from an agent's device. The app never sends one. */
  thread?: ThreadId | null;
} & Move;

export interface ExpectationResponse {
  expectation: ExpectationView;
}

export interface TeamsResponse {
  teams: Team[];
}

/** Creates a team, or replaces what it holds. The name is in the path. */
export interface PutTeamRequest {
  title: string;
  lead: Login;
  members: Login[];
}

export interface TeamResponse {
  team: Team;
}

/** A question with what is worked out about it for the caller. */
export interface QuestionView {
  question: Question;
  /** Whose answer it waits on, when it waits on one. */
  waitsOn: Login | null;
  /** True when it has waited on that answer for too long. */
  responseOverdue: boolean;
  /** True when it waits on the caller. */
  needsMe: boolean;
  /** The moves the caller can make now, in the order to offer them. */
  moves: QuestionMoveKind[];
}

export interface FileQuestionRequest {
  key: IdempotencyKey;
  question: NewQuestion;
}

export interface FileQuestionResponse {
  question: QuestionView;
  alreadyExisted: boolean;
}

/** Sent as a query string. Answers with a `Page<QuestionView>`, newest first. Open ones when `show` is not given. */
export interface ListQuestionsQuery {
  involves?: Login | null;
  waitsOn?: Login | null;
  /** With `true`, only those whose threads are still to be told the answer in force: answered, naming a thread, and taken by no computer for this answer. With `false`, only the others. */
  needsTelling?: boolean | null;
  show?: QuestionFilter | null;
  cursor?: string | null;
  limit?: number | null;
}

/** `open`: asked, or asked back. `closed`: answered or withdrawn. */
export type QuestionFilter = "open" | "closed" | "all";

/** The move's own fields sit beside `version`: `{"version":1,"move":"answer","choice":0}`. */
export type MoveQuestionRequest = { version: number } & QuestionMove;

export interface QuestionResponse {
  question: QuestionView;
}

/** How many issues and pull requests belong to an epic. */
export interface ItemCounts {
  issues: number;
  pullRequests: number;
}

/** Where one thing that belongs to an epic stands (core's `ItemState`). `ITEM_STATE_LABEL` has the words. */
export type ItemState = "open" | "done" | "dropped" | "unseen";

/** How many things are in each state. */
export interface Tally {
  done: number;
  open: number;
  dropped: number;
  /** Not seen yet: an issue or a pull request no app has reported. */
  unseen: number;
}

/** How far an epic has got: its items by state, all kinds together and by kind. */
export interface EpicProgress {
  all: Tally;
  issues: Tally;
  pullRequests: Tally;
  decisions: Tally;
  questions: Tally;
  expectations: Tally;
}

/** Where one item of an epic stands, and when it was done or dropped. */
export interface EpicItemState {
  item: EpicItem;
  state: ItemState;
  at: string | null;
}

/** How many epics are in each state. */
export interface EpicTally {
  done: number;
  open: number;
  dropped: number;
}

/** What a category (or "no category") adds up to, counting every one of its epics whatever the list shows. */
export interface Rollup {
  /** Every area of its epics, set or guessed, in the order of `ROADMAP_AREAS`. */
  areas: RoadmapArea[];
  epics: EpicTally;
  items: Tally;
  /** How many of its open epics have nothing in them yet. */
  emptyOpenEpics: number;
  /** The open decisions, questions and expectations in the way of any of its epics, each once, in filing order. */
  inTheWay: InTheWay;
}

/** An epic with what is worked out about it. */
export interface EpicView {
  epic: Epic;
  /** The open decisions, questions and expectations in its way. */
  inTheWay: InTheWay;
  /** How many of the expectations in its way are late or at risk today. */
  lateExpectations: number;
  counts: ItemCounts;
  /** The areas a screen shows: the ones set, or the one guessed from its project. */
  areas: RoadmapArea[];
  /** True when `areas` was guessed from its project. */
  areasGuessed: boolean;
  /** The version a screen shows: the one set, or the one guessed from the milestone of its GitHub issue. Null when there is neither. A service older than versions sends none. */
  release?: string | null;
  /** True when `release` was guessed from its milestone. */
  releaseGuessed?: boolean;
  /** Its items by state. */
  progress: EpicProgress;
  /** How far it has got, 0 to 100 (core's `percent_done`): 100 for one marked done; for an open one its done items out of those that still count, a dropped item counting in neither. Null for a dropped epic and for an open one with no work listed yet. */
  percent?: number | null;
  /** Where each item stands, in the order joined. Only in an answer about this one epic, like `slip`. */
  itemStates?: EpicItemState[];
  /** Its tasks: everything that belongs to it with its title and where it stands, what is left first, then what is done (newest first), then what was dropped. Only in an answer about this one epic. */
  tasks?: PartItem[];
  /** Why it slipped. Only in an answer about this one epic; a list leaves it out, and so does an older register. */
  slip?: EpicSlip;
}

/** One thing that belongs to an epic of a part of the roadmap, as the part's detail lists it (core's `PartItem`). */
export interface PartItem {
  /** The epic it belongs to. */
  epic: EpicId;
  item: EpicItem;
  /** For an issue or a pull request, what an app last saw of its title; for a decision or a question, its question; for an expectation, what is expected. Null when not known. */
  title: string | null;
  state: ItemState;
  /** When it was done, when that is known. Null while open or not read yet. */
  at: string | null;
}

/** What a part of the roadmap has done and has left, item by item (core's `PartDetail`). Only in a read with `detail`. */
export interface PartDetail {
  /** Its finished items, oldest first; those whose day is not known last. */
  done: PartItem[];
  /** The open items and those not read yet of its open epics, epic by epic in the order of the part's epics. */
  left: PartItem[];
  /** Its open epics with nothing in them yet, in the order of the part's epics. */
  emptyEpics: EpicId[];
  /** True when the viewer decides one of the open decisions in its way. */
  yours: boolean;
}

export interface CategoryView {
  category: Category;
  /** Open ones first, then by title. */
  epics: EpicView[];
  /** What every epic of the category adds up to (only those in the area asked for). */
  rollup: Rollup;
  /** What every epic of it has done and has left. Only in a read with `detail`. */
  detail?: PartDetail;
}

/** One version of the roadmap with its epics (core's `ReleaseView`). */
export interface ReleaseView {
  /** The version, as people say it: "Platform v5.2.0". Null for the one group of epics with no version. */
  release: string | null;
  /** Its epics the query asked for, in the order to list them. Each is among the epics of `categories` or `uncategorized`. */
  epics: EpicId[];
  /** What every epic of the version adds up to, whatever `epics` holds. */
  rollup: Rollup;
  /** How far the version has got, 0 to 100: the mean of its epics' shares. Null when every epic of it is dropped. */
  percent: number | null;
}

/** Every category in the order of their titles, then the epics in none. */
export interface RoadmapView {
  categories: CategoryView[];
  uncategorized: EpicView[];
  /** What every epic in no category adds up to (only those in the area asked for). */
  uncategorizedRollup: Rollup;
  /** What every epic in no category has done and has left. Only in a read with `detail`. */
  uncategorizedDetail?: PartDetail;
  /** The same epics laid out by version: those with an open epic first, by name and number; then the finished ones; last the epics with no version. Only in a read with `releases`. */
  releases?: ReleaseView[];
  /** The latest run of the automatic grouping. Null when the roadmap was never grouped automatically. */
  lastGrouping: LastGrouping | null;
}

// The automatic grouping (roadmap/grouping.rs, api/grouping.rs). The UI
// reads what a run did. It never builds a report or hands one in: only a
// computer that carries out decisions does, through the runner.

/** How many steps of a grouping report were skipped, by why. */
export interface GroupingSkipCounts {
  /** A person set the epic's category by hand. */
  held: number;
  /** A person took the item out of that epic. */
  takenOut: number;
  /** The issue or pull request is in another epic. Only a person moves one. */
  inAnotherEpic: number;
  /** It was there already. */
  alreadyThere: number;
  /** The epic to join to is done or dropped. */
  closedEpic: number;
  /** The same report joined the candidate to an epic already. */
  joinedTwice: number;
  /** The category named does not exist. */
  unknownCategory: number;
  /** The repository named for a new epic is not one the thread was given. The epic is made with no project. */
  unknownProject: number;
  /** Another rule refused it, such as an epic that is full. */
  refused: number;
  /** The epic has its areas already, or a person set them by hand. */
  areasSet: number;
}

/** One of the reasons a step was skipped. */
export type GroupingSkipKind = keyof GroupingSkipCounts;

/** What one grouping run did. */
export interface GroupingOutcome {
  categoriesMade: CategoryName[];
  epicsMade: EpicId[];
  /** How many items it joined to an epic. */
  joined: number;
  /** How many existing epics it put in a category. */
  categoriesSet: number;
  /** How many existing epics it gave their areas. */
  areasSet: number;
  /** How many candidates the thread said it chose to join to nothing. */
  leftAlone: number;
  skipped: GroupingSkipCounts;
}

/** Where a grouping run stands. Tagged by `state`. `notes` is plain text, never markup. */
export type GroupingState =
  | { state: "running" }
  | { state: "done"; outcome: GroupingOutcome; notes: string; finishedAt: string }
  | { state: "failed"; error: string; at: string };

/** The latest grouping run as a screen shows it. */
export interface LastGrouping {
  id: string;
  /** Whose computer ran it. */
  startedBy: Login;
  /** That computer's name. */
  computer: string;
  /** True when that person asked for it ("Group now"). */
  requestedByPerson: boolean;
  startedAt: string;
  state: GroupingState;
  /** How many candidates its thread was given. */
  candidates: number;
  /** How many things were left out because there were too many. */
  leftOutCount: number;
  /** How many issues and pull requests were left out because someone outside the project wrote them. */
  untrustedCount: number;
  /** When the next run may start by itself. Null when it may now. */
  nextAllowedAt: string | null;
  /** When a person may next ask for a run. Null when they may now. */
  nextByPersonAt: string | null;
}

/** A computer's hold on a piece of work: core's `Claim`. */
export interface WorkClaim {
  device: string;
  computer: string;
  claimedAt: string;
  expiresAt: string;
}

/** One thing in no epic, as the grouping thread is shown it. `ref` is how a report names it. */
export interface GroupingCandidate {
  ref: string;
  kind: EpicItem["kind"];
  title: string;
  labels: string[];
  milestone: string | null;
  project: Repo | null;
}

/** Everything the grouping thread is given. Mirrors core's `GroupingInput`; only the mock builds one. */
export interface GroupingInput {
  categories: { name: CategoryName; title: string; summary: string | null }[];
  epics: {
    id: EpicId;
    title: string;
    summary: string | null;
    category: CategoryName | null;
    project: Repo | null;
    /** The areas set for it; only an epic with none may be given some. */
    areas: RoadmapArea[];
    state: EpicStateKind;
    items: number;
    examples: string[];
  }[];
  candidates: GroupingCandidate[];
  leftOutCount: number;
  untrustedCount: number;
}

/** One run of the automatic grouping, as the register stores it. Mirrors core's `GroupingRun`; only the mock holds one. */
export interface GroupingRun {
  id: string;
  startedBy: Login;
  requestedByPerson: boolean;
  startedAt: string;
  claim: WorkClaim;
  state: GroupingState;
  thread: string | null;
  model: string | null;
  /** True when the run failed and its computer said no thread was ever started for it. The next run then waits the short gap only. */
  noThread: boolean;
  input: GroupingInput;
}

/** One thing a grouping report joins: the epic (`R-3`, or the key of an epic the same report makes) and the candidate's `ref`. */
export interface GroupingJoinEntry {
  epic: string;
  item: string;
}

/** The report a grouping thread returns. Mirrors core's `GroupingReport`; only the mock builds one. */
export interface GroupingReport {
  newCategories: { name: string; title: string; summary: string }[];
  newEpics: { key: string; title: string; summary: string; category: string; project: string }[];
  joins: GroupingJoinEntry[];
  categoriesSet: { epic: string; category: string }[];
  /** Existing epics with no areas given some: words `mobile`, `platform`, `core`. */
  areasSet: { epic: string; areas: string[] }[];
  leftAlone: number;
  notes: string;
}

/** `open`: still open. `closed`: done or dropped. */
export type EpicFilter = "open" | "closed" | "all";

/** Sent as a query string. Open epics when `show` is not given; every area when `area` is not. */
export interface ReadRoadmapQuery {
  show?: EpicFilter | null;
  /** Only the epics in this area, set or guessed. */
  area?: RoadmapArea | null;
  /** With each part's detail (`CategoryView.detail`, `RoadmapView.uncategorizedDetail`). */
  detail?: boolean | null;
  /** With the epics laid out by version (`RoadmapView.releases`). The Goals screen asks for it; the Roadmap screen does not. */
  releases?: boolean | null;
  /** Only with `releases`: lay out by version only the epics in this category. The categories of the answer stay as they are. */
  category?: CategoryName | null;
}

/** What an app saw of one issue or pull request of an epic on GitHub (core's `EpicItemReport`). Only the mock takes one. */
export interface EpicItemReport {
  item: EpicItem;
  title: string;
  state: GithubState;
  closedAt: string | null;
  observedAt: string;
}

export interface CreateEpicRequest {
  key: IdempotencyKey;
  epic: NewEpic;
}

export interface CreateEpicResponse {
  epic: EpicView;
  alreadyExisted: boolean;
}

export interface EpicResponse {
  epic: EpicView;
}

export interface UpdateEpicRequest {
  version: number;
  changes: EpicChange[];
}

export interface UpdateEpicResponse {
  epic: EpicView;
  /** Empty for a person's own changes. */
  skipped: EpicSkipped[];
}

export interface JoinEpicRequest {
  version: number;
  item: EpicItem;
  /** For an issue or a pull request that is in another epic: true takes it out of that one in the same step. */
  move?: boolean;
}

export interface JoinEpicResponse {
  epic: EpicView;
  skipped: EpicSkipped | null;
  /** The epic the item was taken out of in the same step, when it was moved. */
  movedFrom: EpicId | null;
}

export interface LeaveEpicRequest {
  version: number;
  item: EpicItem;
}

export interface PutCategoryRequest {
  title: string;
  summary?: string | null;
}

export interface CategoryResponse {
  category: Category;
}

/** A meeting as its owner sees it: drafts left for too long are shown expired, with what they held erased. */
export interface MeetingView {
  meeting: Meeting;
  /** How many drafts still wait for the owner. */
  newDrafts: number;
  /** When the drafts still waiting expire. */
  expiresAt: string;
}

/** `open`: with a draft that still waits for the owner. */
export type MeetingFilter = "open" | "all";

/** Sent as a query string. Answers with a `Page<MeetingView>` of the caller's own meetings, newest first. Open ones when `show` is not given. */
export interface ListMeetingsQuery {
  show?: MeetingFilter | null;
  cursor?: string | null;
  limit?: number | null;
}

export interface MeetingResponse {
  meeting: MeetingView;
}

/** Replaces what a new draft proposes. Its kind stays. */
export interface EditMeetingDraftRequest {
  expectedVersion: number;
  proposal: DraftProposal;
}

/** Confirms a new draft: the record is filed by the caller. Without `filing`, the draft's own proposal is filed as it stands, which an expectation or a question can be and a decision cannot. */
export interface ConfirmMeetingDraftRequest {
  expectedVersion: number;
  filing?: DraftFiling | null;
}

export interface ConfirmMeetingDraftResponse {
  meeting: MeetingView;
  /** The record the draft became. */
  record: RecordRef;
  /** The decision, when the record is one. */
  decision: DecisionView | null;
}

export interface DiscardMeetingDraftRequest {
  expectedVersion: number;
}

/** Hands in a meeting with its drafts. Only the app on the owner's own computer sends it; the UI never does. */
export interface FileMeetingRequest {
  key: IdempotencyKey;
  meeting: NewMeeting;
}

export interface FileMeetingResponse {
  meeting: MeetingView;
  alreadyExisted: boolean;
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
// Slack nudges (nudge/mod.rs, api/nudges.rs). The team's service sends a
// direct message in Slack when an expectation or a question lands on
// someone, and again as its date nears and when it passes. The UI shows
// and changes the viewer's own settings only; it never sends a nudge.
// ---------------------------------------------------------------------------

/** The hours of the day, in the person's own time zone, when nothing is sent. */
export interface QuietHours {
  /** The hour quiet starts, 0 to 23: 19 is from 19:00. */
  from: number;
  /** The hour quiet ends, 0 to 23. The same as `from` means no quiet hours at night. */
  to: number;
  /** Saturdays and Sundays are quiet all day. */
  weekends: boolean;
}

/** How one person wants to be nudged. Each person sets their own. */
export interface NudgeSettings {
  login: Login;
  /** Nothing is sent without one. */
  slackUser: SlackUserId | null;
  /** True while they want nudges. */
  on: boolean;
  /** An IANA name such as `Europe/Berlin`. One the service does not know counts as UTC. */
  timeZone: string;
  quiet: QuietHours;
  /** Since when nudges have been on for this Slack account. Nothing before is nudged about. */
  since: string | null;
  /** Why the last nudge could not reach them, in one sentence. */
  problem: string | null;
  /** 0 until they first change anything. */
  version: number;
  updatedAt: string | null;
}

/** What the viewer sends to change their settings. */
export interface NudgeChange {
  /** null unlinks the account. */
  slackUser: SlackUserId | null;
  /** Needs a Slack member ID. */
  on: boolean;
  timeZone: string;
  quiet: QuietHours;
}

/** Why a nudge was sent. Words in `lib/nudgeText.ts`. */
export type NudgeKind = "welcome" | "arrived" | "answerOverdue" | "dueSoon" | "overdue";

/** Where one nudge stands. Words in `lib/nudgeText.ts`. */
export type NudgeState = "sending" | "sent" | "failed" | "unreachable" | "unknown";

/** What a nudge is about. Core's `nudge::Subject`. */
export type NudgeSubject =
  | { kind: "expectation"; expectation: ExpectationId }
  | { kind: "question"; question: QuestionId };

/** One nudge the service sent or set out to send. The text of a message is never kept. */
export interface NudgeRecord {
  key: string;
  to: Login;
  kind: NudgeKind;
  /** null for a welcome. */
  about: NudgeSubject | null;
  state: NudgeState;
  /** The keys of other nudges this one stood for. */
  covers: string[];
  claimedAt: string;
  finishedAt: string | null;
  attempts: number;
  reason: string | null;
}

/** Answer of `readNudgeSettings` and `putNudgeSettings`. */
export interface NudgeSettingsView {
  /** The viewer's settings, or the defaults when they never set any. */
  settings: NudgeSettings;
  /** True when the team's service is set up to send Slack messages. While false nothing is sent. */
  delivery: boolean;
  /** The nudges set out for the viewer lately, newest first. */
  recent: NudgeRecord[];
}

/** Body of `putNudgeSettings`: the settings as they should be, at the version the viewer read. */
export interface PutNudgeSettingsRequest extends NudgeChange {
  /** 0 when none were ever set. */
  expectedVersion: number;
}

// ---------------------------------------------------------------------------
// Defined by the UI. Core has no counterpart yet; the contract table in
// `api.ts` lists the commands that carry these.
// ---------------------------------------------------------------------------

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


/**
 * Defined by the UI. Answer of `decisions_preview_move`: what to look at before a local decision is moved to the
 * team's register. Core's `MovePreview`, without the text itself.
 */
export interface MoveWarnings {
  id: DecisionId;
  /** The version it was worked out from. */
  version: number;
  /** What stays on this computer besides its grading, history and comments, which always do. One sentence or two each. */
  staysBehind: string[];
  /** Decisions its text names that not all of its new readers can open. */
  mentions: { place: string; decision: DecisionId }[];
  /** Wording that suggests it holds something that is not public. It finds words only, so none is no promise. */
  securitySigns: { place: string; words: string }[];
}

/** Defined by the UI. Body of `decisions_ask_follow_up`. */
export interface FollowUpRequest {
  text: string;
}

/**
 * Defined by the UI. Body of `decisions_prepare_question`: a question the
 * person wants put to a teammate as a decision, prepared by a T3 Code thread,
 * in place of the plain question.
 */
export interface PrepareQuestionRequest {
  question: string;
  context: string;
  /** The person asked, who becomes the decision's decider. A team is not offered. */
  askedOf: Login;
  /** The repository the thread reads, in its T3 Code project on this computer. */
  project: Repo;
  /** What waits on the answer. */
  blocks: About[];
}

/** Defined by the UI. Answer of `decisions_prepare_question`. */
export interface PrepareQuestionResponse {
  /** The thread that prepares the decision. */
  thread: ThreadId;
}

/**
 * Defined by the UI. Body of `decisions_task_expectation`: an expectation of
 * the viewer's that they want a T3 Code thread on this computer to work on.
 */
export interface TaskExpectationRequest {
  /** The expectation. It must be open, and expected of the viewer. */
  id: ExpectationId;
  /** Which T3 Code starts the thread: this computer's, or the one on another computer PR Status is connected to. */
  on: TaskTarget;
  /** The T3 Code project the thread is started in, as `decisions_expectation_tasking` listed it: its folder on this computer, or T3 Code's id of it on the other one. */
  project: string;
  /** What the person adds for the thread. May be empty. */
  note: string;
}

/** Defined by the UI. Which T3 Code a tasked thread is started in. */
export type TaskTarget = "thisComputer" | "otherComputer";

/** Defined by the UI. Answer of `decisions_task_expectation`. */
export interface TaskExpectationResponse {
  /** The thread that works on it. */
  thread: ThreadId;
}

/** Defined by the UI. One of T3 Code's projects on this computer, to start a thread in. */
export interface T3ProjectChoice {
  /** Its folder. */
  root: string;
  /** The GitHub repository it is a clone of, when its origin says. */
  repo: string | null;
}

/** Defined by the UI. One of the projects of the T3 Code on another computer, to start a thread in. */
export interface OtherProjectChoice {
  /** T3 Code's id of the project there: what a request names. */
  id: string;
  /** What T3 Code calls it. */
  title: string;
  /** Its folder on that computer. */
  root: string;
  /** The GitHub repository it is a clone of, when T3 Code says so. */
  repo: string | null;
}

/** Defined by the UI. The T3 Code on another computer, as far as starting a thread there goes. */
export interface OtherComputerChoice {
  /** What that T3 Code calls itself, else its host name. */
  label: string;
  /** Its projects, in T3 Code's order. Empty with `message` set. */
  projects: OtherProjectChoice[];
  /** Why its projects could not be read, in one plain sentence, when they could not. */
  message: string | null;
}

/** Defined by the UI. A thread this computer started for an expectation. */
export interface TaskedThread {
  /** The thread. null when T3 Code gave no clear answer to the start: a thread may run all the same. */
  thread: ThreadId | null;
  /** The folder of the T3 Code project it was started in. */
  project: string;
  /** The other computer it was started on, as that T3 Code calls itself. null for a thread on this computer. */
  environment: string | null;
  startedAt: string;
}

/** Defined by the UI. Answer of `decisions_expectation_tasking`: what "Task an agent" has to offer for one expectation on this computer. */
export interface ExpectationTasking {
  /** T3 Code's projects on this computer, in its order. null when T3 Code is not installed here, or its projects could not be read. */
  projects: T3ProjectChoice[] | null;
  /** The T3 Code on another computer, when one is connected with a sign-in that can start threads. null otherwise. */
  other: OtherComputerChoice | null;
  /** The threads this computer started for the expectation, here or on the other computer, newest first. */
  started: TaskedThread[];
}

/**
 * Changes who can read a decision. Only its decider may. Core's `ChangeTypeRequest`, which the service takes with
 * `team` or `restricted`; the app also moves a decision to this computer with `local`, and one of this computer to the
 * team's register with either of the others.
 */
export interface ChangeTypeRequest {
  expectedVersion: number;
  visibility: Visibility;
}

/**
 * Defined by the UI. How the app reaches the team's decisions service.
 * `connected`: signed in and answering. `signedOut`: no device token, or
 * the service refused it. `unreachable`: the address did not answer.
 * `notSetUp`: no address yet. Local decisions work in every state.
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
  /** Run here the gradings someone asked for of decisions filed from this computer. Nothing is graded unless someone asks. The name is kept from when every new decision was graded. */
  gradeNewDecisions: boolean;
  /** "Group the roadmap on this computer". Off by default, and it does nothing while `enabled` is off. */
  groupRoadmap: boolean;
  /** "Draft from meetings on this computer". Off by default, and it does nothing while `enabled` is off. */
  draftMeetings: boolean;
  /** "Answer “What's left?” on this computer". Off by default, and it does nothing while `enabled` is off. */
  answerWhatsLeft: boolean;
  /** "Run QA on this computer". Off by default, and it does nothing while `enabled` is off. */
  runQa: boolean;
}

/** Defined by the UI. Body of `decisions_bring_in_meeting`: pasted meeting text, kept on this computer until the runner drafts it. */
export interface BringInMeetingRequest {
  title: string;
  /** RFC 3339. */
  heldAt: string;
  /** The transcript or notes. At most 200,000 characters. */
  text: string;
}

/** Defined by the UI. Where a meeting on this computer stands before its drafts reach the register. */
export type MeetingQueueState = "waiting" | "drafting" | "failed";

/** Defined by the UI. A meeting whose text is on this computer: waiting to be drafted, being drafted, or whose drafting failed. */
export interface MeetingQueueEntry {
  /** A local id, such as `mq_3f2a`. */
  id: string;
  title: string;
  heldAt: string;
  source: MeetingSource;
  /** The length of the text kept here. */
  chars: number;
  arrivedAt: string;
  state: MeetingQueueState;
  /** True for a meeting read from Google Meet that waits for the person to press "Draft it": text they did not choose reaches no thread before they say so. */
  needsApproval: boolean;
  /** One sentence: why it waits ("Turn on …", "Today's cap of new threads is reached."), or why it failed. */
  reason: string | null;
  /** When its text is deleted from this computer at the latest: 24 hours after it arrived. */
  forgetAt: string;
}

/** Defined by the UI. Answer of `decisions_meeting_queue`. */
export interface MeetingQueue {
  entries: MeetingQueueEntry[];
}

/**
 * Defined by the UI. How reading Google Meet goes on this computer.
 * `notAvailable`: the team's service hands out no Google client (and the app's config names none). `unavailable`: Google
 * could not be reached or refused, said in `message`.
 */
export type GoogleMeetState = "notAvailable" | "signedOut" | "signedIn" | "unavailable";

/** Defined by the UI. Which meetings are read from Google Meet. */
export interface GoogleReadingSettings {
  /** Read every meeting the person organizes. */
  organized: boolean;
  /** Meeting codes such as `abc-mnop-xyz`. The form also takes a Meet link and sends its code. */
  series: string[];
}

/** Defined by the UI. Answer of the `decisions_google*` commands. */
export interface GoogleMeetStatus {
  state: GoogleMeetState;
  /** Who is signed in. */
  email: string | null;
  /** True when Gemini notes can be read (the Drive permission was granted). */
  notes: boolean;
  reading: GoogleReadingSettings;
  lastReadAt: string | null;
  /** One plain sentence for `notAvailable` and `unavailable`. */
  message: string | null;
  /**
   * A Google sign-in is kept on this computer. True while signed in, and also while it cannot be used
   * because there is no Google client (`notAvailable`): "Sign out of Google" is then still offered.
   */
  signInKept: boolean;
}

/**
 * Defined by the UI. The payload of the Tauri event `decisions-changed`:
 * core's `ChangeEvent` (for the team's service and the local store
 * alike), or a change of the connection.
 */
export type DecisionsChange = ChangeEvent | { subject: "connection"; connection: DecisionsConnection };

// Runs of roadmap jobs ("What's left?"): core's `roadmap/runs/` and `api/runs.rs`.
export * from "./runTypes";
import type { RoadmapRunId } from "./runTypes";
