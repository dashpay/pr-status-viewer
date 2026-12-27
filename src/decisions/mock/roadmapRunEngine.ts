// The mock's copy of core's rules for runs of roadmap jobs ("What's left?"
// and QA): `crates/decisions-core/src/roadmap/runs/mod.rs`, `whats_left.rs`
// and `api/runs.rs`; QA's own rules are in `qaEngine.ts`. Only the mock uses
// it. Its tests replay core's fixtures (`roadmap-run.json`, `qa-run.json`)
// through these rules, so change it together with core.

import { DecisionsError } from "../api";
import { QUESTION_STATE_LABEL } from "../lib/questionText";
import { STATUS_LABEL } from "../lib/text";
import type {
  AnswerLine,
  AnswerRef,
  Category,
  CategoryName,
  Decision,
  Epic,
  EpicJoin,
  Expectation,
  GithubState,
  LeftLine,
  ListRoadmapRunsQuery,
  Login,
  Problem,
  QaAsk,
  Question,
  ReadCommit,
  Repo,
  RoadmapRun,
  RoadmapRunView,
  RunInput,
  RunKind,
  RunScope,
  RunState,
  ScopeRuns,
  WhatsLeftAnswer,
  WhatsLeftEpic,
  WhatsLeftInput,
  WhatsLeftItem,
  WhatsLeftReport,
  WorkClaim,
} from "../types";
import { cleanText, itemRef, plainText } from "./groupingEngine";
import { epicNumber, inTheWay, isOpenEpic } from "./roadmapEngine";

// Core's `limits.rs`.
export const ROADMAP_RUN_LEASE_SECONDS = 3 * 3600;
export const ROADMAP_RUN_WAIT_HOURS = 24;
export const MAX_RUN_EPICS = 60;
export const MAX_RUN_ITEMS = 200;
export const MAX_RUN_TITLE_CHARS = 200;
export const MAX_RUN_SUMMARY_CHARS = 600;
export const MAX_WHATS_LEFT_SUMMARY_CHARS = 1500;
export const MAX_WHATS_LEFT_LINES = 100;
export const MAX_WHATS_LEFT_NOT_LISTED = 50;
export const MAX_WHATS_LEFT_LINE_CHARS = 300;
export const MAX_WHATS_LEFT_REFS = 10;
export const MAX_WHATS_LEFT_COMMITS = 10;
export const MAX_RUN_PROBLEMS = 50;
export const MAX_RUNS_LISTED = 200;
const MAX_FAILURE_CHARS = 2000;
export const iso_ = (ms: number) => new Date(ms).toISOString().replace(/\.000Z$/, "Z");

const HOUR = 3_600_000;
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.000Z$/, "Z");
const ms = (text: string) => Date.parse(text);
export const sameLogin = (a: Login, b: Login) => a.toLowerCase() === b.toLowerCase();
const sameRepo = (a: Repo, b: Repo) => a.toLowerCase() === b.toLowerCase();
const fail = (code: DecisionsError["code"], message: string, problems: Problem[] = []) =>
  new DecisionsError({ code, message, problems });

/** Core's `RUN_HOLD_RAN_OUT`. */
export const RUN_HOLD_RAN_OUT = "The computer that ran it stopped reporting, and its hold ran out.";

/** Core's `nobody_took_it`. */
export function nobodyTookIt(runBy: Login): string {
  return `No computer of ${runBy}'s took it within ${ROADMAP_RUN_WAIT_HOURS} hours. That computer needs "This computer carries out decisions" and the switch for this job on, and T3 Code with a project of the repository.`;
}

/** Core's `Area::label`, for `scopeText`. */
const AREA_WORD = { mobile: "Mobile", platform: "Platform", core: "Core" } as const;

/** Core's `RunScope` as `Display` writes it. */
export function scopeText(scope: RunScope): string {
  if (scope.kind === "everything") return scope.area ? `everything in ${AREA_WORD[scope.area]}` : "everything";
  return scope.kind === "epic" ? `epic ${scope.epic}` : `category ${scope.category}`;
}

/** Core's `RunScope` equality: everything of one area is another scope than everything. */
export function sameScope(a: RunScope, b: RunScope): boolean {
  if (a.kind === "everything") return b.kind === "everything" && (a.area ?? null) === (b.area ?? null);
  return a.kind === "epic" ? b.kind === "epic" && a.epic === b.epic : b.kind === "category" && a.category === b.category;
}

