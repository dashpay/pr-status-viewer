import { describe, expect, it } from "vitest";
// Core's own files, so the words below cannot drift from them.
import coreMod from "../../../crates/decisions-core/src/expectation/mod.rs?raw";
import coreMoves from "../../../crates/decisions-core/src/expectation/moves.rs?raw";
import coreTrace from "../../../crates/decisions-core/src/expectation/trace.rs?raw";
import type { Step } from "../types";
import {
  MOVE_KIND_LABEL,
  STANDING_LABEL,
  TROUBLE_LABEL,
  aboutText,
  aboutUrl,
  answersFor,
  betweenText,
  dayText,
  isOpenExpectation,
  lateText,
  localDay,
  partyText,
  setByAgentSource,
  setByAgentText,
  setByAgentTitle,
  stepAgent,
  stepAgentTitle,
  stepSentence,
  subCountText,
  waitsOnText,
} from "./expectationText";

/** The arms of a `label` function in core: `Type::Variant => "words"`, by the variant in camelCase. */
function coreLabels(source: string, type: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of source.matchAll(new RegExp(`${type}::(\\w+) => "([^"]*)"`, "g"))) {
    found[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
  }
  return found;
}

describe("core's words", () => {
  it("should say how an expectation stands exactly as Standing::label does", () => {
    expect(coreLabels(coreMod, "Standing")).toEqual(STANDING_LABEL);
    expect(Object.values(STANDING_LABEL)).toEqual(["Not agreed yet", "On track", "At risk", "Late", "Met", "Met late", "Not met", "Declined", "Withdrawn"]);
  });

  it("should name each move exactly as MoveKind::label does", () => {
    expect(coreLabels(coreMoves, "MoveKind")).toEqual(MOVE_KIND_LABEL);
  });

  it("should say each trouble exactly as Trouble::label does", () => {
    expect(coreLabels(coreTrace, "Trouble")).toEqual(TROUBLE_LABEL);
  });

  it("should describe a party as Party::describe does", () => {
    expect(partyText({ kind: "person", login: "berenice" })).toBe("berenice");
    expect(partyText({ kind: "team", team: "mobile", answers: "bruno" })).toBe("the mobile team (bruno)");
    expect(answersFor({ kind: "team", team: "mobile", answers: "bruno" })).toBe("bruno");
    expect(answersFor({ kind: "person", login: "berenice" })).toBe("berenice");
  });
});

