// The mock's copy of core's grading table (`needed_grading`) and of the
// letter (`Scores::letter`), both in `crates/decisions-core/src/grading.rs`,
// and of the order of "Needs me" (`compare_ranked` in `importance.rs`).
// Change the two together: the cases below are core's own.

import { describe, expect, it } from "vitest";
import type { DecisionView, GradingDepth, Level } from "../types";
import { createMockDecisionsApi } from "./mockApi";
import { compareViews, freesMost, letterFor, neededGrading } from "./engine";

const LEVELS: Level[] = ["low", "medium", "high", "critical"];

describe("neededGrading", () => {
  it("should send a trivial or simple decision to the standard model whatever its level", () => {
    for (const level of LEVELS) {
      for (const cannotBeUndone of [false, true]) {
        expect(neededGrading(cannotBeUndone, level, "trivial")).toEqual({ grader: "standard", effort: "medium" });
        expect(neededGrading(cannotBeUndone, level, "simple")).toEqual({ grader: "standard", effort: "high" });
      }
    }
  });

  it("should follow the level of a decision that needs full thought", () => {
    const table: [Level, boolean, ReturnType<typeof neededGrading>][] = [
      ["low", false, { grader: "standard", effort: "xhigh" }],
      ["low", true, { grader: "standard", effort: "xhigh" }],
      ["medium", false, { grader: "standard", effort: "xhigh" }],
      ["medium", true, { grader: "standard", effort: "xhigh" }],
      ["high", false, { grader: "top", effort: "high" }],
      ["high", true, { grader: "top", effort: "xhigh" }],
      ["critical", false, { grader: "top", effort: "xhigh" }],
      ["critical", true, { grader: "top", effort: "xhigh" }],
    ];
    for (const [level, cannotBeUndone, expected] of table) {
      expect(neededGrading(cannotBeUndone, level, "full"), `${level}, ${cannotBeUndone}`).toEqual(expected);
    }
  });
});

describe("the mock's grading job", () => {
  const regrade = async (id: string, depth?: GradingDepth) => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    if (depth) {
      const { decision } = await api.read(id);
      await api.update(id, { expectedVersion: decision.version, changes: [{ field: "gradingDepth", value: depth }] });
    }
    const { decision, job } = await api.requestRegrade(id, { reason: null });
    return { level: decision.level, depth: decision.decision.gradingDepth, grader: job.grader, effort: job.effort };
  };

  it("should follow the table from the level the view shows and the depth the decision holds", async () => {
    // High, and it can be undone.
    expect(await regrade("D-12")).toEqual({ level: "high", depth: "full", grader: "top", effort: "high" });
    // The same decision once a person says it is simple, then trivial, to grade.
    expect(await regrade("D-12", "simple")).toEqual({ level: "high", depth: "simple", grader: "standard", effort: "high" });
    expect(await regrade("D-12", "trivial")).toEqual({ level: "high", depth: "trivial", grader: "standard", effort: "medium" });
    // Critical, and it cannot be undone.
    expect(await regrade("D-15")).toEqual({ level: "critical", depth: "full", grader: "top", effort: "xhigh" });
    // Filed as simple to grade.
    expect(await regrade("D-23")).toEqual({ level: "low", depth: "simple", grader: "standard", effort: "high" });
    // Low again once it needs full thought: the standard model, at xhigh.
    expect(await regrade("D-23", "full")).toEqual({ level: "low", depth: "full", grader: "standard", effort: "xhigh" });
  });
});

