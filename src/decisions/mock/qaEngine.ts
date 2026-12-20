// The mock's copy of core's rules for QA runs: `crates/decisions-core/src/
// roadmap/runs/qa.rs` and `QaCoverageResponse::of` in `api/runs.rs`. Only
// the mock uses it. Its test replays core's fixture (`qa-run.json`) through
// these rules, so change it together with core.

import { DecisionsError } from "../api";
import type {
  CategoryName,
  CategoryQa,
  CheckSource,
  Epic,
  EpicQa,
  Problem,
  QaAnswer,
  QaAsk,
  QaCheck,
  QaCoverage,
  QaCoverageQuery,
  QaCoverageResponse,
  QaEpic,
  QaInput,
  QaPart,
  QaReport,
  QaRollup,
  ReadCommit,
  Repo,
  RoadmapArea,
  RoadmapRun,
  RunKind,
  RunScope,
  Verdict,
  VerdictCounts,
} from "../types";
import { cleanText, plainText } from "./groupingEngine";
import { effectiveAreas, epicNumber, isOpenEpic } from "./roadmapEngine";
import { MAX_RUN_PROBLEMS, MAX_RUN_SUMMARY_CHARS, MAX_RUN_TITLE_CHARS, checkHolder, iso_, itemOf, type RunWorld } from "./roadmapRunEngine";

// Core's `qa.rs` and `limits.rs`.
export const QA_MODEL = "claude-opus-5-5";
export const QA_REPOSITORY = "dashpay/platform";
export const EVERYTHING_TITLE = "Everything";
export const QA_RUN_LEASE_SECONDS = 9 * 3600;
export const MAX_QA_EPICS = 150;
export const MAX_QA_ITEMS = 40;
export const MAX_QA_INPUT_CHARS = 200_000;
export const MAX_QA_SUMMARY_CHARS = 1500;
export const MAX_QA_CHECKS = 800;
export const MAX_QA_CHECK_ID_CHARS = 200;
export const MAX_QA_CHECK_TITLE_CHARS = 200;
export const MAX_QA_NOTE_CHARS = 300;
export const MAX_QA_CHECK_EPICS = 20;
export const MAX_QA_NETWORK_PROBLEMS = 20;
export const MAX_QA_VERSION_CHARS = 100;
export const MAX_QA_NODES = 50;
export const MAX_QA_COMMITS = 10;

/** Core's `QaPart::ALL`. */
export const QA_PARTS: readonly QaPart[] = ["testSuite", "swiftPlan", "kotlinPlan"];

const EPIC_ID = /^R-[1-9][0-9]*$/;
const REPO = /^[A-Za-z0-9-]{1,39}\/[A-Za-z0-9._-]{1,100}$/;
const SHA = /^[0-9A-Fa-f]{7,64}$/;
const chars = (text: string) => [...text].length;
const shown = (text: string) => cleanText(text, 40);
const sameRepo = (a: Repo, b: Repo) => a.toLowerCase() === b.toLowerCase();
const fail = (code: DecisionsError["code"], message: string, problems: Problem[] = []) =>
  new DecisionsError({ code, message, problems });

/** Core's `CheckSource::part`. */
const PART_OF: Record<CheckSource, QaPart | null> = { testSuite: "testSuite", swiftPlan: "swiftPlan", kotlinPlan: "kotlinPlan", other: null };
/** Core's `QaPart::label`. */
const PART_LABEL: Record<QaPart, string> = {
  testSuite: "Platform test suite",
  swiftPlan: "Swift example app plan",
  kotlinPlan: "Kotlin example app plan",
};

