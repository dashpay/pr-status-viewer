import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import coreSlip from "../../../crates/decisions-core/src/roadmap/slip.rs?raw";
import type { SlipDecision, SlipEvent, SlipExpectation, SlipWait } from "../types";
import {
  SLIP_LEVEL_LABEL,
  SLIP_LEVEL_SENTENCE,
  causeFacts,
  chainText,
  decisionWhyText,
  eventNote,
  eventSubject,
  eventText,
  slipSummary,
  waitText,
} from "./slipText";

/** Core's `SlipLevel::<fn>` arms, keyed by the variant in camelCase. */
function coreWords(fn: "label" | "sentence"): Record<string, string> {
  const body = coreSlip.slice(coreSlip.indexOf(`pub fn ${fn}(self)`));
  const arms = body.slice(0, body.indexOf("\n    }\n"));
  const words: Record<string, string> = {};
  for (const m of arms.matchAll(/SlipLevel::(\w+) => "([^"]*)"/g)) words[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
  return words;
}

const expectation = (id: string, by: string, of: string, extra: Partial<SlipExpectation> = {}): SlipExpectation => ({
  id,
  what: "The signer is merged.",
  expectedBy: by,
  expectedOf: { kind: "person", login: of },
  parent: null,
  tied: false,
  due: "2027-01-04",
  firstDue: "2027-01-04",
  standing: "metLate",
  daysLate: 5,
  troubles: ["metLate"],
  ...extra,
});

const lookup = new Map(
  [
    expectation("E-1", "sam", "bruno"),
    expectation("E-2", "bruno", "berenice", { due: "2027-01-12", firstDue: "2027-01-06", daysLate: 8 }),
    { ...expectation("E-3", "berenice", "petra"), expectedOf: { kind: "team" as const, team: "mobile", answers: "petra" } },
  ].map((e) => [e.id, e]),
);

const decision = (extra: Partial<SlipDecision> = {}): SlipDecision => ({
  id: "D-15",
  question: "Which key format should identities use?",
  decider: "sam",
  open: false,
  inTheWay: false,
  namedBy: ["E-1"],
  neededBy: "2027-01-05T12:00:00Z",
  decidedAt: "2027-01-12T12:00:00Z",
  daysLate: 7,
  ...extra,
});

describe("core's words", () => {
  it("should name each level exactly as SlipLevel::label and SlipLevel::sentence do", () => {
    expect(coreWords("label")).toEqual(SLIP_LEVEL_LABEL);
    expect(coreWords("sentence")).toEqual(SLIP_LEVEL_SENTENCE);
    expect(Object.keys(SLIP_LEVEL_LABEL)).toEqual(["late", "atRisk", "metLate", "onTrack", "noDates"]);
  });
});

describe("a cause", () => {
  it("should say who waited on whom along the chain, with the viewer as you", () => {
    expect(chainText(["E-1", "E-2", "E-3"], lookup, null)).toBe("sam waited on bruno, who waited on berenice, who waited on the mobile team (petra).");
    expect(chainText(["E-1", "E-2"], lookup, "sam")).toBe("You waited on bruno, who waited on berenice.");
    expect(chainText(["E-1"], lookup, "bruno")).toBe("sam waited on you.");
    expect(chainText(["E-9"], lookup, null)).toBeNull();
  });

  it("should say its dates and how late, and why a decision held it up", () => {
    const decisions = new Map([["D-15", decision()]]);
    expect(causeFacts({ kind: "expectation", expectation: "E-2", at: "2027-01-13T00:00:00Z", chain: ["E-1", "E-2"] }, lookup, decisions)).toEqual([
      expect.stringMatching(/^Due /),
      expect.stringMatching(/^first asked for /),
      "8 days late",
    ]);
    expect(causeFacts({ kind: "decision", decision: "D-15", at: "2027-01-06T00:00:00Z" }, lookup, decisions)).toEqual([
      expect.stringMatching(/^Needed by /),
      expect.stringMatching(/^decided /),
      "7 days late",
    ]);
    expect(decisionWhyText(decision())).toBe("Named as a cause on E-1. Decided 7 days after it was needed.");
    expect(decisionWhyText(decision({ namedBy: [], decidedAt: null, open: true, inTheWay: true, daysLate: 1 }))).toBe(
      "Open 1 day past the day it was needed by. Still in its way.",
    );
  });

  it("should sum the causes up in one sentence", () => {
    expect(slipSummary([])).toBeNull();
    expect(slipSummary([{ kind: "expectation", expectation: "E-3", at: "2027-01-05T00:00:00Z", chain: ["E-3"] }])).toMatch(/^It slipped first at E-3, on .+\.$/);
    expect(
      slipSummary([
        { kind: "expectation", expectation: "E-3", at: "2027-01-05T00:00:00Z", chain: ["E-3"] },
        { kind: "decision", decision: "D-15", at: "2027-01-06T00:00:00Z" },
      ]),
    ).toMatch(/, and one more thing held it up\.$/);
  });
});

