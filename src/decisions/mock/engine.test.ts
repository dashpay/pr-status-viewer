// The mock's copy of core's grading table (`needed_grading` in
// `crates/decisions-core/src/grading.rs`). Change the two together.

import { describe, expect, it } from "vitest";
import type { GradingDepth, Level } from "../types";
import { createMockDecisionsApi } from "./mockApi";
import { neededGrading } from "./engine";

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