/** Core's `ask_of`: the ask a run of `kind` is kept with, or a refusal. */
export function qaAskOf(kind: RunKind, qa: QaAsk | null | undefined): QaAsk | null {
  if (kind === "qa") {
    if (!qa) return { branch: null, parts: [...QA_PARTS] };
    const parts = QA_PARTS.filter((part) => (qa.parts ?? QA_PARTS).includes(part));
    if (parts.length === 0) {
      const problems = [{ field: "qa.parts", message: "Choose at least one part to test." }];
      throw fail("invalid_input", "qa.parts: Choose at least one part to test.", problems);
    }
    return { branch: qa.branch ?? null, parts };
  }
  if (qa) {
    const problems = [{ field: "qa", message: "Only a QA run is told what to test." }];
    throw fail("invalid_input", "qa: Only a QA run is told what to test.", problems);
  }
  return null;
}

/** Core's `open_epics_in`: the open epics, of `area` when one is named, the lowest numbers first. */
function openEpics(epics: readonly Epic[], area?: RoadmapArea | null): Epic[] {
  return epics
    .filter((epic) => isOpenEpic(epic) && (area == null || effectiveAreas(epic).areas.includes(area)))
    .sort((a, b) => epicNumber(a.id) - epicNumber(b.id));
}

/** Core's `Area::label`. */
const AREA_LABEL: Record<RoadmapArea, string> = { mobile: "Mobile", platform: "Platform", core: "Core" };

/** Core's `no_open_epics`. */
const noOpenEpics = (area?: RoadmapArea | null) =>
  fail(
    "invalid_transition",
    area == null ? "The roadmap has no open epic to test." : `The roadmap has no open epic in the ${AREA_LABEL[area]} area to test.`,
  );

/** Core's `everything_title`. */
const everythingTitle = (area?: RoadmapArea | null) => (area == null ? EVERYTHING_TITLE : `${EVERYTHING_TITLE} in ${AREA_LABEL[area]}`);

function openEpicsOf(epics: readonly Epic[], category: CategoryName): Epic[] {
  return openEpics(epics).filter((e) => e.category === category);
}

/** Core's `qa::scope_target`: the title, and dashpay/platform, or a refusal. */
export function qaScopeTarget(world: RunWorld, scope: RunScope): { title: string; repo: Repo } {
  if (scope.kind === "epic") {
    const epic = world.epics.find((e) => e.id === scope.epic);
    if (!epic) throw fail("not_found", `There is no epic ${scope.epic}.`);
    if (!isOpenEpic(epic)) throw fail("invalid_transition", `${scope.epic} is closed, so there is nothing left in it to ask about.`);
    return { title: cleanText(epic.title, MAX_RUN_TITLE_CHARS), repo: QA_REPOSITORY };
  }
  if (scope.kind === "category") {
    const held = world.categories.find((c) => c.name === scope.category);
    if (!held) throw fail("not_found", `There is no category ${scope.category}.`);
    if (openEpicsOf(world.epics, scope.category).length === 0) {
      throw fail("invalid_transition", `The category ${scope.category} has no open epic to ask about.`);
    }
    return { title: cleanText(held.title, MAX_RUN_TITLE_CHARS), repo: QA_REPOSITORY };
  }
  if (openEpics(world.epics, scope.area).length === 0) throw noOpenEpics(scope.area);
  return { title: everythingTitle(scope.area), repo: QA_REPOSITORY };
}

/** Core's `milestone_version`: the first `X.Y` a milestone's title names. */
export function milestoneVersion(title: string): [number, number] | null {
  const found = /(?<![0-9])([0-9]+)\.([0-9]+)/.exec(title);
  if (!found) return null;
  const major = Number(found[1]);
  return major < 100 ? [major, Number(found[2])] : null;
}

/** Core's `suggested_branch`: `vX.Y-dev` for the newest `X.Y` the epics' milestones name. */
export function suggestedBranch(epics: readonly Epic[]): string | null {
  let best: [number, number] | null = null;
  for (const epic of epics) {
    const version = epic.observed?.milestone ? milestoneVersion(epic.observed.milestone) : null;
    if (version && (!best || version[0] > best[0] || (version[0] === best[0] && version[1] > best[1]))) best = version;
  }
  return best ? `v${best[0]}.${best[1]}-dev` : null;
}

