// Runs of roadmap jobs, such as "What's left?" and QA: core's
// `roadmap/runs/` (with `qa.rs`) and `api/runs.rs`, field for field. Re-exported from `types.ts`; kept in a
// file of their own so that the roadmap's own types stay as they are.

import type { CategoryName, EpicId, ExpectationId, Login, QuestionId, Repo, DecisionId, EpicStateKind, RoadmapArea, SubIssues, WorkClaim } from "./types";

/** The id of one run, such as `run_4`. */
export type RoadmapRunId = string;

/** What a run is asked to do. Each kind has its own input, report and answer. */
export type RunKind = "whatsLeft" | "qa";

/** What a run is about: one epic, one category with its open epics, or (QA only) every open epic, or every open epic of one area when `area` names one (left out of the JSON otherwise). */
export type RunScope = { kind: "epic"; epic: EpicId } | { kind: "category"; category: CategoryName } | { kind: "everything"; area?: RoadmapArea };

/** A part of the QA material a QA run can be asked to run: core's `QaPart`. */
export type QaPart = "testSuite" | "swiftPlan" | "kotlinPlan";

/** What a person asks a QA run to test: core's `QaAsk`. A null branch is the one core suggests from the epics' milestones, else the default branch. */
export interface QaAsk {
  branch: string | null;
  parts: QaPart[];
}

/** Where a check comes from: core's `CheckSource`. */
export type CheckSource = "testSuite" | "swiftPlan" | "kotlinPlan" | "other";

/** How a check came out: core's `Verdict`. Shown in words, never by colour alone. */
export type Verdict = "pass" | "fail" | "blocked" | "notRun";

/** The kind of network a QA run's checks ran on: always a local one. */
export type QaNetworkKind = "local";

/** The network a QA run's checks ran on. */
export interface QaNetwork {
  kind: QaNetworkKind;
  nodes: number;
  /** The version, or image, of Platform; empty when not known. */
  platform: string;
  /** The version, or image, of Dash Core; empty when not known. */
  core: string;
  commits: ReadCommit[];
}

/** One check of a QA answer. Plain text. */
export interface QaCheck {
  /** A test plan's row id, or a test's full name. */
  id: string;
  title: string;
  source: CheckSource;
  epics: EpicId[];
  verdict: Verdict;
  /** One plain line, or an empty text. */
  note: string;
}

/** How many checks came out each way: core's `VerdictCounts`. */
export interface VerdictCounts {
  passed: number;
  failed: number;
  blocked: number;
  notRun: number;
  total: number;
}

/** What a QA run answered: core's `QaAnswer`. */
export interface QaAnswer {
  summary: string;
  network: QaNetwork;
  parts: QaPart[];
  checks: QaCheck[];
  counts: VerdictCounts;
  /** The run's epics that no check covers. */
  uncovered: EpicId[];
  /** What went wrong bringing the network up, one line each. */
  networkProblems: string[];
}

/** What QA has shown of one epic: core's `QaCoverage`, tagged by `state`. `noNetwork`: the latest run that had it in scope brought no network up, and no earlier run whose network came up had it (core keeps an older real result over such a run). */
export type QaCoverage =
  | { state: "neverRun" }
  | { state: "notCovered"; run: RoadmapRunId; endedAt: string }
  | { state: "noNetwork"; run: RoadmapRunId; endedAt: string }
  | { state: "tested"; run: RoadmapRunId; endedAt: string; counts: VerdictCounts; network: QaNetworkKind; commit: ReadCommit | null };

export type QaCoverageKind = QaCoverage["state"];

/** What QA has shown of one epic: core's `EpicQa`. */
export interface EpicQa {
  epic: EpicId;
  coverage: QaCoverage;
}

/** Sent as a query string: one epic, the open epics of one category, or (neither) every open epic, of `area` when one is named. */
export interface QaCoverageQuery {
  epic?: EpicId | null;
  category?: CategoryName | null;
  area?: RoadmapArea | null;
}

/** What QA has shown of a part of the roadmap, its epics together: core's `QaRollup`. Each check of a run is counted once however many of the part's epics it covers. */
export interface QaRollup {
  epics: number;
  tested: number;
  notCovered: number;
  noNetwork: number;
  neverRun: number;
  counts: VerdictCounts;
  /** When the latest run behind them ended; null when none did. */
  lastEndedAt: string | null;
}