/** Core's `run_lease`: three hours for "What's left?", nine for QA. */
export function leaseSeconds(kind: RunKind): number {
  return kind === "qa" ? 9 * 3600 : ROADMAP_RUN_LEASE_SECONDS;
}

/** Core's refusal of "What's left?" about everything. */
function notOfEverything(): DecisionsError {
  const message = "“What's left?” is asked of one epic or one category.";
  return fail("invalid_input", `scope: ${message}`, [{ field: "scope", message }]);
}

// ---------------------------------------------------------------------------
// The run's moves.

export function askRun(id: string, kind: RunKind, scope: RunScope, title: string, repo: Repo, by: Login, now: number, qa: QaAsk | null = null): RoadmapRun {
  const run: RoadmapRun = {
    id,
    kind,
    scope,
    title,
    repo,
    askedBy: by,
    askedAt: iso(now),
    runBy: by,
    state: { state: "asked" },
    claim: null,
    thread: null,
    model: null,
    endedAt: null,
    input: null,
  };
  // Left out of the JSON for every kind but QA, as core does.
  if (qa) run.qa = qa;
  return run;
}

const waitEndsAt = (run: RoadmapRun) => ms(run.askedAt) + ROADMAP_RUN_WAIT_HOURS * HOUR;

/** Core's `RoadmapRun::state_at`. */
export function stateAt(run: RoadmapRun, now: number): { state: RunState; endedAt: string | null } {
  if (run.state.state === "asked" && now >= waitEndsAt(run)) {
    return { state: { state: "failed", error: nobodyTookIt(run.runBy) }, endedAt: iso(waitEndsAt(run)) };
  }
  if (run.state.state === "running" && run.claim && now >= ms(run.claim.expiresAt)) {
    return { state: { state: "failed", error: RUN_HOLD_RAN_OUT }, endedAt: run.claim.expiresAt };
  }
  return { state: run.state, endedAt: run.endedAt };
}

const isOpenState = (state: RunState) => state.state === "asked" || state.state === "running";

export function isOpenAt(run: RoadmapRun, now: number): boolean {
  return isOpenState(stateAt(run, now).state);
}

/** Core's `give_up_if_expired`: the same run, or the run given up. */
export function giveUpIfExpired(run: RoadmapRun, now: number): RoadmapRun {
  if (!isOpenState(run.state)) return run;
  const { state, endedAt } = stateAt(run, now);
  return isOpenState(state) ? run : { ...run, state, endedAt };
}

/** Core's `check_claim`. */
export function checkClaim(run: RoadmapRun, caller: Login, now: number): void {
  if (!sameLogin(caller, run.runBy)) throw fail("not_allowed", `This run is for a computer of ${run.runBy}'s, not of ${caller}'s.`);
  const { state } = stateAt(run, now);
  if (state.state === "asked") return;
  if (state.state === "running" && run.claim) {
    throw fail("invalid_transition", `${run.claim.computer} runs this now, and holds it until ${run.claim.expiresAt}.`);
  }
  throw fail("invalid_transition", "This run is already over.");
}

/** Core's `RoadmapRun::claim`. */
export function claimRun(run: RoadmapRun, caller: Login, device: string, computer: string, input: RunInput, now: number): RoadmapRun {
  checkClaim(run, caller, now);
  const claim: WorkClaim = { device, computer, claimedAt: iso(now), expiresAt: iso(now + leaseSeconds(run.kind) * 1000) };
  return { ...run, claim, state: { state: "running" }, input };
}

/** Core's `check_holder`: on the run as stored, which a store gives up first when its hold ran out (`giveUpIfExpired`). */
export function checkHolder(run: RoadmapRun, device: string): void {
  if (run.state.state !== "running" || !run.claim) throw fail("invalid_transition", "This run is already over.");
  if (run.claim.device !== device) throw fail("not_allowed", `${run.claim.computer} holds this run, not the computer that is reporting.`);
}