/** Core's `epics_of`. */
export function epicsOf(world: RunWorld, scope: RunScope): Epic[] {
  if (scope.kind === "epic") {
    const epic = world.epics.find((e) => e.id === scope.epic);
    if (!epic) throw fail("not_found", `There is no epic ${scope.epic}.`);
    return [epic];
  }
  if (scope.kind === "category") {
    if (!world.categories.some((c) => c.name === scope.category)) throw fail("not_found", `There is no category ${scope.category}.`);
    const open = openEpicsOf(world.epics, scope.category);
    if (open.length === 0) throw fail("invalid_transition", `The category ${scope.category} has no open epic to ask about.`);
    return open;
  }
  const open = openEpics(world.epics, scope.area);
  if (open.length === 0) throw noOpenEpics(scope.area);
  return open;
}

const cleaned = (text: string | null | undefined, max: number) => {
  const clean = text ? cleanText(text, max) : "";
  return clean ? clean : null;
};

/** Core's `qa::build_input`. */
export function buildQaInput(world: RunWorld, scope: RunScope, repository: Repo, ask: QaAsk): QaInput {
  const all = epicsOf(world, scope);
  const title =
    scope.kind === "epic"
      ? cleanText(all[0]?.title ?? "", MAX_RUN_TITLE_CHARS)
      : scope.kind === "category"
        ? cleanText(world.categories.find((c) => c.name === scope.category)?.title ?? "", MAX_RUN_TITLE_CHARS)
        : everythingTitle(scope.area);
  const suggested = ask.branch ? null : suggestedBranch(all);
  let leftOut = Math.max(0, all.length - MAX_QA_EPICS);
  const epics = all.slice(0, MAX_QA_EPICS).map((epic): QaEpic => {
    leftOut += Math.max(0, epic.items.length - MAX_QA_ITEMS);
    return {
      id: epic.id,
      title: cleanText(epic.title, MAX_RUN_TITLE_CHARS),
      summary: cleaned(epic.summary, MAX_RUN_SUMMARY_CHARS),
      category: epic.category,
      project: epic.project,
      milestone: cleaned(epic.observed?.milestone, MAX_RUN_TITLE_CHARS),
      anchor: epic.anchor ? `${epic.anchor.repo}#${epic.anchor.number}` : null,
      items: epic.items.slice(0, MAX_QA_ITEMS).map((join) => itemOf(world, join)),
    };
  });
  // Core cuts an input longer than its `MAX_QA_INPUT_CHARS` down; the mock's are far shorter.
  return {
    scope,
    title,
    repository,
    branch: ask.branch,
    suggestedBranch: suggested,
    parts: [...ask.parts],
    epics,
    leftOutCount: leftOut,
  };
}

/** Core's `VerdictCounts::of`. */
export function verdictCounts(checks: readonly QaCheck[]): VerdictCounts {
  const counts: VerdictCounts = { passed: 0, failed: 0, blocked: 0, notRun: 0, total: 0 };
  const slot: Record<Verdict, keyof VerdictCounts> = { pass: "passed", fail: "failed", blocked: "blocked", notRun: "notRun" };
  for (const check of checks) {
    counts[slot[check.verdict]] += 1;
    counts.total += 1;
  }
  return counts;
}