describe("letterFor", () => {
  const seven = ([fit, longTerm, safety, undo, effort, speed, rules]: number[]) => ({ fit, longTerm, safety, undo, effort, speed, rules });
  const six = ([fit, safety, undo, effort, speed, rules]: number[]) => ({ fit, safety, undo, effort, speed, rules });

  it("should take the mean of the seven scores, each counted by its weight", () => {
    // fit, long term, safety, undo, effort, speed, rules
    const cases: [number[], string][] = [
      [[10, 10, 10, 10, 10, 10, 10], "A"],
      [[9, 9, 9, 7, 6, 6, 9], "A"],
      [[9, 9, 9, 6, 6, 6, 9], "B"],
      [[7, 7, 7, 7, 7, 7, 7], "B"],
      [[7, 7, 7, 7, 7, 6, 7], "C"],
      [[6, 6, 6, 3, 3, 4, 6], "C"],
      [[6, 6, 6, 3, 3, 3, 6], "D"],
      [[4, 4, 4, 4, 4, 4, 4], "D"],
      [[4, 4, 4, 4, 4, 3, 4], "F"],
      [[0, 0, 0, 0, 0, 0, 0], "F"],
    ];
    for (const [values, letter] of cases) expect(letterFor(seven(values)), String(values)).toBe(letter);
  });

  it("should hardly count what is quick, cheap and easy to undo", () => {
    expect(letterFor(seven([3, 2, 6, 10, 10, 10, 6]))).toBe("D");
    expect(letterFor(seven([10, 10, 9, 0, 0, 0, 9]))).toBe("B");
  });

  it("should cap the letter of a risky option", () => {
    expect(letterFor(seven([10, 10, 6, 10, 10, 10, 10]))).toBe("A");
    expect(letterFor(seven([10, 10, 5, 10, 10, 10, 10]))).toBe("C");
    expect(letterFor(seven([10, 10, 3, 10, 10, 10, 10]))).toBe("D");
    expect(letterFor(seven([10, 10, 10, 10, 10, 10, 5]))).toBe("C");
    expect(letterFor(seven([10, 10, 10, 10, 10, 10, 3]))).toBe("D");
    expect(letterFor(seven([10, 3, 10, 10, 10, 10, 10]))).toBe("B");
    expect(letterFor(seven([0, 0, 5, 0, 0, 0, 5]))).toBe("F");
  });

  it("should keep the letters of a grading from before the long term value", () => {
    // fit, safety, undo, effort, speed, rules: the plain mean, as it was.
    const cases: [number[], string][] = [
      [[9, 9, 9, 8, 8, 8], "A"],
      [[9, 9, 8, 8, 8, 8], "B"],
      [[7, 7, 7, 7, 7, 6], "C"],
      [[4, 6, 6, 5, 5, 6], "D"],
      [[4, 4, 4, 4, 4, 3], "F"],
      [[3, 6, 10, 10, 10, 6], "B"],
      [[10, 9, 0, 0, 0, 9], "D"],
      [[10, 5, 10, 10, 10, 10], "C"],
    ];
    for (const [values, letter] of cases) expect(letterFor(six(values)), String(values)).toBe(letter);
  });
});

describe("compareViews", () => {
  const view = (id: string, level: Level, pullRequests = 0, dueAt: string | null = null, createdAt = "2026-12-01T00:00:00Z") =>
    ({
      decision: { id, dueAt, createdAt },
      level,
      frees: { pullRequests, threads: 0, questionCards: 0, workToStart: 0, issues: 0, epics: 0, decisions: 0 },
    }) as unknown as DecisionView;
  const sorted = (views: DecisionView[], by = compareViews) => [...views].sort(by).map((v) => v.decision.id);

  it("should order by level, then by number, whatever each frees, its date or its age", () => {
    const views = [
      view("D-4", "high", 3, null, "2026-01-01T00:00:00Z"),
      view("D-1", "low"),
      view("D-5", "critical", 5),
      view("D-3", "high", 2, "2027-01-20T00:00:00Z"),
      view("D-2", "high", 2),
      view("D-10", "high", 9),
    ];
    expect(sorted(views)).toEqual(["D-5", "D-2", "D-3", "D-4", "D-10", "D-1"]);
  });

  it("should put team decisions first, then restricted ones, then local ones", () => {
    const views = [view("L-2", "low"), view("D-7", "low"), view("L-1", "critical", 5), view("S-4", "critical", 5), view("D-9", "high", 2)];
    expect(sorted(views)).toEqual(["D-9", "D-7", "S-4", "L-1", "L-2"]);
  });

  it("should still put what frees the most first in the order that asks for it", () => {
    const views = [view("D-1", "critical"), view("L-3", "high", 3), view("D-2", "high", 2), view("D-3", "low")];
    expect(sorted(views, freesMost)).toEqual(["L-3", "D-2", "D-1", "D-3"]);
  });
});
