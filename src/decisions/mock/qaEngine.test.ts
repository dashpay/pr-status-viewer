// The mock's copy of core's QA rules, held to the same cases as core's own
// tests (`crates/decisions-core/src/roadmap/runs/qa.rs`) and to core's
// fixture: the QA run there is replayed through these rules and must come
// out as the file shows it.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/qa-run.json";
// Core's own files, so the limits and the words below cannot drift from them.
import coreLimits from "../../../crates/decisions-core/src/limits.rs?raw";
import coreQa from "../../../crates/decisions-core/src/roadmap/runs/qa.rs?raw";
import { DecisionsError } from "../api";
import type { Epic, QaInput, QaReport, RoadmapRun, RoadmapSource } from "../types";
import {
  EVERYTHING_TITLE,
  MAX_QA_CHECKS,
  MAX_QA_CHECK_EPICS,
  MAX_QA_COMMITS,
  MAX_QA_EPICS,
  MAX_QA_INPUT_CHARS,
  MAX_QA_ITEMS,
  MAX_QA_NETWORK_PROBLEMS,
  MAX_QA_NODES,
  MAX_QA_NOTE_CHARS,
  MAX_QA_SUMMARY_CHARS,
  MAX_QA_VERSION_CHARS,
  QA_MODEL,
  QA_REPOSITORY,
  QA_RUN_LEASE_SECONDS,
  acceptQaReport,
  buildQaInput,
  coverage,
  finishQaRun,
  milestoneVersion,
  qaAskOf,
  qaCoverageOf,
  qaScopeTarget,
  readQaReport,
  suggestedBranch,
} from "./qaEngine";
import { askRun, claimRun, scopeTarget, type RunWorld } from "./roadmapRunEngine";
import { applyEpicChanges, epicFromNew, putCategory } from "./roadmapEngine";

const dec = (day: number, minutes = 0) => Date.UTC(2026, 11, day, 12) + minutes * 60_000;
const sam: RoadmapSource = { kind: "person", login: "sam" };