/** Core's `QaReport::read`: the answer it gives, and everything wrong with it. */
export function readQaReport(report: QaReport, input: QaInput): { answer: QaAnswer; problems: Problem[] } {
  const known = input.epics.map((e) => e.id);
  const problems: Problem[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });
  const count = (field: string, what: string, length: number, max: number) => {
    if (length > max) add(field, `There are ${length} ${what}; the most is ${max}.`);
  };
  const atMost = (field: string, what: string, text: string, max: number) => {
    if (chars(text) > max) add(field, `${what} is ${chars(text)} characters long; the most is ${max}.`);
  };
  const oneLine = (field: string, what: string, text: string, max: number) => {
    if (!text.trim()) add(field, `${what} is empty.`);
    else atMost(field, what, text, max);
  };
  const line = (text: string) => cleanText(text, Number.MAX_SAFE_INTEGER);
  const epicsOfCheck = (field: string, texts: readonly string[]): string[] => {
    const read: string[] = [];
    texts.forEach((text, index) => {
      const id = text.trim();
      if (!EPIC_ID.test(id)) add(`${field}[${index}]`, `"${shown(text)}" is not the id of an epic, such as R-3.`);
      else if (!known.includes(id)) add(`${field}[${index}]`, `Epic ${id} was not in the input.`);
      else if (!read.includes(id)) read.push(id);
    });
    return read;
  };

  const summary = plainText(report.summary, Number.MAX_SAFE_INTEGER);
  oneLine("summary", "The summary", summary, MAX_QA_SUMMARY_CHARS);
  const net = report.network;
  if (net.nodes > MAX_QA_NODES) add("network.nodes", `The network has ${net.nodes} nodes; the most is ${MAX_QA_NODES}.`);
  const platform = line(net.platform);
  atMost("network.platform", "Platform's version", platform, MAX_QA_VERSION_CHARS);
  const core = line(net.core);
  atMost("network.core", "Core's version", core, MAX_QA_VERSION_CHARS);
  if (net.commits.length === 0) add("network.commits", "Name at least one commit of dashpay/platform that was tested.");
  count("network.commits", "commits", net.commits.length, MAX_QA_COMMITS);
  const commits: ReadCommit[] = [];
  net.commits.forEach((commit, index) => {
    const field = `network.commits[${index}]`;
    const repoText = commit.repository.trim();
    let repoOk = false;
    if (!REPO.test(repoText)) add(`${field}.repository`, `"${shown(commit.repository)}" is not a repository as owner/name.`);
    else if (!sameRepo(repoText, input.repository)) add(`${field}.repository`, `${repoText} is not the repository that was tested.`);
    else repoOk = true;
    const sha = commit.sha.trim();
    if (!SHA.test(sha)) add(`${field}.sha`, `"${shown(commit.sha)}" is not a commit id.`);
    else if (repoOk) commits.push({ repo: repoText, sha });
  });
  count("checks", "checks", report.checks.length, MAX_QA_CHECKS);
  const named = new Set<string>();
  const checks = report.checks.map((check, index): QaCheck => {
    const field = `checks[${index}]`;
    const id = line(check.id);
    oneLine(`${field}.id`, "The check's id", id, MAX_QA_CHECK_ID_CHARS);
    const key = `${check.source}\u0000${id.toLowerCase()}`;
    if (id && named.has(key)) add(`${field}.id`, `The check ${shown(id)} is named twice.`);
    else if (id) named.add(key);
    const title = line(check.title);
    oneLine(`${field}.title`, "The check's title", title, MAX_QA_CHECK_TITLE_CHARS);
    const part = PART_OF[check.source];
    if (part && !input.parts.includes(part)) add(`${field}.source`, `The ${PART_LABEL[part]} was not asked for.`);
    count(`${field}.epics`, "epics", check.epics.length, MAX_QA_CHECK_EPICS);
    const epics = epicsOfCheck(`${field}.epics`, check.epics);
    const note = line(check.note);
    atMost(`${field}.note`, "The note", note, MAX_QA_NOTE_CHARS);
    return { id, title, source: check.source, epics, verdict: check.verdict, note };
  });
  const covered = new Set(checks.flatMap((check) => check.epics));
  epicsOfCheck("uncoveredEpics", report.uncoveredEpics).forEach((epic, index) => {
    if (covered.has(epic)) add(`uncoveredEpics[${index}]`, `${epic} is said to be covered by no check, but a check covers it.`);
  });
  count("networkProblems", "lines of what went wrong", report.networkProblems.length, MAX_QA_NETWORK_PROBLEMS);
  const networkProblems = report.networkProblems.map((text, index) => {
    const kept = line(text);
    oneLine(`networkProblems[${index}]`, "The line", kept, MAX_QA_NOTE_CHARS);
    return kept;
  });
  return {
    answer: {
      summary,
      network: { kind: net.kind, nodes: net.nodes, platform, core, commits },
      parts: [...input.parts],
      checks,
      counts: verdictCounts(checks),
      uncovered: known.filter((epic) => !covered.has(epic)),
      networkProblems,
    },
    problems: problems.slice(0, MAX_RUN_PROBLEMS),
  };
}

