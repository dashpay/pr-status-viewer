import { describe, expect, it } from "vitest";
import type { PartItem, Rollup } from "../types";
import {
  byEpic,
  completionText,
  decideFirstErrorText,
  decisionsInTheWayText,
  doneItemText,
  goalCountText,
  goalProgress,
  leftStateText,
  meterValueText,
  milestoneText,
  noGoalsText,
  shareText,
  shortDayText,
  shortItemText,
  wayButtonText,
} from "./goalText";

const rollup = (over: Partial<Rollup> = {}): Rollup => ({
  areas: [],
  epics: { done: 2, open: 3, dropped: 0 },
  items: { done: 9, open: 4, dropped: 0, unseen: 1 },
  emptyOpenEpics: 1,
  inTheWay: { decisions: [], questions: [], expectations: [] },
  ...over,
});

const item = (over: Partial<PartItem> = {}): PartItem => ({
  epic: "R-1",
  item: { kind: "pullRequest", repo: "dashpay/platform", number: 6101 },
  title: "feat(identity): hybrid signer",
  state: "done",
  at: "2026-12-17T12:00:00Z",
  ...over,
});

const NOW = Date.UTC(2026, 11, 20, 12);

describe("goalText", () => {
  it("should count the goals", () => {
    expect(goalCountText(1)).toBe("1 goal");
    expect(goalCountText(4)).toBe("4 goals");
    expect(noGoalsText(null)).toBe("The roadmap has no category yet.");
    expect(noGoalsText("mobile")).toBe("No goal has an epic in Mobile.");
  });

  it("should count the epics as the Roadmap heading does, and name the open ones with nothing in them", () => {
    const progress = goalProgress(rollup());
    expect(progress).toMatchObject({ epicsDone: 2, epics: 5, itemsDone: 9, items: 14, emptyEpics: 1 });
    expect(completionText(progress)).toBe("2 of 5 epics done · 9 of 14 items done · 1 epic with no work listed yet");
    expect(shareText(progress)).toBe("64% of items done");
    expect(meterValueText(progress)).toBe("9 of 14 items done");
  });

  it("should measure by the epics when no item is listed, and say so when there is nothing at all", () => {
    const epicsOnly = goalProgress(rollup({ items: { done: 0, open: 0, dropped: 0, unseen: 0 }, emptyOpenEpics: 0, epics: { done: 1, open: 3, dropped: 0 } }));
    expect(completionText(epicsOnly)).toBe("1 of 4 epics done");
    expect(shareText(epicsOnly)).toBe("25% of epics done");
    expect(meterValueText(epicsOnly)).toBe("1 of 4 epics done");
    const empty = goalProgress(rollup({ items: { done: 0, open: 0, dropped: 0, unseen: 0 }, emptyOpenEpics: 2, epics: { done: 0, open: 2, dropped: 0 } }));
    expect(completionText(empty)).toBe("0 of 2 epics done · 2 epics with no work listed yet");
    expect(shareText(empty)).toBe("0% of epics done");
    expect(meterValueText(empty)).toBe("0 of 2 epics done");
    const nothing = goalProgress(rollup({ items: { done: 0, open: 0, dropped: 0, unseen: 0 }, emptyOpenEpics: 0, epics: { done: 0, open: 0, dropped: 0 } }));
    expect(completionText(nothing)).toBe("No work listed yet");
  });

  it("should name what is in the way, and each item, in a few words", () => {
    expect(wayButtonText("questions", 7)).toBe("Open questions: 7");
    expect(wayButtonText("decisions", 1)).toBe("Open decisions: 1");
    expect(wayButtonText("expectations", 0)).toBe("Open expectations: 0");
    expect(shortItemText({ kind: "issue", repo: "dashpay/platform", number: 7101 })).toBe("platform#7101");
    expect(shortItemText({ kind: "decision", decision: "D-12" })).toBe("D-12");
    expect(shortItemText({ kind: "question", question: "Q-3" })).toBe("Q-3");
    expect(shortItemText({ kind: "expectation", expectation: "E-7" })).toBe("E-7");
    expect(milestoneText("v5.2")).toBe("Milestone v5.2");
    expect(decisionsInTheWayText(0)).toBeNull();
    expect(decisionsInTheWayText(2)).toBe("2 decisions in its way");
    expect(leftStateText(item({ state: "unseen", at: null }))).toBe("Not read yet");
    expect(leftStateText(item({ state: "open", at: null }))).toBe("Open");
  });

  it("should say a done item's day, with the year only when it is another year's", () => {
    expect(shortDayText("2026-12-17T12:00:00Z", NOW)).toMatch(/17/);
    expect(shortDayText("2026-12-17T12:00:00Z", NOW)).not.toMatch(/2026/);
    expect(shortDayText("2025-03-02T12:00:00Z", NOW)).toMatch(/2025/);
    expect(shortDayText(null, NOW)).toBeNull();
    expect(shortDayText("not a day", NOW)).toBeNull();
    expect(doneItemText(item(), NOW)).toMatch(/^pull request dashpay\/platform#6101, feat\(identity\): hybrid signer, done .*17/);
    expect(doneItemText(item({ title: null, at: null }), NOW)).toBe("pull request dashpay/platform#6101, done");
  });

  it("should group what is left by epic, in the order the backend sent it", () => {
    const left = [item({ epic: "R-1" }), item({ epic: "R-1", title: "b" }), item({ epic: "R-4" }), item({ epic: "R-1", title: "c" })];
    expect(byEpic(left).map((group) => [group.epic, group.items.length])).toEqual([
      ["R-1", 2],
      ["R-4", 1],
      ["R-1", 1],
    ]);
  });
});

describe("decideFirstErrorText", () => {
  it("should say that the decisions to take first could not be read, and why", () => {
    expect(decideFirstErrorText("The service is busy.")).toBe("They could not be read: The service is busy.");
  });
});
