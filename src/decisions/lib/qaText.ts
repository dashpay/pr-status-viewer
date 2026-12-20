// The words of QA runs: a check's verdict and source, the parts a run is
// asked to run, what QA has shown of an epic ("12 of 14 passed (1 failed, 1
// blocked) on a local network, 2 days ago, at platform abc1234", "No network
// came up, 2 days ago", "Never run", "No check covers this"), of a category
// ("QA on a local network: 9 of 15 epics covered, 41 of 44 checks passed, last
// run 2 days ago"), the line about a finished run, and the asking dialog's
// sentences.
// Core's own labels are copied here, and a test reads core's files and fails
// when they differ. Only the QA chunk (`Qa.tsx`) imports this file.

import type { CheckSource, QaAnswer, QaCoverage, QaCoverageKind, QaPart, QaRollup, RoadmapArea, RoadmapRunView, RunScope, Verdict, VerdictCounts } from "../types";
import { ROADMAP_AREA_LABEL } from "./roadmapText";

/** Core's `Verdict::label`: a check's verdict, in words, never by colour alone. */
export const VERDICT_LABEL: Record<Verdict, string> = {
  pass: "Passed",
  fail: "Failed",
  blocked: "Blocked",
  notRun: "Not run",
};

/** Core's `CheckSource::label`: where a check comes from. */
export const CHECK_SOURCE_LABEL: Record<CheckSource, string> = {
  testSuite: "Test suite",
  swiftPlan: "Swift plan",
  kotlinPlan: "Kotlin plan",
  other: "Other",
};

/** Core's `QaPart::label`: a part's box in the asking dialog. */
export const QA_PART_LABEL: Record<QaPart, string> = {
  testSuite: "Platform test suite",
  swiftPlan: "Swift example app plan",
  kotlinPlan: "Kotlin example app plan",
};

/** Core's `QaPart::ALL`, in its order. */
export const QA_PARTS: readonly QaPart[] = ["testSuite", "swiftPlan", "kotlinPlan"];

/** Core's `QaCoverageKind::label`: what QA has shown of an epic, where there are no counts. */
export const QA_COVERAGE_LABEL: Record<QaCoverageKind, string> = {
  neverRun: "Never run",
  notCovered: "No check covers this",
  noNetwork: "No network came up",
  tested: "Tested",
};

/** Core's `QA_MODEL_LABEL`: the model every QA run runs. */
export const QA_MODEL_LABEL = "Opus 5.5";

/** The button that asks for QA of an epic or a category. */
export const START_QA = "Start QA";
/** The button on the Roadmap that asks for QA of every open epic. */
export const TEST_EVERYTHING = "Test everything";
/** The one line where QA cannot be read because the team's service does not answer. */
export const QA_NEEDS_SERVICE = "QA needs the team's decisions service, which is not connected.";
/** The dialog's sentence on what a run costs. */
export const QA_COST = `It runs with ${QA_MODEL_LABEL}, can take several hours and costs model time.`;
/** Under the branch field. */
export const QA_BRANCH_HINT = "A branch of dashpay/platform. Leave it empty for the repository's default branch.";

/** Every open epic, or those of one area: "every open epic", "every open epic in the Mobile area". */
export function everythingWords(area: RoadmapArea | null | undefined): string {
  return area ? `every open epic in the ${ROADMAP_AREA_LABEL[area]} area` : "every open epic";
}

/** What a QA run is about, for a sentence: "R-3", "the category PQAI", "every open epic" or "every open epic in the Mobile area". */
export function qaScopeWords(scope: RunScope, title: string): string {
  if (scope.kind === "everything") return everythingWords(scope.area);
  return scope.kind === "epic" ? scope.epic : `the category ${title}`;
}

/** The button that asks for QA of every open epic, of the area the screen shows: "Test everything", "Test everything in Mobile". */
export function testEverythingLabel(area: RoadmapArea | null | undefined): string {
  return area ? `${TEST_EVERYTHING} in ${ROADMAP_AREA_LABEL[area]}` : TEST_EVERYTHING;
}

/** The title of the confirmation of a run of everything: "Test everything on a local network", "Test everything in Mobile on a local network". */
export function testEverythingTitle(area: RoadmapArea | null | undefined): string {
  return area ? `Test everything in ${ROADMAP_AREA_LABEL[area]} on a local network` : "Test everything on a local network";
}