/** Core's `CoveringCheck`. */
export interface CoveringCheck {
  source: CheckSource;
  id: string;
  verdict: Verdict;
}

/** Core's `EpicQaRecord`: what the register keeps of one epic. The mock keeps no table: it works them out from every run (`recordsOf`). */
export interface EpicQaRecord {
  coverage: QaCoverage;
  checks: CoveringCheck[];
}

/** Core's `QaCoverage::replaces`: a run whose network never came up takes the place only of nothing, or of another such run. */
export function replaces(next: QaCoverage, previous: QaCoverage): boolean {
  if (next.state === "neverRun") return false;
  if (next.state === "noNetwork") return previous.state === "neverRun" || previous.state === "noNetwork";
  return true;
}

/** Core's `answered_epics`: the epics a QA answer had in scope, from the answer alone. */
export function answeredEpics(answer: QaAnswer): string[] {
  const epics = new Set<string>();
  for (const check of answer.checks) for (const epic of check.epics) epics.add(epic);
  for (const epic of answer.uncovered) epics.add(epic);
  return [...epics].sort((a, b) => epicNumber(a) - epicNumber(b));
}

/** Core's `record_of`. */
export function recordOf(run: string, endedAt: string, answer: QaAnswer, epic: string): EpicQaRecord | null {
  const covering = answer.checks.filter((check) => check.epics.includes(epic));
  if (covering.length === 0 && !answer.uncovered.includes(epic)) return null;
  if (answer.network.nodes === 0) return { coverage: { state: "noNetwork", run, endedAt }, checks: [] };
  if (covering.length === 0) return { coverage: { state: "notCovered", run, endedAt }, checks: [] };
  return {
    coverage: {
      state: "tested",
      run,
      endedAt,
      counts: verdictCounts(covering),
      network: answer.network.kind,
      commit: answer.network.commits[0] ?? null,
    },
    checks: covering.map((check) => ({ source: check.source, id: check.id, verdict: check.verdict })),
  };
}

/** Core's `records_of`: what is kept of each epic after every QA run answered, in the order they ended. */
export function recordsOf(runs: readonly RoadmapRun[]): Map<string, EpicQaRecord> {
  const answered = runs
    .filter((run) => run.kind === "qa" && run.endedAt && run.state.state === "done" && run.state.answer.kind === "qa")
    .sort((a, b) => (a.endedAt! < b.endedAt! ? -1 : a.endedAt! > b.endedAt! ? 1 : 0));
  const records = new Map<string, EpicQaRecord>();
  for (const run of answered) {
    if (run.state.state !== "done" || run.state.answer.kind !== "qa") continue;
    const answer: QaAnswer = run.state.answer;
    for (const epic of answeredEpics(answer)) {
      const record = recordOf(run.id, run.endedAt!, answer, epic);
      const kept = records.get(epic);
      if (record && (!kept || replaces(record.coverage, kept.coverage))) records.set(epic, record);
    }
  }
  return records;
}

/** Core's `qa::coverage`. */
export function coverage(runs: readonly RoadmapRun[], epic: string): QaCoverage {
  return recordsOf(runs).get(epic)?.coverage ?? { state: "neverRun" };
}

