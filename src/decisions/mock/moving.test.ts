import { describe, expect, it } from "vitest";
import CORE from "../../../crates/decisions-core/src/moving.rs?raw";
import { createMockDecisionsApi } from "./mockApi";
import { moveWarnings, SIGNS } from "./moving";

describe("what to look at before a move", () => {
  it("should look for the same wording as core", () => {
    const list = /const SIGNS: &\[&str\] = &\[([^\]]+)\];/.exec(CORE)![1];
    expect([...list.matchAll(/"([^"]+)"/g)].map((m) => m[1])).toEqual(SIGNS);
  });

  it("should say what stays, what its text names and what may not be public", async () => {
    const { decision } = await createMockDecisionsApi({ latencyMs: 0 }).read("L-3");
    const held = {
      ...decision,
      question: "Should the zero-day wait for S-13?",
      whyItMatters: "It follows L-6, not XL-7. The audits, and the audit's authors, say so.",
      linkedDecisions: ["L-6", "S-13", "D-2"],
    };
    const team = moveWarnings(held, "team");
    expect(team.staysBehind).toEqual(["That its answer must agree with L-6's.", "That its answer must agree with S-13's."]);
    expect(team.mentions).toEqual([
      { place: "the question", decision: "S-13" },
      { place: "why it matters", decision: "L-6" },
    ]);
    expect(team.securitySigns).toEqual([
      { place: "the question", words: "zero day" },
      { place: "why it matters", words: "audits" },
    ]);
    // A restricted one may name restricted ones.
    const restricted = moveWarnings(held, "restricted");
    expect(restricted.staysBehind).toEqual(["That its answer must agree with L-6's."]);
    expect(restricted.mentions).toEqual([{ place: "why it matters", decision: "L-6" }]);
  });
});
