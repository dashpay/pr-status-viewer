import { describe, expect, it } from "vitest";
import { hashToScreen, listOf, NEEDS_ME, sameScreen, screenTitle, screenToHash } from "./nav";

describe("the web page's hash", () => {
  it("should name each screen and read it back", () => {
    expect(screenToHash(NEEDS_ME)).toBe("#/needs-me");
    expect(screenToHash({ kind: "log" })).toBe("#/log");
    expect(screenToHash({ kind: "inbox" })).toBe("#/inbox");
    expect(screenToHash({ kind: "decision", id: "D-12", back: NEEDS_ME })).toBe("#/d/D-12");
    for (const hash of ["#/needs-me", "#/log", "#/inbox", "#/goals"]) expect(screenToHash(hashToScreen(hash))).toBe(hash);
  });

  it("should open a decision with the list to go back to", () => {
    expect(hashToScreen("#/d/L-3", { kind: "log" })).toEqual({ kind: "decision", id: "L-3", back: { kind: "log" } });
  });

  it("should read anything else as Needs me", () => {
    expect(hashToScreen("")).toEqual(NEEDS_ME);
    expect(hashToScreen("#/nowhere")).toEqual(NEEDS_ME);
  });
});

describe("screens", () => {
  it("should title and compare them", () => {
    expect(screenTitle({ kind: "log" })).toBe("Team log");
    expect(screenTitle({ kind: "decision", id: "D-1", back: NEEDS_ME })).toBe("Decision D-1");
    expect(listOf({ kind: "decision", id: "D-1", back: { kind: "inbox" } })).toEqual({ kind: "inbox" });
    expect(sameScreen({ kind: "decision", id: "D-1", back: NEEDS_ME }, { kind: "decision", id: "D-1", back: { kind: "log" } })).toBe(true);
    expect(sameScreen(null, NEEDS_ME)).toBe(false);
    expect(sameScreen(null, null)).toBe(true);
  });
});