/** Core's `QaRollup::of`. */
export function qaRollupOf(records: readonly (EpicQaRecord | undefined)[]): QaRollup {
  const rollup: QaRollup = {
    epics: 0,
    tested: 0,
    notCovered: 0,
    noNetwork: 0,
    neverRun: 0,
    counts: { passed: 0, failed: 0, blocked: 0, notRun: 0, total: 0 },
    lastEndedAt: null,
  };
  const seen = new Set<string>();
  for (const record of records) {
    rollup.epics += 1;
    const coverage = record?.coverage ?? { state: "neverRun" as const };
    if (coverage.state === "neverRun") {
      rollup.neverRun += 1;
      continue;
    }
    if (coverage.state === "notCovered") rollup.notCovered += 1;
    else if (coverage.state === "noNetwork") rollup.noNetwork += 1;
    else rollup.tested += 1;
    if (!rollup.lastEndedAt || coverage.endedAt > rollup.lastEndedAt) rollup.lastEndedAt = coverage.endedAt;
    for (const check of record?.checks ?? []) {
      const key = JSON.stringify([coverage.run, check.source, check.id]);
      if (seen.has(key)) continue;
      seen.add(key);
      const slot = check.verdict === "pass" ? "passed" : check.verdict === "fail" ? "failed" : check.verdict === "blocked" ? "blocked" : "notRun";
      rollup.counts[slot] += 1;
      rollup.counts.total += 1;
    }
  }
  return rollup;
}

/** Core's `QaCoverageQuery::scope`. */
export function qaQueryScope(query: QaCoverageQuery): RunScope {
  if (query.epic != null) return { kind: "epic", epic: query.epic };
  if (query.category != null) return { kind: "category", category: query.category };
  return query.area != null ? { kind: "everything", area: query.area } : { kind: "everything" };
}

/** Core's `QaCoverageResponse::of`, over `recordsOf(runs)`. */
export function qaCoverageOf(world: RunWorld, runs: readonly RoadmapRun[], query: QaCoverageQuery): QaCoverageResponse {
  const scope = qaQueryScope(query);
  let epics: Epic[];
  try {
    epics = epicsOf(world, scope);
  } catch (e) {
    if (e instanceof DecisionsError && e.code === "invalid_transition") epics = [];
    else throw e;
  }
  const records = recordsOf(runs);
  const rollupOf = (part: readonly Epic[]) => qaRollupOf(part.map((epic) => records.get(epic.id)));
  const categories: CategoryQa[] = [];
  if (scope.kind === "everything") {
    for (const category of world.categories) {
      const held = epics.filter((epic) => epic.category === category.name);
      if (held.length > 0) {
        const all = openEpicsOf(world.epics, category.name);
        categories.push({ category: category.name, rollup: rollupOf(held), branch: suggestedBranch(all) });
      }
    }
    const inNone = epics.filter((epic) => !epic.category || !world.categories.some((c) => c.name === epic.category));
    if (inNone.length > 0) categories.push({ category: null, rollup: rollupOf(inNone), branch: null });
  }
  return {
    branch: suggestedBranch(epics),
    epics: epics.map((epic): EpicQa => ({ epic: epic.id, coverage: records.get(epic.id)?.coverage ?? { state: "neverRun" } })),
    rollup: rollupOf(epics),
    categories,
  };
}

/** Core's `RoadmapRun::accept` for a QA run: the answer, or every problem. */
export function acceptQaReport(run: RoadmapRun, device: string, report: QaReport, model: string): QaAnswer {
  checkHolder(run, device);
  if (!run.input) throw fail("invalid_transition", "This run is already over.");
  const problems: Problem[] = [];
  if (!model.trim()) problems.push({ field: "model", message: "The model's name is empty." });
  if (run.input.kind !== "qa") {
    problems.push({ field: "report.kind", message: "The report is not of the run's kind." });
    throw fail("invalid_input", problems.map((p) => `${p.field}: ${p.message}`).join(" "), problems);
  }
  const { answer, problems: found } = readQaReport(report, run.input);
  problems.push(...found);
  if (problems.length > 0) throw fail("invalid_input", problems.map((p) => `${p.field}: ${p.message}`).join(" "), problems);
  return answer;
}

/** Core's `RoadmapRun::finish` with a QA answer. */
export function finishQaRun(run: RoadmapRun, device: string, answer: QaAnswer, thread: string, model: string, now: number): RoadmapRun {
  checkHolder(run, device);
  return { ...run, state: { state: "done", answer: { kind: "qa", ...answer } }, thread, model: model.trim(), endedAt: iso_(now) };
}