/** Core's `RoadmapRun::accept`: the answer a report gives, or every problem. */
export function acceptReport(run: RoadmapRun, device: string, report: WhatsLeftReport, model: string): WhatsLeftAnswer {
  checkHolder(run, device);
  if (!run.input) throw fail("invalid_transition", "This run is already over.");
  const problems: Problem[] = [];
  if (!model.trim()) problems.push({ field: "model", message: "The model's name is empty." });
  if (run.input.kind !== "whatsLeft") {
    problems.push({ field: "report.kind", message: "The report is not of the run's kind." });
    throw fail("invalid_input", problems.map((p) => `${p.field}: ${p.message}`).join(" "), problems);
  }
  const { answer, problems: found } = readReport(report, run.input);
  problems.push(...found);
  if (problems.length > 0) throw fail("invalid_input", problems.map((p) => `${p.field}: ${p.message}`).join(" "), problems);
  return answer;
}

export function finishRun(run: RoadmapRun, device: string, answer: WhatsLeftAnswer, thread: string, model: string, now: number): RoadmapRun {
  checkHolder(run, device);
  return { ...run, state: { state: "done", answer: { kind: "whatsLeft", ...answer } }, thread, model: model.trim(), endedAt: iso(now) };
}

export function failRun(run: RoadmapRun, device: string, error: string, thread: string | null, now: number): RoadmapRun {
  checkHolder(run, device);
  return {
    ...run,
    state: { state: "failed", error: [...error.trim()].slice(0, MAX_FAILURE_CHARS).join("") },
    thread: thread ?? run.thread,
    endedAt: iso(now),
  };
}

/** Core's `RoadmapRun::stop`: only the person who asked, while it waits or runs. */
export function stopRun(run: RoadmapRun, by: Login, now: number): RoadmapRun {
  if (!sameLogin(by, run.askedBy)) throw fail("not_allowed", `Only ${run.askedBy}, who asked for it, may stop this run.`);
  if (!isOpenState(run.state)) throw fail("invalid_transition", "This run is already over.");
  return { ...run, state: { state: "stopped", by }, endedAt: iso(now) };
}

/** Core's `open_run`: the open run `by` asked for. Another person's open run is not theirs. */
export function openRun(runs: readonly RoadmapRun[], kind: RunKind, scope: RunScope, by: Login, now: number): RoadmapRun | null {
  return [...runs].reverse().find((r) => r.kind === kind && sameScope(r.scope, scope) && sameLogin(r.askedBy, by) && isOpenAt(r, now)) ?? null;
}

/** Core's `last_answer`. */
export function lastAnswer(runs: readonly RoadmapRun[], kind: RunKind, scope: RunScope): RoadmapRun | null {
  let best: RoadmapRun | null = null;
  for (const run of runs) {
    if (run.kind !== kind || !sameScope(run.scope, scope) || run.state.state !== "done") continue;
    if (!best || (run.endedAt ?? "") > (best.endedAt ?? "")) best = run;
  }
  return best;
}

/** Core's `RoadmapRunView::of`. */
export function runViewOf(run: RoadmapRun, now: number): RoadmapRunView {
  const { state, endedAt } = stateAt(run, now);
  const view: RoadmapRunView = {
    id: run.id,
    kind: run.kind,
    scope: run.scope,
    title: run.title,
    repo: run.repo,
    askedBy: run.askedBy,
    askedAt: run.askedAt,
    runBy: run.runBy,
    state,
    computer: run.claim?.computer ?? null,
    startedAt: run.claim?.claimedAt ?? null,
    leaseUntil: state.state === "running" ? (run.claim?.expiresAt ?? null) : null,
    thread: run.thread,
    model: run.model,
    endedAt,
  };
  if (run.qa) view.qa = run.qa;
  return view;
}

function matches(query: ListRoadmapRunsQuery, run: RoadmapRun): boolean {
  const scope =
    query.epic != null
      ? run.scope.kind === "epic" && run.scope.epic === query.epic
      : query.category != null
        ? run.scope.kind === "category" && run.scope.category === query.category
        : true;
  return scope && (query.kind == null || query.kind === run.kind) && (query.about == null || query.about === run.scope.kind);
}