function refusal(run: () => unknown): DecisionsError {
  try {
    run();
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("it was not refused");
}

/** The world of core's fixture: R-1, imported from issue 7012 in the milestone v5.2 and put in PQAI, and R-2. */
function world(): RunWorld {
  const at = dec(18);
  let first = epicFromNew({ title: "Segwit" }, "R-1", sam, dec(17));
  first = applyEpicChanges(
    first,
    [
      { field: "title", value: "Post-quantum identity keys" },
      { field: "category", value: "pqai" },
      { field: "project", value: QA_REPOSITORY },
    ],
    sam,
    first.version,
    at,
  ).epic;
  first = {
    ...first,
    anchor: { repo: QA_REPOSITORY, number: 7012 },
    observed: { title: "Epic", open: true, milestone: "v5.2", subIssues: null, url: "https://github.com/dashpay/platform/issues/7012", observedAt: "2026-12-17T12:00:00Z" },
  } as Epic;
  let second = epicFromNew({ title: "Segwit" }, "R-2", sam, dec(17));
  second = applyEpicChanges(second, [{ field: "title", value: "Key rotation" }], sam, second.version, at).epic;
  return {
    categories: [putCategory(null, "pqai", "PQAI", null, sam, at)],
    epics: [first, second],
    decisions: [],
    questions: [],
    expectations: [],
  };
}

/** The report of core's fixture. */
const report = (): QaReport => ({
  summary:
    "Identities and their keys work on a local network of three nodes. The Swift app does not offer the new key type yet, and the Kotlin plan could not run.",
  network: {
    kind: "local",
    nodes: 3,
    platform: "2.1.0-dev.3",
    core: "dashpay/dashd:22.1.0",
    commits: [{ repository: QA_REPOSITORY, sha: "abc1234def5678abc1234def5678abc1234def56" }],
  },
  checks: [
    { id: "CORE-05", title: "Create an identity with a post-quantum key", source: "swiftPlan", epics: ["R-1"], verdict: "fail", note: "The key type list has no post-quantum entry." },
    { id: "Platform Identity should be able to create an identity", title: "Create an identity", source: "testSuite", epics: ["R-1"], verdict: "pass", note: "" },
    { id: "KOT-01", title: "Create a wallet", source: "kotlinPlan", epics: ["R-1"], verdict: "blocked", note: "No Android emulator on this computer." },
  ],
  uncoveredEpics: ["R-2"],
  networkProblems: [],
});

/** Sam's QA run of everything, asked at noon on the 20th and taken a minute later. */
function taken(): RoadmapRun {
  const w = world();
  const scope = { kind: "everything" } as const;
  const { title, repo } = qaScopeTarget(w, scope);
  const ask = qaAskOf("qa", null)!;
  const run = askRun("run_2", "qa", scope, title, repo, "sam", dec(20), ask);
  return claimRun(run, "sam", "dev_mac", "Sam's Mac Studio", { kind: "qa", ...buildQaInput(w, scope, repo, ask) }, dec(20, 1));
}

const input = (run: RoadmapRun): QaInput => {
  if (run.input?.kind !== "qa") throw new Error("not a QA run");
  return run.input;
};

describe("core's numbers and words", () => {
  it("should hold the limits core holds", () => {
    const limit = (name: string) =>
      Number(
        (coreLimits.match(new RegExp(`pub const ${name}: \\w+ = ([0-9_ *]+);`)) ?? [])[1]
          ?.replace(/_/g, "")
          .split("*")
          .reduce((a, b) => String(Number(a) * Number(b))),
      );
    expect(limit("QA_RUN_LEASE_SECONDS")).toBe(QA_RUN_LEASE_SECONDS);
    expect(limit("MAX_QA_EPICS")).toBe(MAX_QA_EPICS);
    expect(limit("MAX_QA_ITEMS")).toBe(MAX_QA_ITEMS);
    expect(limit("MAX_QA_INPUT_CHARS")).toBe(MAX_QA_INPUT_CHARS);
    expect(limit("MAX_QA_SUMMARY_CHARS")).toBe(MAX_QA_SUMMARY_CHARS);
    expect(limit("MAX_QA_CHECKS")).toBe(MAX_QA_CHECKS);
    expect(limit("MAX_QA_NOTE_CHARS")).toBe(MAX_QA_NOTE_CHARS);
    expect(limit("MAX_QA_CHECK_EPICS")).toBe(MAX_QA_CHECK_EPICS);
    expect(limit("MAX_QA_NETWORK_PROBLEMS")).toBe(MAX_QA_NETWORK_PROBLEMS);
    expect(limit("MAX_QA_VERSION_CHARS")).toBe(MAX_QA_VERSION_CHARS);
    expect(limit("MAX_QA_NODES")).toBe(MAX_QA_NODES);
    expect(limit("MAX_QA_COMMITS")).toBe(MAX_QA_COMMITS);
  });

  it("should name the model, the repository and everything as core does", () => {
    expect(coreQa).toContain(`pub const QA_MODEL: &str = "${QA_MODEL}";`);
    expect(coreQa).toContain(`pub const QA_REPOSITORY: &str = "${QA_REPOSITORY}";`);
    expect(coreQa).toContain(`pub const EVERYTHING_TITLE: &str = "${EVERYTHING_TITLE}";`);
  });
});

describe("the rules", () => {
  it("should test dashpay/platform, and refuse everything to \"What's left?\"", () => {
    const w = world();
    expect(qaScopeTarget(w, { kind: "everything" })).toEqual({ title: "Everything", repo: QA_REPOSITORY });
    // R-2 has no project: QA tests dashpay/platform all the same.
    expect(qaScopeTarget(w, { kind: "epic", epic: "R-2" }).repo).toBe(QA_REPOSITORY);
    expect(refusal(() => qaScopeTarget(w, { kind: "epic", epic: "R-9" })).code).toBe("not_found");
    const none = refusal(() => qaScopeTarget({ ...w, epics: [] }, { kind: "everything" }));
    expect(none.message).toBe("The roadmap has no open epic to test.");
    const left = refusal(() => scopeTarget(w, { kind: "everything" }));
    expect(left.code).toBe("invalid_input");
    expect(left.problems?.[0]?.field).toBe("scope");
  });

  it("should ask a QA run with its parts once each, and only a QA run", () => {
    expect(qaAskOf("qa", null)).toEqual({ branch: null, parts: ["testSuite", "swiftPlan", "kotlinPlan"] });
    expect(qaAskOf("qa", { branch: "v5.2-dev", parts: ["kotlinPlan", "testSuite", "kotlinPlan"] })).toEqual({ branch: "v5.2-dev", parts: ["testSuite", "kotlinPlan"] });
    expect(refusal(() => qaAskOf("qa", { branch: null, parts: [] })).problems?.[0]?.field).toBe("qa.parts");
    expect(qaAskOf("whatsLeft", null)).toBeNull();
    expect(refusal(() => qaAskOf("whatsLeft", { branch: null, parts: ["testSuite"] })).problems?.[0]?.field).toBe("qa");
  });

  it("should suggest the dev branch of the newest milestone, as core does", () => {
    expect(milestoneVersion("v5.2")).toEqual([5, 2]);
    expect(milestoneVersion("v5.2.0")).toEqual([5, 2]);
    expect(milestoneVersion("Platform 6.10.1")).toEqual([6, 10]);
    expect(milestoneVersion("Q3 2026")).toBeNull();
    expect(milestoneVersion("2026.1")).toBeNull();
    expect(milestoneVersion("v5")).toBeNull();
    expect(suggestedBranch(world().epics)).toBe("v5.2-dev");
    expect(suggestedBranch([world().epics[1]!])).toBeNull();
  });

  it("should refuse a report that names what it was not given or asked, as core does", () => {
    const held = taken();
    const bad = report();
    bad.checks.push({ id: "CORE-05", title: "Again", source: "swiftPlan", epics: ["R-9", "nope"], verdict: "pass", note: "" });
    bad.uncoveredEpics = ["R-1"];
    bad.network.commits.push({ repository: "dashpay/dash", sha: "xyz" });
    const onlySwift = { ...input(held), parts: ["swiftPlan" as const] };
    expect(readQaReport(bad, onlySwift).problems.map((p) => p.field)).toEqual([
      "network.commits[1].repository",
      "network.commits[1].sha",
      "checks[1].source",
      "checks[2].source",
      "checks[3].id",
      "checks[3].epics[0]",
      "checks[3].epics[1]",
      "uncoveredEpics[0]",
    ]);
    expect(refusal(() => acceptQaReport(held, "dev_mac", bad, QA_MODEL)).code).toBe("invalid_input");
  });

  it("should say what the latest QA run that had an epic in scope showed", () => {
    const held = taken();
    const done = finishQaRun(held, "dev_mac", acceptQaReport(held, "dev_mac", report(), QA_MODEL), "thr_qa", QA_MODEL, dec(20, 361));
    expect(coverage([done], "R-1")).toMatchObject({ state: "tested", run: "run_2", counts: { passed: 1, failed: 1, blocked: 1, notRun: 0, total: 3 } });
    expect(coverage([done], "R-2")).toEqual({ state: "notCovered", run: "run_2", endedAt: "2026-12-20T18:01:00Z" });
    expect(coverage([done], "R-9")).toEqual({ state: "neverRun" });
    expect(coverage([held], "R-1")).toEqual({ state: "neverRun" });
    const all = qaCoverageOf(world(), [done], {});
    expect(all.branch).toBe("v5.2-dev");
    expect(all.epics.map((e) => [e.epic, e.coverage.state])).toEqual([
      ["R-1", "tested"],
      ["R-2", "notCovered"],
    ]);
    expect(qaCoverageOf(world(), [done], { category: "pqai" }).epics).toHaveLength(1);
  });
});

describe("core's fixture", () => {
  it("should come out as core's QA fixture shows it when its run is replayed", () => {
    const held = taken();
    expect(held.claim?.expiresAt).toBe("2026-12-20T21:01:00Z");
    const answer = acceptQaReport(held, "dev_mac", report(), QA_MODEL);
    const run = finishQaRun(held, "dev_mac", answer, "thr_qa", QA_MODEL, dec(20, 361));
    // Core writes times without the milliseconds JavaScript adds.
    const written = JSON.parse(JSON.stringify(run).replace(/\.000Z/g, "Z"));
    expect(written).toEqual(fixture);
  });
});