/** The dialog's first sentence: what is tested, and on whose computer. */
export function qaWhat(scope: RunScope, title: string, login: string | null): string {
  const whose = login ? `a computer of ${login}'s` : "a computer of yours";
  return `QA of ${qaScopeWords(scope, title)}: ${whose} with “Run QA on this computer” on brings up a local network of dashpay/platform, runs the parts below against it, and says which checks pass and which epics no check covers. It tests only: it changes no code and files nothing.`;
}

/** How long ago, in words: "just now", "5 minutes ago", "3 hours ago", "2 days ago". */
export function agoInWords(iso: string | null | undefined, now: number): string {
  const at = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(at)) return "at an unknown time";
  const minutes = Math.floor((now - at) / 60_000);
  if (minutes < 1) return "just now";
  const unit = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"} ago`;
  if (minutes < 60) return unit(minutes, "minute");
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return unit(hours, "hour");
  return unit(Math.floor(hours / 24), "day");
}

/** The short form of a commit id. */
export function shortCommit(sha: string): string {
  return sha.slice(0, 7);
}

/** The counts beside "passed": "1 failed, 2 blocked, 3 not run", leaving out the noughts. */
export function otherCounts(counts: VerdictCounts): string {
  const parts: string[] = [];
  if (counts.failed) parts.push(`${counts.failed} failed`);
  if (counts.blocked) parts.push(`${counts.blocked} blocked`);
  if (counts.notRun) parts.push(`${counts.notRun} not run`);
  return parts.join(", ");
}

/** How checks came out: "12 of 14 passed (1 failed, 1 blocked)", or with `noun`, "12 of 14 checks passed (…)". */
export function countsText(counts: VerdictCounts, noun = false): string {
  const rest = otherCounts(counts);
  const what = noun ? ` ${counts.total === 1 ? "check" : "checks"}` : "";
  return `${counts.passed} of ${counts.total}${what} passed${rest ? ` (${rest})` : ""}`;
}

/** What QA has shown of one epic, as one line: "12 of 14 passed (1 failed, 1 blocked) on a local network, 2 days ago, at platform abc1234", or "No network came up, 2 days ago". */
export function epicQaLine(coverage: QaCoverage, now: number): string {
  if (coverage.state === "noNetwork") return `${QA_COVERAGE_LABEL.noNetwork}, ${agoInWords(coverage.endedAt, now)}`;
  if (coverage.state !== "tested") return QA_COVERAGE_LABEL[coverage.state];
  const at = coverage.commit ? `, at platform ${shortCommit(coverage.commit.sha)}` : "";
  return `${countsText(coverage.counts)} on a local network, ${agoInWords(coverage.endedAt, now)}${at}`;
}

/** The start of a part's line. */
export const PART_QA_LABEL = "QA on a local network:";

/** What QA has shown of a part of the roadmap (a category's epics), after `PART_QA_LABEL`: "9 of 15 epics covered, 41 of 44 checks passed, last run 2 days ago", or "never run". Null for a part with no epic. */
export function partQaText(rollup: QaRollup, now: number): string | null {
  if (rollup.epics === 0) return null;
  if (rollup.neverRun === rollup.epics) return "never run";
  const epics = (n: number) => `${n} ${n === 1 ? "epic" : "epics"}`;
  const parts = [`${rollup.tested} of ${epics(rollup.epics)} covered`];
  if (rollup.counts.total > 0) parts.push(countsText(rollup.counts, true));
  if (rollup.noNetwork > 0) parts.push(`no network came up for ${epics(rollup.noNetwork)}`);
  if (rollup.lastEndedAt) parts.push(`last run ${agoInWords(rollup.lastEndedAt, now)}`);
  return parts.join(", ");
}

/** The one line about a finished QA run: counts, network, when, commit and computer. */
export function qaRunLine(run: RoadmapRunView, answer: QaAnswer, now: number): string {
  const nodes = answer.network.nodes;
  const network = nodes > 0 ? `on a local network of ${nodes} ${nodes === 1 ? "node" : "nodes"}` : "with no network up";
  const commit = answer.network.commits[0];
  const parts = [countsText(answer.counts), network, agoInWords(run.endedAt, now)];
  if (commit) parts.push(`at platform ${shortCommit(commit.sha)}`);
  if (run.computer) parts.push(`on ${run.computer}`);
  return parts.join(", ");
}

/** What a QA run that waits or runs tests, for its status line: "Tests the Swift example app plan at v5.2-dev". */
export function qaAskLine(run: RoadmapRunView): string | null {
  if (!run.qa) return null;
  const parts = run.qa.parts.map((part) => QA_PART_LABEL[part]);
  const named = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}` : (parts[0] ?? "nothing");
  return `Tests the ${named} at ${run.qa.branch ?? "the suggested branch"}.`;
}