/** Core's `ScopeRuns::list`: for each scope, the caller's own run while it is open, else the run asked for last. */
export function scopeRunsList(runs: readonly RoadmapRun[], query: ListRoadmapRunsQuery, caller: Login, now: number): ScopeRuns[] {
  const latest: RoadmapRun[] = [];
  for (const run of runs.filter((r) => matches(query, r))) {
    const at = latest.findIndex((held) => held.kind === run.kind && sameScope(held.scope, run.scope));
    if (at < 0) latest.push(run);
    else {
      const callersOpen = sameLogin(latest[at].askedBy, caller) && isOpenAt(latest[at], now);
      if (!callersOpen || sameLogin(run.askedBy, caller)) latest[at] = run;
    }
  }
  latest.sort((a, b) => ms(a.askedAt) - ms(b.askedAt));
  let scopes = latest
    .filter((run) => !query.waiting || (sameLogin(run.runBy, caller) && stateAt(run, now).state.state === "asked"))
    .map((run): ScopeRuns => {
      const answered = run.state.state === "done" ? null : lastAnswer(runs, run.kind, run.scope);
      return { kind: run.kind, scope: run.scope, latest: runViewOf(run, now), answer: answered ? runViewOf(answered, now) : null };
    });
  if (!query.waiting) scopes = scopes.reverse();
  return scopes.slice(0, MAX_RUNS_LISTED);
}

// ---------------------------------------------------------------------------
// What the thread is given: core's `scope_target` and `build_input`.

export interface RunWorld {
  categories: readonly Category[];
  epics: readonly Epic[];
  decisions: readonly Decision[];
  questions: readonly Question[];
  expectations: readonly Expectation[];
}

/** Core's `expectation::State::label`. */
const EXPECTATION_STATE_WORDS: Record<Expectation["state"]["state"], string> = {
  proposed: "waiting for an answer",
  asked: "waiting for a reply to a follow-up",
  countered: "waiting on another date that was offered",
  agreed: "agreed",
  delivered: "reported done",
  met: "met",
  notMet: "not met",
  declined: "declined",
  withdrawn: "withdrawn",
};

/** Core's `GithubState::label`: where an issue or a pull request stood when an app last saw it. */
export const GITHUB_STATE_WORDS: Record<GithubState, string> = {
  open: "open",
  completed: "closed as completed",
  notPlanned: "closed as not planned",
  duplicate: "closed as a duplicate",
  merged: "merged",
  closed: "closed without merging",
};

const cleaned = (text: string | null | undefined, max: number) => {
  const clean = text ? cleanText(text, max) : "";
  return clean ? clean : null;
};

function openEpicsOf(epics: readonly Epic[], category: CategoryName): Epic[] {
  return epics.filter((e) => isOpenEpic(e) && e.category === category).sort((a, b) => epicNumber(a.id) - epicNumber(b.id));
}

/** Core's `scope_target`: the title and the repository, or a refusal with core's sentence. */
export function scopeTarget(world: RunWorld, scope: RunScope): { title: string; repo: Repo } {
  if (scope.kind === "everything") throw notOfEverything();
  if (scope.kind === "epic") {
    const epic = world.epics.find((e) => e.id === scope.epic);
    if (!epic) throw fail("not_found", `There is no epic ${scope.epic}.`);
    if (!isOpenEpic(epic)) throw fail("invalid_transition", `${scope.epic} is closed, so there is nothing left in it to ask about.`);
    if (!epic.project) {
      throw fail("invalid_transition", `${scope.epic} is about no repository, so there is nothing for the thread to read. Set the project of the epic first.`);
    }
    return { title: cleanText(epic.title, MAX_RUN_TITLE_CHARS), repo: epic.project };
  }
  const held = world.categories.find((c) => c.name === scope.category);
  if (!held) throw fail("not_found", `There is no category ${scope.category}.`);
  const open = openEpicsOf(world.epics, scope.category);
  if (open.length === 0) throw fail("invalid_transition", `The category ${scope.category} has no open epic to ask about.`);
  const tally: [Repo, number][] = [];
  for (const epic of open) {
    if (!epic.project) continue;
    const at = tally.find(([repo]) => sameRepo(repo, epic.project!));
    if (at) at[1] += 1;
    else tally.push([epic.project, 1]);
  }
  const most = Math.max(0, ...tally.map(([, n]) => n));
  const repo = tally.find(([, n]) => n === most && most > 0)?.[0];
  if (!repo) {
    throw fail("invalid_transition", `None of the open epics of ${scope.category} has a project. Set the project of an epic first.`);
  }
  return { title: cleanText(held.title, MAX_RUN_TITLE_CHARS), repo };
}

