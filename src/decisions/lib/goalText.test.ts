import { describe, expect, it } from "vitest";
import type { EpicView, PartItem, ReleaseView, Tally } from "../types";
import {
  NO_VERSION,
  NO_WORK_LISTED,
  epicProgressText,
  epicVersionText,
  leftText,
  noVersionsText,
  percentText,
  shortDayText,
  shortItemText,
  taskLabel,
  taskParts,
  taskStateText,
  versionCountText,
  versionEpicsText,
  versionTitle,
} from "./goalText";

const NOW = Date.parse("2026-12-22T12:00:00Z");
const tally = (done: number, open: number, dropped = 0, unseen = 0): Tally => ({ done, open, dropped, unseen });
const epic = (state: "open" | "done" | "dropped", all: Tally, percent: number | null) =>
  ({ epic: { state: { state } }, progress: { all }, percent }) as unknown as EpicView;
const release = (name: string | null, done: number, open: number, dropped = 0) =>
  ({ release: name, rollup: { epics: { done, open, dropped } } }) as unknown as ReleaseView;
const task = (state: PartItem["state"], number: number, at: string | null = null): PartItem => ({
  epic: "R-1",
  item: { kind: "issue", repo: "dashpay/platform", number },
  title: `Task ${number}`,
  state,
  at,
});

describe("a version's words", () => {
  it("should name a version, and the epics with none", () => {
    expect(versionTitle(release("Platform v5.2.0", 0, 1))).toBe("Platform v5.2.0");
    expect(versionTitle(release(null, 0, 1))).toBe(NO_VERSION);
    expect(versionCountText(1)).toBe("1 version");
    expect(versionCountText(4)).toBe("4 versions");
  });

  it("should say how many of its epics are done, out of every one of them", () => {
    expect(versionEpicsText(release("Platform v5.2.0", 2, 10, 1))).toBe("2 of 13 epics done");
    expect(versionEpicsText(release("Core v24", 0, 1))).toBe("0 of 1 epic done");
  });

  it("should say what is missing in the words of what was asked for", () => {
    expect(noVersionsText(null, null)).toBe("The roadmap has no epic yet.");
    expect(noVersionsText("mobile", null)).toBe("No epic is in Mobile.");
    expect(noVersionsText(null, "PQAI")).toBe("PQAI has no epic yet.");
    expect(noVersionsText("core", "PQAI")).toBe("No epic of PQAI is in Core.");
  });
});

describe("how far an epic has got", () => {
  it("should say the backend's share, and what is left while it is open", () => {
    expect(percentText(62)).toBe("62% done");
    expect(percentText(0)).toBe("0% done");
    expect(percentText(null)).toBeNull();
    expect(percentText(undefined)).toBeNull();
    expect(epicProgressText(epic("open", tally(2, 2, 1, 1), 40))).toBe("40% done · 3 left");
    // Every one that counts is done: nothing is left to say.
    expect(epicProgressText(epic("open", tally(3, 0, 2), 100))).toBe("100% done");
    expect(leftText(epic("open", tally(3, 0, 2), 100))).toBeNull();
  });

  it("should say an open epic with nothing that counts has no work listed, and nothing of a dropped one", () => {
    expect(epicProgressText(epic("open", tally(0, 0), null))).toBe(NO_WORK_LISTED);
    expect(epicProgressText(epic("dropped", tally(1, 2), null))).toBeNull();
  });

  it("should not say what is left of an epic a person marked done", () => {
    expect(epicProgressText(epic("done", tally(1, 2), 100))).toBe("100% done");
  });

  it("should say an epic's version, and where a guessed one came from", () => {
    expect(epicVersionText({ release: "Core v24", releaseGuessed: false })).toBe("Core v24");
    expect(epicVersionText({ release: "Platform v5.2", releaseGuessed: true })).toBe("Platform v5.2 (from the milestone of its GitHub issue)");
    expect(epicVersionText({ release: null, releaseGuessed: false })).toBeNull();
    // A service older than versions sends neither.
    expect(epicVersionText({})).toBeNull();
  });
});

describe("an epic's tasks", () => {
  it("should name an issue or a pull request by its repository's name, and anything else by its id", () => {
    expect(shortItemText({ kind: "issue", repo: "dashpay/platform", number: 7101 })).toBe("platform#7101");
    expect(shortItemText({ kind: "pullRequest", repo: "dashpay/dash-evo-tool", number: 12 })).toBe("dash-evo-tool#12");
    expect(shortItemText({ kind: "decision", decision: "D-15" })).toBe("D-15");
    expect(shortItemText({ kind: "question", question: "Q-1" })).toBe("Q-1");
    expect(shortItemText({ kind: "expectation", expectation: "E-4" })).toBe("E-4");
  });

  it("should say where a task stands, with its day once it is done", () => {
    const day = shortDayText("2026-12-17T12:00:00Z", NOW)!;
    expect(day).toMatch(/17/);
    expect(day).not.toMatch(/2026/);
    expect(shortDayText("2025-12-17T12:00:00Z", NOW)).toMatch(/2025/);
    expect(shortDayText(null, NOW)).toBeNull();
    expect(shortDayText("not a day", NOW)).toBeNull();
    expect(taskStateText(task("done", 1, "2026-12-17T12:00:00Z"), NOW)).toBe(`Done ${day}`);
    expect(taskStateText(task("done", 1), NOW)).toBe("Done");
    expect(taskStateText(task("open", 1), NOW)).toBe("Open");
    expect(taskStateText(task("unseen", 1), NOW)).toBe("Not read yet");
    // A dropped task has a day too, which is not when it was done.
    expect(taskStateText(task("dropped", 1, "2026-12-17T12:00:00Z"), NOW)).toBe("Dropped");
  });

  it("should say a task in full for a screen reader", () => {
    expect(taskLabel(task("open", 7102))).toBe("issue dashpay/platform#7102, Task 7102");
    expect(taskLabel({ item: { kind: "decision", decision: "D-15" }, title: null })).toBe("decision D-15");
  });

  it("should keep the backend's order within what is left, done and dropped", () => {
    const parts = taskParts([task("open", 1), task("unseen", 2), task("open", 3), task("done", 4), task("done", 5), task("dropped", 6)]);
    expect(parts.map((part) => [part.part, part.tasks.map((entry) => (entry.item.kind === "issue" ? entry.item.number : 0))])).toEqual([
      ["left", [1, 2, 3]],
      ["done", [4, 5]],
      ["dropped", [6]],
    ]);
    expect(taskParts([])).toEqual([]);
  });
});
