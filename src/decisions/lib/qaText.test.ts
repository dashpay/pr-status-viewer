import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import coreQa from "../../../crates/decisions-core/src/roadmap/runs/qa.rs?raw";
import type { QaAnswer, RoadmapRunView } from "../types";
import {
  CHECK_SOURCE_LABEL,
  QA_COVERAGE_LABEL,
  QA_MODEL_LABEL,
  QA_PARTS,
  QA_PART_LABEL,
  VERDICT_LABEL,
  agoInWords,
  epicQaLine,
  partQaText,
  qaAskLine,
  qaRunLine,
  qaScopeWords,
  qaWhat,
  testEverythingTitle,
} from "./qaText";

const camel = (name: string) => name.charAt(0).toLowerCase() + name.slice(1);

/** Every `Type::Variant => "words"` in core's file, in its order. */
function labels(type: string): [string, string][] {
  return [...coreQa.matchAll(new RegExp(`${type}::(\\w+) => "([^"]*)"`, "g"))].map((m) => [camel(m[1]!), m[2]!]);
}

const NOW = Date.parse("2026-12-22T12:00:00Z");

describe("core's words", () => {
  it("should name each verdict, source, part and coverage as core's label functions do, in core's order", () => {
    expect(labels("Verdict")).toEqual(Object.entries(VERDICT_LABEL));
    expect(labels("CheckSource")).toEqual(Object.entries(CHECK_SOURCE_LABEL));
    expect(labels("QaPart")).toEqual(Object.entries(QA_PART_LABEL));
    expect(labels("QaCoverageKind")).toEqual(Object.entries(QA_COVERAGE_LABEL));
    expect(Object.keys(QA_PART_LABEL)).toEqual([...QA_PARTS]);
    expect(coreQa).toContain(`pub const QA_MODEL_LABEL: &str = "${QA_MODEL_LABEL}";`);
  });
});

describe("the lines", () => {
  it("should say what QA has shown of an epic in one line", () => {
    expect(
      epicQaLine(
        {
          state: "tested",
          run: "run_2",
          endedAt: "2026-12-20T12:00:00Z",
          counts: { passed: 12, failed: 1, blocked: 1, notRun: 0, total: 14 },
          network: "local",
          commit: { repo: "dashpay/platform", sha: "abc1234def5678abc1234def5678abc1234def56" },
        },
        NOW,
      ),
    ).toBe("12 of 14 passed (1 failed, 1 blocked) on a local network, 2 days ago, at platform abc1234");
    // A run whose network never came up tested nothing: it is never "0 of 14 passed".
    expect(epicQaLine({ state: "noNetwork", run: "run_3", endedAt: "2026-12-21T12:00:00Z" }, NOW)).toBe("No network came up, 1 day ago");
    expect(epicQaLine({ state: "neverRun" }, NOW)).toBe("Never run");
    expect(epicQaLine({ state: "notCovered", run: "run_2", endedAt: "2026-12-20T12:00:00Z" }, NOW)).toBe("No check covers this");
    expect(agoInWords("2026-12-22T11:59:30Z", NOW)).toBe("just now");
    expect(agoInWords("2026-12-22T11:00:00Z", NOW)).toBe("1 hour ago");
    expect(agoInWords("2026-12-22T11:55:00Z", NOW)).toBe("5 minutes ago");
  });

  it("should say what a run tests, what it found, and what the dialog asks", () => {
    const run: RoadmapRunView = {
      id: "run_2",
      kind: "qa",
      scope: { kind: "everything" },
      title: "Everything",
      repo: "dashpay/platform",
      askedBy: "sam",
      askedAt: "2026-12-21T12:00:00Z",
      runBy: "sam",
      state: { state: "running" },
      computer: "Sam's Mac Studio",
      startedAt: "2026-12-21T12:01:00Z",
      leaseUntil: null,
      thread: null,
      model: null,
      endedAt: "2026-12-21T18:00:00Z",
      qa: { branch: null, parts: ["swiftPlan", "kotlinPlan"] },
    };
    expect(qaAskLine(run)).toBe("Tests the Swift example app plan and Kotlin example app plan at the suggested branch.");
    expect(qaAskLine({ ...run, qa: { branch: "v5.2-dev", parts: ["testSuite"] } })).toBe("Tests the Platform test suite at v5.2-dev.");
    const answer: QaAnswer = {
      summary: "",
      network: { kind: "local", nodes: 3, platform: "", core: "", commits: [{ repo: "dashpay/platform", sha: "abc1234def56" }] },
      parts: ["swiftPlan"],
      checks: [],
      counts: { passed: 3, failed: 1, blocked: 0, notRun: 2, total: 6 },
      uncovered: [],
      networkProblems: [],
    };
    expect(qaRunLine(run, answer, NOW)).toBe(
      "3 of 6 passed (1 failed, 2 not run), on a local network of 3 nodes, 18 hours ago, at platform abc1234, on Sam's Mac Studio",
    );
    expect(qaRunLine(run, { ...answer, network: { ...answer.network, nodes: 0 } }, NOW)).toMatch(/^3 of 6 passed \(1 failed, 2 not run\), with no network up, /);
    expect(qaScopeWords({ kind: "category", category: "pqai" }, "PQAI")).toBe("the category PQAI");
    expect(qaWhat({ kind: "everything" }, "Everything", "sam")).toMatch(/^QA of every open epic: a computer of sam's with “Run QA on this computer” on/);
    // The confirmation of a run of one area says which.
    expect(qaWhat({ kind: "everything", area: "mobile" }, "Everything in Mobile", "sam")).toMatch(/^QA of every open epic in the Mobile area: /);
    expect(testEverythingTitle("core")).toBe("Test everything in Core on a local network");
    expect(testEverythingTitle(null)).toBe("Test everything on a local network");
  });

  it("should say what QA has shown of a category's epics together, as core counted them", () => {
    const rollup = {
      epics: 15,
      tested: 9,
      notCovered: 3,
      noNetwork: 0,
      neverRun: 3,
      counts: { passed: 41, failed: 2, blocked: 1, notRun: 0, total: 44 },
      lastEndedAt: "2026-12-20T12:00:00Z",
    };
    expect(partQaText(rollup, NOW)).toBe("9 of 15 epics covered, 41 of 44 checks passed (2 failed, 1 blocked), last run 2 days ago");
    expect(partQaText({ ...rollup, tested: 0, notCovered: 0, neverRun: 15, counts: { passed: 0, failed: 0, blocked: 0, notRun: 0, total: 0 }, lastEndedAt: null }, NOW)).toBe(
      "never run",
    );
    expect(
      partQaText({ ...rollup, epics: 2, tested: 0, notCovered: 0, noNetwork: 1, neverRun: 1, counts: { passed: 0, failed: 0, blocked: 0, notRun: 0, total: 0 } }, NOW),
    ).toBe("0 of 2 epics covered, no network came up for 1 epic, last run 2 days ago");
    expect(partQaText({ ...rollup, epics: 0 }, NOW)).toBeNull();
  });
});
