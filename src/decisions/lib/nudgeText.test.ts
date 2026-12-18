import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import coreNudge from "../../../crates/decisions-core/src/nudge/mod.rs?raw";
import type { NudgeRecord } from "../types";
import { NUDGE_KIND_LABEL, NUDGE_STATE_LABEL, hourText, nudgeAboutText, quietText, slackMemberProblem } from "./nudgeText";

/** The body of one function of an `impl` block in core, from its `fn` line to the next `fn` or the end of the block. */
function coreFunction(source: string, type: string, fn: string): string {
  const block = source.slice(source.indexOf(`impl ${type} {`));
  const body = block.slice(block.indexOf(`pub fn ${fn}(`));
  const end = body.search(/\n    pub fn |\n}\n/);
  return end < 0 ? body : body.slice(0, end);
}

/** The arms of a `label` function in core: `Type::Variant => "words"`, by the variant in camelCase. */
function coreLabels(source: string, type: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of coreFunction(source, type, "label").matchAll(new RegExp(`${type}::(\\w+) => "([^"]*)"`, "g"))) {
    found[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
  }
  return found;
}

describe("core's words", () => {
  it("should say why a nudge was sent exactly as NudgeKind::label does", () => {
    expect(coreLabels(coreNudge, "NudgeKind")).toEqual(NUDGE_KIND_LABEL);
  });

  it("should say where a nudge stands exactly as NudgeState::label does", () => {
    expect(coreLabels(coreNudge, "NudgeState")).toEqual(NUDGE_STATE_LABEL);
  });

  it("should describe quiet hours as QuietHours::describe does", () => {
    expect(quietText({ from: 19, to: 9, weekends: true })).toBe("19:00 to 09:00, and at weekends");
    expect(quietText({ from: 0, to: 0, weekends: false })).toBe("none at night");
    expect(hourText(7)).toBe("07:00");
  });
});

describe("the member ID", () => {
  it("should take what core's SlackUserId takes and say so in one sentence otherwise", () => {
    for (const good of ["U012AB3CD", "W0123ABCDEF", "U07", " U012AB3CD ", ""]) {
      expect(slackMemberProblem(good), good).toBeNull();
    }
    for (const bad of ["U", "U0", "u012ab3cd", "@sam", "sam", "C012AB3CD", "U012 AB3CD", "U0123456789ABCDEFGHIJKLMN"]) {
      expect(slackMemberProblem(bad), bad).toMatch(/^That is not a Slack member ID\./);
    }
  });
});

describe("what a nudge was about", () => {
  const base: NudgeRecord = {
    key: "k",
    to: "bruno",
    kind: "arrived",
    about: null,
    state: "sent",
    covers: [],
    claimedAt: "2026-12-17T13:00:00Z",
    finishedAt: null,
    attempts: 1,
    reason: null,
  };
  it("should name the record, or say nudges were turned on", () => {
    expect(nudgeAboutText({ ...base, about: { kind: "expectation", expectation: "E-7" } })).toBe("E-7");
    expect(nudgeAboutText({ ...base, about: { kind: "question", question: "Q-3" } })).toBe("Q-3");
    expect(nudgeAboutText({ ...base, kind: "welcome" })).toBe("Nudges turned on");
  });
});