function decisionItem(world: RunWorld, id: string): WhatsLeftItem {
  const found = world.decisions.find((d) => d.id === id);
  return {
    ref: id,
    kind: "decision",
    title: found ? cleanText(found.question, MAX_RUN_TITLE_CHARS) : null,
    state: found ? STATUS_LABEL[found.status.state] : null,
  };
}

function questionItem(world: RunWorld, id: string): WhatsLeftItem {
  const found = world.questions.find((q) => q.id === id);
  return {
    ref: id,
    kind: "question",
    title: found ? cleanText(found.question, MAX_RUN_TITLE_CHARS) : null,
    state: found ? QUESTION_STATE_LABEL[found.state.state] : null,
  };
}

function expectationItem(world: RunWorld, id: string): WhatsLeftItem {
  const found = world.expectations.find((e) => e.id === id);
  return {
    ref: id,
    kind: "expectation",
    title: found ? cleanText(found.what, MAX_RUN_TITLE_CHARS) : null,
    state: found ? EXPECTATION_STATE_WORDS[found.state.state] : null,
  };
}

/** Core's `item_of`: an issue or a pull request carries what an app last saw of it on GitHub, once one has. */
export function itemOf(world: RunWorld, join: EpicJoin): WhatsLeftItem {
  const item = join.item;
  if (item.kind === "issue" || item.kind === "pullRequest") {
    return {
      ref: itemRef(item),
      kind: item.kind,
      title: cleaned(join.seen?.title, MAX_RUN_TITLE_CHARS),
      state: join.seen ? GITHUB_STATE_WORDS[join.seen.state] : null,
    };
  }
  if (item.kind === "decision") return decisionItem(world, item.decision);
  if (item.kind === "question") return questionItem(world, item.question);
  return expectationItem(world, item.expectation);
}

/** Core's `build_input`. */
export function buildInput(world: RunWorld, scope: RunScope, repository: Repo, previous: RoadmapRun | null): WhatsLeftInput {
  let title: string;
  let summary: string | null;
  let chosen: Epic[];
  let leftOut = 0;
  if (scope.kind === "everything") throw notOfEverything();
  if (scope.kind === "epic") {
    const epic = world.epics.find((e) => e.id === scope.epic);
    if (!epic) throw fail("not_found", `There is no epic ${scope.epic}.`);
    title = cleanText(epic.title, MAX_RUN_TITLE_CHARS);
    summary = cleaned(epic.summary, MAX_RUN_SUMMARY_CHARS);
    chosen = [epic];
  } else {
    const held = world.categories.find((c) => c.name === scope.category);
    if (!held) throw fail("not_found", `There is no category ${scope.category}.`);
    const open = openEpicsOf(world.epics, scope.category);
    if (open.length === 0) throw fail("invalid_transition", `The category ${scope.category} has no open epic to ask about.`);
    leftOut = Math.max(0, open.length - MAX_RUN_EPICS);
    chosen = open.slice(0, MAX_RUN_EPICS);
    title = cleanText(held.title, MAX_RUN_TITLE_CHARS);
    summary = cleaned(held.summary, MAX_RUN_SUMMARY_CHARS);
  }
  const repositories: Repo[] = [repository];
  const remember = (repo: Repo) => {
    if (!repositories.some((r) => sameRepo(r, repo))) repositories.push(repo);
  };
  const epics: WhatsLeftEpic[] = chosen.map((epic) => {
    if (epic.project) remember(epic.project);
    if (epic.anchor) remember(epic.anchor.repo);
    leftOut += Math.max(0, epic.items.length - MAX_RUN_ITEMS);
    const items = epic.items.slice(0, MAX_RUN_ITEMS).map((join) => {
      if (join.item.kind === "issue" || join.item.kind === "pullRequest") remember(join.item.repo);
      return itemOf(world, join);
    });
    const way = inTheWay(epic, world.decisions, world.questions, world.expectations);
    const seen = epic.observed;
    return {
      id: epic.id,
      title: cleanText(epic.title, MAX_RUN_TITLE_CHARS),
      summary: cleaned(epic.summary, MAX_RUN_SUMMARY_CHARS),
      category: epic.category,
      project: epic.project,
      state: epic.state.state,
      anchor: epic.anchor ? `${epic.anchor.repo}#${epic.anchor.number}` : null,
      anchorOpen: seen ? seen.open : null,
      milestone: cleaned(seen?.milestone, MAX_RUN_TITLE_CHARS),
      subIssues: seen?.subIssues ?? null,
      items,
      inTheWay: [
        ...way.decisions.map((id) => decisionItem(world, id)),
        ...way.questions.map((id) => questionItem(world, id)),
        ...way.expectations.map((id) => expectationItem(world, id)),
      ],
    };
  });
  const answered = previous?.state.state === "done" && previous.endedAt ? previous : null;
  return {
    scope,
    title,
    summary,
    repository,
    repositories,
    epics,
    leftOutCount: leftOut,
    previous:
      answered && answered.state.state === "done" && answered.state.answer.kind === "whatsLeft"
        ? { answeredAt: answered.endedAt!, answer: withoutKind(answered.state.answer) }
        : null,
    // Core cuts an input longer than its `MAX_RUN_INPUT_CHARS` down; the mock's are far shorter.
    shortened: null,
  };
}