describe("words for an expectation", () => {
  const between = { expectedBy: "sam", expectedOf: { kind: "team" as const, team: "mobile", answers: "bruno" } };

  it("should mark one an agent set as SetByAgent::label does, and say nothing of one a person set", () => {
    // Core's own words: `format!("Set by an agent for {expected_by}")`, then " on <computer>".
    expect(coreMod).toContain('format!("Set by an agent for {expected_by}")');
    expect(coreMod).toContain('format!(" on {computer}")');
    const agent = { computer: "decide on Sam's Mac", thread: "thr_1" };
    expect(setByAgentText({ expectedBy: "sam", setByAgent: agent })).toBe("Set by an agent for sam");
    expect(setByAgentText({ expectedBy: "sam", setByAgent: agent }, "SAM")).toBe("Set by an agent for you");
    expect(setByAgentText({ expectedBy: "sam", setByAgent: null })).toBeNull();
    expect(setByAgentText({ expectedBy: "sam" })).toBeNull();
    expect(setByAgentSource({ setByAgent: agent })).toBe("An agent, on decide on Sam's Mac, in thread thr_1");
    expect(setByAgentSource({ setByAgent: { computer: null, thread: null } })).toBe("An agent");
    expect(setByAgentSource({})).toBeNull();
    expect(setByAgentTitle({ expectedBy: "sam" }, "bruno")).toBe("An agent set this in sam's name. sam may not have seen it before it was sent.");
    expect(setByAgentTitle({ expectedBy: "sam" }, "sam")).toBe("An agent set this in your name. You may not have seen it before it was sent. You can withdraw it.");
  });

  it("should say who expects it of whom, and say you for the viewer", () => {
    expect(betweenText(between)).toBe("sam expects it of the mobile team (bruno)");
    expect(betweenText(between, "SAM")).toBe("You expect it of the mobile team (bruno)");
    expect(betweenText(between, "bruno")).toBe("sam expects it of the mobile team (you)");
    expect(betweenText({ expectedBy: "bruno", expectedOf: { kind: "person", login: "Sam" } }, "sam")).toBe("bruno expects it of you");
  });

  it("should write a day the same wherever it is read", () => {
    const expected = new Date(Date.UTC(2027, 0, 20)).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
    expect(dayText("2027-01-20")).toBe(expected);
    expect(dayText("2027-01-20")).toContain("20");
    expect(dayText("soon")).toBe("soon");
    expect(localDay(0, new Date(2026, 11, 31))).toBe("2026-12-31");
    expect(localDay(1, new Date(2026, 11, 31))).toBe("2027-01-01");
  });

  it("should say by how much it is late, whose answer it waits on and how many sub-expectations it has", () => {
    expect(lateText({ standing: "late", daysLate: 1 })).toBe("1 day late");
    expect(lateText({ standing: "late", daysLate: 4 })).toBe("4 days late");
    expect(lateText({ standing: "metLate", daysLate: 2 })).toBe("Met 2 days late");
    expect(lateText({ standing: "notMet", daysLate: 3 })).toBe("Closed 3 days after its date");
    expect(lateText({ standing: "onTrack", daysLate: null })).toBeNull();
    expect(waitsOnText({ waitsOn: "Sam" }, "sam")).toBe("Waits on you");
    expect(waitsOnText({ waitsOn: "bruno" }, "sam")).toBe("Waits on bruno");
    expect(waitsOnText({ waitsOn: null }, "sam")).toBeNull();
    expect(subCountText(1)).toBe("1 sub-expectation");
    expect(subCountText(3)).toBe("3 sub-expectations");
  });

  it("should say what it is about and where that opens", () => {
    expect(aboutText({ kind: "epic", repo: "dashpay/platform", number: 7012 })).toBe("Epic dashpay/platform#7012");
    expect(aboutText({ kind: "decision", decision: "D-5" })).toBe("Decision D-5");
    expect(aboutUrl({ kind: "epic", repo: "dashpay/platform", number: 7012 })).toBe("https://github.com/dashpay/platform/issues/7012");
    expect(aboutUrl({ kind: "issue", repo: "dashpay/platform", number: 41 })).toBe("https://github.com/dashpay/platform/issues/41");
    expect(aboutUrl({ kind: "pullRequest", repo: "dashpay/platform", number: 6101 })).toBe("https://github.com/dashpay/platform/pull/6101");
    expect(aboutUrl({ kind: "decision", decision: "D-5" })).toBeNull();
  });

  it("should tell which states are still between the two", () => {
    expect(isOpenExpectation({ state: "proposed" })).toBe(true);
    expect(isOpenExpectation({ state: "countered", due: "2027-01-20", agreed: true })).toBe(true);
    expect(isOpenExpectation({ state: "delivered" })).toBe(true);
    expect(isOpenExpectation({ state: "declined" })).toBe(false);
    expect(isOpenExpectation({ state: "met", on: "2027-01-15" })).toBe(false);
  });

  it("should say each step of the exchange as one plain sentence", () => {
    const step = (kind: Step["kind"], extra: Partial<Step> = {}): Step => ({ kind, by: "bruno", at: "2026-12-18T12:00:00Z", due: null, note: null, because: null, ...extra });
    const the20th = dayText("2027-01-20");
    expect(coreMod).toContain('format!("{by}, through an agent")');
    const agent = { computer: "decide on Bruno's Mac", thread: "thr_1" };
    const agreed = step("agreed", { due: "2027-01-20", setByAgent: agent });
    expect(stepSentence(agreed, false)).toBe(`bruno, through an agent, agreed to ${the20th}.`);
    expect(stepAgentTitle(agreed, agent)).toBe("An agent made this move in bruno's name, on decide on Bruno's Mac, in thread thr_1.");
    const old = { exchange: [step("proposed"), step("asked"), agreed], setByAgent: { computer: null, thread: null } };
    expect(stepAgent(old, 0)).toEqual(old.setByAgent);
    expect(stepAgent(old, 1)).toBeNull();
    expect(stepAgent(old, 2)).toEqual(agent);
    expect(stepSentence(step("proposed", { by: "sam", due: "2027-01-20" }), true)).toBe(`sam expected this by ${the20th}.`);
    expect(stepSentence(step("proposed", { by: "sam", due: "2027-01-20", note: "Then only the part mobile owns." }), false)).toBe(
      `sam asked again, for ${the20th}: “Then only the part mobile owns.”`,
    );
    expect(stepSentence(step("asked", { note: "Does that include the iPad layout?" }), false)).toBe("bruno asked a follow-up: “Does that include the iPad layout?”");
    expect(stepSentence(step("answered", { by: "sam", note: "No, phones only." }), false)).toBe("sam replied: “No, phones only.”");
    expect(stepSentence(step("countered", { due: "2027-01-20" }), false)).toBe(`bruno offered another date, ${the20th}.`);
    expect(stepSentence(step("accepted", { by: "sam", due: "2027-01-20" }), false)).toBe(`sam accepted the date, ${the20th}.`);
    expect(stepSentence(step("held", { by: "sam", due: "2027-01-20" }), false)).toBe(`sam kept the date, ${the20th}.`);
    expect(stepSentence(step("agreed", { due: "2027-01-20" }), false)).toBe(`bruno agreed to ${the20th}.`);
    expect(stepSentence(step("declined", { note: "Not mine." }), false)).toBe("bruno declined: “Not mine.”");
    expect(stepSentence(step("delivered"), false)).toBe("bruno reported it as done.");
    expect(stepSentence(step("notYet", { by: "sam", note: "It fails on iOS 17." }), false)).toBe("sam said it is not done yet: “It fails on iOS 17.”");
    expect(stepSentence(step("confirmed", { by: "sam" }), false)).toBe("sam confirmed it was met.");
    expect(stepSentence(step("missed", { by: "sam" }), false)).toBe("sam closed it as not met.");
    expect(stepSentence(step("withdrawn", { by: "sam" }), false)).toBe("sam withdrew it.");
    expect(stepSentence(step("explained", { note: "The key type is still open.", because: { kind: "decision", decision: "D-15" } }), false)).toBe(
      "bruno said why, naming decision D-15: “The key type is still open.”",
    );
    expect(stepSentence(step("explained", { note: "The review was late.", because: { kind: "expectation", expectation: "E-3" } }), false)).toBe(
      "bruno said why, naming sub-expectation E-3: “The review was late.”",
    );
  });
});