/** Core's `CategoryQa`: the rollup of one category's epics of a read of everything (`category` null for those in none). */
export interface CategoryQa {
  category: CategoryName | null;
  rollup: QaRollup;
  /** The branch a QA run of the category tests when the person names none, from all its open epics; null for the default branch, and for those in no category. */
  branch: string | null;
}

/** Core's `QaCoverageResponse`. */
export interface QaCoverageResponse {
  /** The branch a QA run of the scope tests when the person names none; null for the default branch. */
  branch: string | null;
  epics: EpicQa[];
  /** The epics read, together. */
  rollup: QaRollup;
  /** For a read of everything: each category among its epics, in the roadmap's order, then those in none. Empty otherwise. */
  categories: CategoryQa[];
}

/** Which kind of scope: core's `ScopeKind`. */
export type ScopeKind = RunScope["kind"];

/** What has to happen next for a thing that is left. */
export type NextAction = "build" | "review" | "merge" | "decide" | "answer" | "test" | "other";

/** Something a line of an answer is about. `github` is an issue or a pull request in no epic of the input: GitHub knows which. */
export type AnswerRef =
  | { kind: "issue"; repo: Repo; number: number }
  | { kind: "pullRequest"; repo: Repo; number: number }
  | { kind: "github"; repo: Repo; number: number }
  | { kind: "decision"; decision: DecisionId }
  | { kind: "question"; question: QuestionId }
  | { kind: "expectation"; expectation: ExpectationId };

/** One line of what is done, or of work found that is not listed. Plain text. */
export interface AnswerLine {
  epic: EpicId | null;
  text: string;
  refs: AnswerRef[];
}

/** One line of what is left. Plain text. */
export interface LeftLine {
  epic: EpicId | null;
  text: string;
  next: NextAction;
  waitsOn: Login | null;
  refs: AnswerRef[];
}

/** A commit the thread read the code at. */
export interface ReadCommit {
  repo: Repo;
  sha: string;
}

/** What a "What's left?" run answered: core's `WhatsLeftAnswer`. */
export interface WhatsLeftAnswer {
  summary: string;
  done: AnswerLine[];
  left: LeftLine[];
  notListed: AnswerLine[];
  commits: ReadCommit[];
}

/** What a finished run answered, tagged by its kind. */
export type RunAnswer = ({ kind: "whatsLeft" } & WhatsLeftAnswer) | ({ kind: "qa" } & QaAnswer);

/** Where a run stands. Tagged by `state`. A failure is one plain sentence. */
export type RunState =
  | { state: "asked" }
  | { state: "running" }
  | { state: "done"; answer: RunAnswer }
  | { state: "failed"; error: string }
  | { state: "stopped"; by: Login };

export type RunStateKind = RunState["state"];

/** A run as a screen shows it: core's `RoadmapRunView`. Nothing of what its thread was given. */
export interface RoadmapRunView {
  id: RoadmapRunId;
  kind: RunKind;
  scope: RunScope;
  /** The epic's or the category's title when it was asked about. */
  title: string;
  /** The repository its thread runs in. */
  repo: Repo;
  askedBy: Login;
  askedAt: string;
  /** Whose computers may run it: the person who asked. */
  runBy: Login;
  /** A run that waited too long, or whose computer went away, shows as failed. */
  state: RunState;
  /** The name of the computer that took it, once one did. */
  computer: string | null;
  startedAt: string | null;
  /** While it runs: when that computer's hold ends. */
  leaseUntil: string | null;
  thread: string | null;
  model: string | null;
  endedAt: string | null;
  /** What a QA run was asked to test. Absent for every other kind. */
  qa?: QaAsk;
}

/** The runs of one kind about one scope: the latest, and the latest answer when the latest has none. */
export interface ScopeRuns {
  kind: RunKind;
  scope: RunScope;
  latest: RoadmapRunView;
  answer: RoadmapRunView | null;
}

/** Sent as a query string. */
export interface ListRoadmapRunsQuery {
  epic?: EpicId | null;
  category?: CategoryName | null;
  about?: ScopeKind | null;
  kind?: RunKind | null;
  /** Only the scopes whose latest run waits for a computer of the caller's. */
  waiting?: boolean;
}

export interface RoadmapRunsResponse {
  scopes: ScopeRuns[];
}

export interface RoadmapRunResponse {
  run: RoadmapRunView;
}