function withoutKind(answer: { kind: "whatsLeft" } & WhatsLeftAnswer): WhatsLeftAnswer {
  const { kind: _, ...rest } = answer;
  return rest;
}

// ---------------------------------------------------------------------------
// Core's check of a report against its input.

const DECISION_ID = /^[DSL]-[1-9][0-9]*$/;
const QUESTION_ID = /^Q-[1-9][0-9]*$/;
const EXPECTATION_ID = /^E-[1-9][0-9]*$/;
const EPIC_ID = /^R-[1-9][0-9]*$/;
const REPO = /^[A-Za-z0-9-]{1,39}\/[A-Za-z0-9._-]{1,100}$/;
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/;
/** Core's `FULL_COMMIT_ID_DIGITS`: a report names full commit ids. */
const SHA = /^[0-9A-Fa-f]{40}$/;
const shown = (text: string) => cleanText(text, 40);
const chars = (text: string) => [...text].length;

function readRef(text: string, input: WhatsLeftInput, known: Map<string, WhatsLeftItem["kind"]>): AnswerRef | string {
  const trimmed = text.trim();
  const held = known.get(trimmed.toLowerCase());
  const inTheRegister = (kind: WhatsLeftItem["kind"]) =>
    held === kind ? null : `${shown(trimmed)} was not in the input. Only a decision, question or expectation the input names can be referred to.`;
  if (DECISION_ID.test(trimmed)) return inTheRegister("decision") ?? { kind: "decision", decision: trimmed };
  if (QUESTION_ID.test(trimmed)) return inTheRegister("question") ?? { kind: "question", question: trimmed };
  if (EXPECTATION_ID.test(trimmed)) return inTheRegister("expectation") ?? { kind: "expectation", expectation: trimmed };
  const at = trimmed.lastIndexOf("#");
  const repoText = at > 0 ? trimmed.slice(0, at) : "";
  const number = at > 0 ? Number(trimmed.slice(at + 1)) : NaN;
  if (!REPO.test(repoText) || !Number.isInteger(number) || number < 1 || !/^[0-9]+$/.test(trimmed.slice(at + 1))) {
    return `"${shown(trimmed)}" is not a reference: write owner/name#number, or the id of a decision, question or expectation.`;
  }
  const repo = input.repositories.find((r) => sameRepo(r, repoText));
  if (!repo) return `${repoText} is not one of the input's repositories.`;
  if (held === "issue") return { kind: "issue", repo, number };
  if (held === "pullRequest") return { kind: "pullRequest", repo, number };
  return { kind: "github", repo, number };
}

