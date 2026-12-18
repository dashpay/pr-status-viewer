import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import coreMod from "../../../crates/decisions-core/src/meeting/mod.rs?raw";
import coreLimits from "../../../crates/decisions-core/src/limits.rs?raw";
import {
  DRAFT_KIND_LABEL,
  MAX_MEETING_TEXT_CHARS,
  MEETING_DRAFT_STATE_LABEL,
  MEETING_SOURCE_LABEL,
  charCount,
  charCountText,
  confirmLabel,
  expiresText,
  filedAsText,
  meetingCodeFrom,
  settledText,
  waitingText,
  whoText,
} from "./meetingText";

/** The arms of a `label` function in core: `Type::Variant => "words"`, by the variant in camelCase. */
function coreLabels(source: string, type: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of source.matchAll(new RegExp(`${type}::(\\w+)(?: \\{ \\.\\. \\})? => "([^"]*)"`, "g"))) {
    found[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
  }
  return found;
}

/** Core's labels, before `article`, whose arms name the kinds with "a" and "an". */
const labels = coreMod.slice(0, coreMod.indexOf("fn article"));

describe("core's words", () => {
  it("should name each source exactly as MeetingSource::label does", () => {
    expect(coreLabels(labels, "MeetingSource")).toEqual(MEETING_SOURCE_LABEL);
    expect(Object.keys(MEETING_SOURCE_LABEL)).toEqual(["pasted", "transcript", "notes", "transcriptAndNotes"]);
  });

  it("should name each kind exactly as DraftKind::label does", () => {
    expect(coreLabels(labels, "DraftKind")).toEqual(DRAFT_KIND_LABEL);
  });

  it("should name each state exactly as MeetingDraftState::label does", () => {
    expect(coreLabels(labels, "MeetingDraftState")).toEqual(MEETING_DRAFT_STATE_LABEL);
    expect(Object.keys(MEETING_DRAFT_STATE_LABEL)).toEqual(["new", "confirmed", "discarded", "expired"]);
  });

  it("should hold the text to core's limit", () => {
    expect(coreLimits).toContain(`pub const MAX_MEETING_TEXT_CHARS: usize = ${MAX_MEETING_TEXT_CHARS.toLocaleString("en-US").replace(/,/g, "_")};`);
  });
});

describe("words for a meeting", () => {
  const now = Date.UTC(2026, 11, 18, 10);

  it("should say how many drafts wait", () => {
    expect(waitingText(3)).toBe("3 drafts waiting");
    expect(waitingText(1)).toBe("1 draft waiting");
    expect(waitingText(0)).toBe("Nothing waiting");
  });

  it("should say when the waiting drafts expire", () => {
    const at = (ms: number) => new Date(now + ms).toISOString();
    expect(expiresText(at(12 * 86_400_000 + 3_600_000), now)).toBe("Expire in 12 days");
    expect(expiresText(at(86_400_000), now)).toBe("Expire in 1 day");
    expect(expiresText(at(5 * 3_600_000), now)).toBe("Expire in 5 hours");
    expect(expiresText(at(60_000), now)).toBe("Expire within the hour");
    expect(expiresText(at(-1), now)).toBe("Expire now");
  });

  it("should name whom a proposal names, or the name the meeting used", () => {
    expect(whoText({ who: { kind: "person", login: "bruno" }, whoNamed: "Bruno" }, "sam")).toBe("bruno");
    expect(whoText({ who: { kind: "person", login: "Sam" }, whoNamed: "Sam" }, "sam")).toBe("you");
    expect(whoText({ who: { kind: "team", team: "mobile" }, whoNamed: "the mobile people" }, "sam")).toBe("the mobile team");
    expect(whoText({ who: null, whoNamed: " the mobile people " }, "sam")).toBe("Not matched: the mobile people");
    expect(whoText({ who: null, whoNamed: "" }, "sam")).toBe("Nobody named");
  });

  it("should say plainly that the record is filed as the viewer", () => {
    const bruno = { kind: "person", login: "bruno" } as const;
    expect(filedAsText("expectation", bruno, "sam")).toBe("You expect this of bruno.");
    expect(filedAsText("expectation", { kind: "team", team: "mobile" }, "sam")).toBe("You expect this of the mobile team.");
    expect(filedAsText("question", { kind: "person", login: "petra" }, "sam")).toBe("You ask petra.");
    expect(filedAsText("question", null, "sam")).toBe("You ask whoever you name.");
    expect(filedAsText("decision", { kind: "person", login: "sam" }, "Sam")).toBe("You file this decision for the team, and you decide it.");
    expect(filedAsText("decision", bruno, "sam")).toBe("You file this decision for the team, and bruno decides it.");
  });

  it("should ask a decision to be completed before it is confirmed", () => {
    expect(confirmLabel("decision")).toBe("Complete and confirm");
    expect(confirmLabel("expectation")).toBe("Confirm");
    expect(confirmLabel("question")).toBe("Confirm");
  });

  it("should say what a settled draft became, and nothing of what it held", () => {
    expect(settledText({ state: "confirmed", record: { kind: "expectation", id: "E-7" }, at: "2026-12-19T10:00:00Z" })).toBe("Confirmed as E-7");
    expect(settledText({ state: "discarded", at: "2026-12-19T10:00:00Z" })).toBe("Discarded");
    expect(settledText({ state: "expired", at: "2026-12-19T10:00:00Z" })).toBe("Expired");
  });

  it("should count characters as core does, and say the count against the limit", () => {
    expect(charCount("abc")).toBe(3);
    expect(charCount("a😀b")).toBe(3);
    expect(charCountText(1234)).toBe("1,234 of 200,000 characters");
  });

  it("should read a meeting code from a code or a Meet link, and nothing else", () => {
    expect(meetingCodeFrom("abc-mnop-xyz")).toBe("abc-mnop-xyz");
    expect(meetingCodeFrom(" ABC-MNOP-XYZ ")).toBe("abc-mnop-xyz");
    expect(meetingCodeFrom("https://meet.google.com/abc-mnop-xyz?authuser=0")).toBe("abc-mnop-xyz");
    expect(meetingCodeFrom("meet.google.com/abc-mnop-xyz")).toBe("abc-mnop-xyz");
    expect(meetingCodeFrom("https://example.org/abc-mnop-xyz")).toBeNull();
    expect(meetingCodeFrom("abc-mno-xyz")).toBeNull();
    expect(meetingCodeFrom("")).toBeNull();
  });
});