export interface AskRoadmapRunRequest {
  kind: RunKind;
  scope: RunScope;
  /** For a QA run: what to test. Left out, the suggested branch and every part. Refused for any other kind. */
  qa?: QaAsk;
}

export interface AskRoadmapRunResponse {
  run: RoadmapRunView;
  /** True when a run of the same kind about the same scope was waiting or running already, and this is that one. */
  already: boolean;
}

// ---------------------------------------------------------------------------
// What only the mock builds: the input a thread is given, the report it
// returns, and the stored record. Mirrors core's `whats_left.rs` and
// `RoadmapRun`.

/** One thing that belongs to an epic, or is in its way, as the thread is shown it. */
export interface WhatsLeftItem {
  ref: string;
  kind: "issue" | "pullRequest" | "decision" | "question" | "expectation";
  /** A decision's, question's or expectation's own; an issue's or pull request's as an app last saw it on GitHub. */
  title: string | null;
  /** The record's own state, or where an issue or pull request stood when last seen (core's `GithubState::label`, such as "merged"). */
  state: string | null;
}

export interface WhatsLeftEpic {
  id: EpicId;
  title: string;
  summary: string | null;
  category: CategoryName | null;
  project: Repo | null;
  state: EpicStateKind;
  anchor: string | null;
  anchorOpen: boolean | null;
  milestone: string | null;
  subIssues: SubIssues | null;
  items: WhatsLeftItem[];
  inTheWay: WhatsLeftItem[];
}

export interface WhatsLeftInput {
  scope: RunScope;
  title: string;
  summary: string | null;
  repository: Repo;
  repositories: Repo[];
  epics: WhatsLeftEpic[];
  leftOutCount: number;
  previous: { answeredAt: string; answer: WhatsLeftAnswer } | null;
  /** What was left out to keep the input within its size, or null when nothing was. */
  shortened: Shortened | null;
}

/** Core's `Shortened`: what an input that was too long left out, the least useful first. */
export interface Shortened {
  settledTitles: number;
  summaries: number;
  openTitles: number;
  previousAnswer: boolean;
  epics: number;
  items: number;
}

/** An epic as the thread of a QA run is shown it: core's `QaEpic`. */
export interface QaEpic {
  id: EpicId;
  title: string;
  summary: string | null;
  category: CategoryName | null;
  project: Repo | null;
  milestone: string | null;
  anchor: string | null;
  items: WhatsLeftItem[];
}

/** Everything the thread of a QA run is given: core's `QaInput`. */
export interface QaInput {
  scope: RunScope;
  title: string;
  repository: Repo;
  branch: string | null;
  suggestedBranch: string | null;
  parts: QaPart[];
  epics: QaEpic[];
  leftOutCount: number;
}

export type RunInput = ({ kind: "whatsLeft" } & WhatsLeftInput) | ({ kind: "qa" } & QaInput);

/** The report a QA thread returns: core's `QaReport`. Every field is text as the thread wrote it. */
export interface QaReport {
  summary: string;
  network: {
    kind: QaNetworkKind;
    nodes: number;
    platform: string;
    core: string;
    commits: { repository: string; sha: string }[];
  };
  checks: { id: string; title: string; source: CheckSource; epics: string[]; verdict: Verdict; note: string }[];
  uncoveredEpics: string[];
  networkProblems: string[];
}

/** A line of a report, as the thread writes it: every field is text. */
export interface ReportLine {
  epic: string;
  text: string;
  refs: string[];
}

export interface ReportLeftLine {
  epic: string;
  text: string;
  next: NextAction;
  waitsOn: string;
  refs: string[];
}

/** The report a "What's left?" thread returns: core's `WhatsLeftReport`. */
export interface WhatsLeftReport {
  summary: string;
  done: ReportLine[];
  left: ReportLeftLine[];
  notListed: ReportLine[];
  commits: { repository: string; sha: string }[];
}

/** One run as the register stores it: core's `RoadmapRun`. Only the mock holds one. */
export interface RoadmapRun {
  id: RoadmapRunId;
  kind: RunKind;
  scope: RunScope;
  title: string;
  repo: Repo;
  askedBy: Login;
  askedAt: string;
  runBy: Login;
  state: RunState;
  claim: WorkClaim | null;
  thread: string | null;
  model: string | null;
  endedAt: string | null;
  input: RunInput | null;
  /** What a QA run was asked to test. Absent for every other kind. */
  qa?: QaAsk;
}