/** Core's `WhatsLeftReport::read`: the answer it gives, and everything wrong with it. */
export function readReport(report: WhatsLeftReport, input: WhatsLeftInput): { answer: WhatsLeftAnswer; problems: Problem[] } {
  const known = new Map<string, WhatsLeftItem["kind"]>();
  for (const epic of input.epics) for (const item of [...epic.items, ...epic.inTheWay]) known.set(item.ref.toLowerCase(), item.kind);
  const epics = input.epics.map((e) => e.id);
  const problems: Problem[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });
  const count = (field: string, what: string, length: number, max: number) => {
    if (length > max) add(field, `There are ${length} ${what}; the most is ${max}.`);
  };
  const oneLine = (field: string, text: string, max: number) => {
    if (!text.trim()) add(field, "The line is empty.");
    else if (chars(text) > max) add(field, `The line is ${chars(text)} characters long; the most is ${max}.`);
  };
  const epicOf = (field: string, text: string): string | null => {
    const trimmed = text.trim();
    if (!trimmed) return null;
    if (!EPIC_ID.test(trimmed)) {
      add(field, `"${shown(trimmed)}" is not the id of an epic, such as R-3.`);
      return null;
    }
    if (!epics.includes(trimmed)) {
      add(field, `Epic ${trimmed} was not in the input.`);
      return null;
    }
    return trimmed;
  };
  const refsOf = (field: string, refs: string[]): AnswerRef[] => {
    count(`${field}.refs`, "references", refs.length, MAX_WHATS_LEFT_REFS);
    const read: AnswerRef[] = [];
    refs.forEach((text, index) => {
      const found = readRef(text, input, known);
      if (typeof found === "string") add(`${field}.refs[${index}]`, found);
      else if (!read.some((r) => JSON.stringify(r) === JSON.stringify(found))) read.push(found);
    });
    return read;
  };
  const summary = plainText(report.summary, Number.MAX_SAFE_INTEGER);
  if (!summary.trim()) add("summary", "The summary is empty.");
  else if (chars(summary) > MAX_WHATS_LEFT_SUMMARY_CHARS) {
    add("summary", `The summary is ${chars(summary)} characters long; the most is ${MAX_WHATS_LEFT_SUMMARY_CHARS}.`);
  }
  count("done", "lines done", report.done.length, MAX_WHATS_LEFT_LINES);
  count("left", "lines left", report.left.length, MAX_WHATS_LEFT_LINES);
  count("notListed", "lines not on the list", report.notListed.length, MAX_WHATS_LEFT_NOT_LISTED);
  if (report.commits.length === 0) add("commits", "Name at least one commit the code was read at.");
  count("commits", "commits", report.commits.length, MAX_WHATS_LEFT_COMMITS);
  const line = (prefix: string) => (entry: WhatsLeftReport["done"][number], index: number): AnswerLine => {
    const field = `${prefix}[${index}]`;
    const text = cleanText(entry.text, Number.MAX_SAFE_INTEGER);
    oneLine(`${field}.text`, text, MAX_WHATS_LEFT_LINE_CHARS);
    const epic = epicOf(`${field}.epic`, entry.epic);
    return { epic, text, refs: refsOf(field, entry.refs) };
  };
  const done = report.done.map(line("done"));
  const notListed = report.notListed.map(line("notListed"));
  const left = report.left.map((entry, index): LeftLine => {
    const field = `left[${index}]`;
    const text = cleanText(entry.text, Number.MAX_SAFE_INTEGER);
    oneLine(`${field}.text`, text, MAX_WHATS_LEFT_LINE_CHARS);
    const epic = epicOf(`${field}.epic`, entry.epic);
    const login = entry.waitsOn.trim().replace(/^@+/, "");
    let waitsOn: Login | null = null;
    if (login) {
      if (LOGIN.test(login)) waitsOn = login;
      else add(`${field}.waitsOn`, `"${shown(login)}" is not a GitHub login.`);
    }
    return { epic, text, next: entry.next, waitsOn, refs: refsOf(field, entry.refs) };
  });
  const commits: ReadCommit[] = [];
  report.commits.forEach((commit, index) => {
    const field = `commits[${index}]`;
    const repoText = commit.repository.trim();
    let repo: Repo | null = null;
    if (!REPO.test(repoText)) add(`${field}.repository`, `"${shown(commit.repository)}" is not a repository as owner/name.`);
    else {
      repo = input.repositories.find((r) => sameRepo(r, repoText)) ?? null;
      if (!repo) add(`${field}.repository`, `${repoText} is not one of the input's repositories.`);
    }
    const sha = commit.sha.trim();
    if (!SHA.test(sha)) add(`${field}.sha`, `"${shown(commit.sha)}" is not a full commit id: write the 40 hexadecimal digits \`git rev-parse HEAD\` prints.`);
    else if (repo) commits.push({ repo: repoText, sha });
  });
  return { answer: { summary, done, left, notListed, commits }, problems: problems.slice(0, MAX_RUN_PROBLEMS) };
}