describe("a wait", () => {
  const wait = (extra: Partial<SlipWait>): SlipWait => ({
    about: { kind: "expectation", expectation: "E-4" },
    what: "The iOS wallet registers post-quantum identities.",
    on: "ana",
    by: "bruno",
    since: "2027-01-08T12:00:00Z",
    overdue: true,
    ...extra,
  });

  it("should say who waits on whose answer", () => {
    expect(waitText(wait({}), null)).toBe("bruno waits on ana's answer");
    expect(waitText(wait({}), "ana")).toBe("bruno waits on your answer");
    expect(waitText(wait({}), "bruno")).toBe("You wait on ana's answer");
    expect(waitText(wait({ about: { kind: "decision", decision: "D-20" }, by: null, on: "sam" }), null)).toBe("Waits on sam to decide");
    expect(waitText(wait({ about: { kind: "decision", decision: "D-20" }, by: null, on: "sam" }), "sam")).toBe("Waits on you to decide");
  });
});

describe("an event", () => {
  const moved: SlipEvent = {
    kind: "dateMoved",
    expectation: "E-2",
    at: "2026-12-19T12:00:00Z",
    by: "bruno",
    offeredBy: "berenice",
    from: "2027-01-06",
    to: "2027-01-12",
    days: 6,
    agreed: true,
    reason: "The signer needs the new curve first.",
  };

  it("should say by how much a date moved and who moved it", () => {
    expect(eventText(moved, null)).toMatch(/^Date moved from .+ to .+, 6 days later, after it was agreed\. berenice offered it and bruno accepted\.$/);
    expect(eventText({ ...moved, offeredBy: null, agreed: false, days: -2 }, "bruno")).toMatch(/, 2 days earlier, before it was agreed\. You asked again\.$/);
    expect(eventNote(moved)).toBe("The signer needs the new curve first.");
    expect(eventSubject(moved)).toBe("E-2");
  });

  it("should say every other kind in plain words", () => {
    const at = "2027-01-09T12:00:00Z";
    expect(eventText({ kind: "datePassed", expectation: "E-3", at, due: "2027-01-04", agreed: true }, null)).toMatch(/passed before it was met\.$/);
    expect(eventText({ kind: "datePassed", expectation: "E-3", at, due: "2027-01-04", agreed: false }, null)).toMatch(/passed before it was agreed\.$/);
    expect(eventText({ kind: "declined", expectation: "E-3", at, by: "petra", reason: "No." }, null)).toBe("petra declined it.");
    expect(eventText({ kind: "delivered", expectation: "E-3", at, by: "petra", daysLate: 5 }, null)).toBe("petra reported it done, 5 days late.");
    expect(eventText({ kind: "delivered", expectation: "E-3", at, by: "petra", daysLate: null }, "petra")).toBe("You reported it done.");
    expect(eventText({ kind: "notYet", expectation: "E-3", at, by: "berenice", reason: "Tests." }, null)).toBe("berenice said it is not done yet.");
    expect(eventText({ kind: "met", expectation: "E-3", at, by: "berenice", on: "2027-01-09", daysLate: 1 }, null)).toBe("berenice confirmed it was met, 1 day late.");
    expect(eventText({ kind: "met", expectation: "E-3", at, by: "berenice", on: "2027-01-03", daysLate: null }, null)).toBe("berenice confirmed it was met in time.");
    expect(eventText({ kind: "notMet", expectation: "E-1", at, by: "sam", note: null }, null)).toBe("sam closed it as not met.");
    const explained: SlipEvent = { kind: "explained", expectation: "E-1", at, by: "bruno", note: "We waited.", because: { kind: "decision", decision: "D-15" } };
    expect(eventText(explained, null)).toBe("bruno said why, naming D-15 as the cause.");
    expect(eventNote(explained)).toBe("We waited.");
    expect(eventText({ ...explained, because: null }, null)).toBe("bruno said why.");
    const late: SlipEvent = { kind: "decisionLate", decision: "D-15", at: "2027-01-06T00:00:00Z", neededBy: "2027-01-05T12:00:00Z" };
    expect(eventText(late, null)).toMatch(/^It was needed by .+ and had no answer\.$/);
    expect(eventSubject(late)).toBe("D-15");
    expect(eventText({ kind: "decided", decision: "D-15", at, by: "sam", daysLate: 7 }, null)).toBe("sam decided it, 7 days after it was needed.");
    expect(eventText({ kind: "decided", decision: "D-15", at, by: "sam", daysLate: null }, "sam")).toBe("You decided it.");
  });
});
