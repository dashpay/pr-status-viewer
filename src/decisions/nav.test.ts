import { describe, expect, it } from "vitest";
import { EXPECTATIONS, hashToScreen, isPage, listOf, MEETINGS, NEEDS_ME, QUESTIONS, ROADMAP, sameScreen, screenTitle, screenToHash } from "./nav";

describe("the web page's hash", () => {
  it("should name each screen and read it back", () => {
    expect(screenToHash(NEEDS_ME)).toBe("#/needs-me");
    expect(screenToHash({ kind: "log" })).toBe("#/log");
    expect(screenToHash({ kind: "inbox" })).toBe("#/inbox");
    expect(screenToHash({ kind: "decision", id: "D-12", back: NEEDS_ME })).toBe("#/d/D-12");
    for (const hash of ["#/needs-me", "#/expectations", "#/questions", "#/roadmap", "#/meetings", "#/log", "#/inbox", "#/goals", "#/local"]) expect(screenToHash(hashToScreen(hash))).toBe(hash);
  });

  it("should name the Meetings list and one meeting, and read them back", () => {
    expect(screenToHash(MEETINGS)).toBe("#/meetings");
    expect(hashToScreen("#/meetings")).toEqual({ kind: "meetings" });
    expect(screenToHash({ kind: "meeting", id: "M-4", back: MEETINGS })).toBe("#/m/M-4");
    expect(hashToScreen("#/m/M-4", MEETINGS)).toEqual({ kind: "meeting", id: "M-4", back: { kind: "meetings" } });
    // Without a list to go back to, it is Needs me.
    expect(hashToScreen("#/m/M-4")).toEqual({ kind: "meeting", id: "M-4", back: { kind: "needsMe" } });
    expect(hashToScreen("#/m/")).toEqual(NEEDS_ME);
    expect(hashToScreen("#/m/M-4/drafts")).toEqual(NEEDS_ME);
  });

  it("should name the Roadmap and one epic, and read them back", () => {
    expect(screenToHash(ROADMAP)).toBe("#/roadmap");
    expect(hashToScreen("#/roadmap")).toEqual({ kind: "roadmap" });
    expect(screenToHash({ kind: "epic", id: "R-3", back: ROADMAP })).toBe("#/r/R-3");
    expect(hashToScreen("#/r/R-3", ROADMAP)).toEqual({ kind: "epic", id: "R-3", back: { kind: "roadmap" } });
    // Without a list to go back to, it is Needs me.
    expect(hashToScreen("#/r/R-3")).toEqual({ kind: "epic", id: "R-3", back: { kind: "needsMe" } });
    expect(hashToScreen("#/r/")).toEqual(NEEDS_ME);
    expect(hashToScreen("#/r/R-3/more")).toEqual(NEEDS_ME);
  });

  it("should name the Questions list and one question, and read them back", () => {
    expect(screenToHash(QUESTIONS)).toBe("#/questions");
    expect(hashToScreen("#/questions")).toEqual({ kind: "questions" });
    expect(screenToHash({ kind: "question", id: "Q-3", back: QUESTIONS })).toBe("#/q/Q-3");
    expect(hashToScreen("#/q/Q-3", QUESTIONS)).toEqual({ kind: "question", id: "Q-3", back: { kind: "questions" } });
    // Without a list to go back to, it is Needs me.
    expect(hashToScreen("#/q/Q-3")).toEqual({ kind: "question", id: "Q-3", back: { kind: "needsMe" } });
    expect(hashToScreen("#/q/")).toEqual(NEEDS_ME);
    expect(hashToScreen("#/q/Q-3/more")).toEqual(NEEDS_ME);
  });

  it("should name the Expectations list and one expectation, and read them back", () => {
    expect(screenToHash(EXPECTATIONS)).toBe("#/expectations");
    expect(hashToScreen("#/expectations")).toEqual({ kind: "expectations" });
    expect(screenToHash({ kind: "expectation", id: "E-7", back: EXPECTATIONS })).toBe("#/e/E-7");
    expect(hashToScreen("#/e/E-7", EXPECTATIONS)).toEqual({ kind: "expectation", id: "E-7", back: { kind: "expectations" } });
    // Without a list to go back to, it is Needs me.
    expect(hashToScreen("#/e/E-7")).toEqual({ kind: "expectation", id: "E-7", back: { kind: "needsMe" } });
    expect(hashToScreen("#/e/")).toEqual(NEEDS_ME);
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
    expect(screenTitle(EXPECTATIONS)).toBe("Expectations");
    expect(screenTitle({ kind: "expectation", id: "E-7", back: EXPECTATIONS })).toBe("Expectation E-7");
    expect(listOf({ kind: "expectation", id: "E-7", back: EXPECTATIONS })).toEqual({ kind: "expectations" });
    expect(sameScreen({ kind: "expectation", id: "E-7", back: NEEDS_ME }, { kind: "expectation", id: "E-7", back: EXPECTATIONS })).toBe(true);
    expect(sameScreen({ kind: "expectation", id: "E-7", back: NEEDS_ME }, { kind: "expectation", id: "E-8", back: NEEDS_ME })).toBe(false);
    // An expectation and a decision are never the same screen.
    expect(sameScreen({ kind: "expectation", id: "E-1", back: NEEDS_ME }, { kind: "decision", id: "E-1", back: NEEDS_ME })).toBe(false);
    expect(screenTitle(QUESTIONS)).toBe("Questions");
    expect(screenTitle({ kind: "question", id: "Q-3", back: QUESTIONS })).toBe("Question Q-3");
    expect(listOf({ kind: "question", id: "Q-3", back: QUESTIONS })).toEqual({ kind: "questions" });
    expect(sameScreen({ kind: "question", id: "Q-3", back: NEEDS_ME }, { kind: "question", id: "Q-3", back: QUESTIONS })).toBe(true);
    expect(sameScreen({ kind: "question", id: "Q-3", back: NEEDS_ME }, { kind: "question", id: "Q-4", back: NEEDS_ME })).toBe(false);
    // A question is never the same screen as an expectation or a decision with the same text for an id.
    expect(sameScreen({ kind: "question", id: "Q-1", back: NEEDS_ME }, { kind: "expectation", id: "Q-1", back: NEEDS_ME })).toBe(false);
    expect(isPage({ kind: "question", id: "Q-1", back: NEEDS_ME })).toBe(true);
    expect(isPage(QUESTIONS)).toBe(false);
    expect(screenTitle(ROADMAP)).toBe("Roadmap");
    expect(screenTitle({ kind: "epic", id: "R-3", back: ROADMAP })).toBe("Epic R-3");
    expect(listOf({ kind: "epic", id: "R-3", back: ROADMAP })).toEqual({ kind: "roadmap" });
    expect(sameScreen({ kind: "epic", id: "R-3", back: NEEDS_ME }, { kind: "epic", id: "R-3", back: ROADMAP })).toBe(true);
    expect(sameScreen({ kind: "epic", id: "R-3", back: NEEDS_ME }, { kind: "epic", id: "R-4", back: NEEDS_ME })).toBe(false);
    // An epic is never the same screen as an expectation with the same text for an id.
    expect(sameScreen({ kind: "epic", id: "E-1", back: NEEDS_ME }, { kind: "expectation", id: "E-1", back: NEEDS_ME })).toBe(false);
    expect(isPage({ kind: "epic", id: "R-1", back: NEEDS_ME })).toBe(true);
    expect(isPage(ROADMAP)).toBe(false);
    expect(screenTitle(MEETINGS)).toBe("Meetings");
    expect(screenTitle({ kind: "meeting", id: "M-4", back: MEETINGS })).toBe("Meeting M-4");
    expect(listOf({ kind: "meeting", id: "M-4", back: MEETINGS })).toEqual({ kind: "meetings" });
    expect(sameScreen({ kind: "meeting", id: "M-4", back: NEEDS_ME }, { kind: "meeting", id: "M-4", back: MEETINGS })).toBe(true);
    expect(sameScreen({ kind: "meeting", id: "M-4", back: NEEDS_ME }, { kind: "meeting", id: "M-5", back: NEEDS_ME })).toBe(false);
    // A meeting is never the same screen as a decision with the same text for an id.
    expect(sameScreen({ kind: "meeting", id: "M-1", back: NEEDS_ME }, { kind: "decision", id: "M-1", back: NEEDS_ME })).toBe(false);
    expect(isPage({ kind: "meeting", id: "M-1", back: NEEDS_ME })).toBe(true);
    expect(isPage(MEETINGS)).toBe(false);
    expect(sameScreen(null, NEEDS_ME)).toBe(false);
    expect(sameScreen(null, null)).toBe(true);
  });
});
