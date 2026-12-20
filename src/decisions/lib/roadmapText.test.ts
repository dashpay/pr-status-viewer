import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import coreGrouping from "../../../crates/decisions-core/src/roadmap/grouping.rs?raw";
import coreArea from "../../../crates/decisions-core/src/roadmap/area.rs?raw";
import coreMod from "../../../crates/decisions-core/src/roadmap/mod.rs?raw";
import coreProgress from "../../../crates/decisions-core/src/roadmap/progress.rs?raw";
import type { EpicObserved, GroupingOutcome, LastGrouping, Rollup, RunnerSettings } from "../types";
import { ROADMAP_AREAS } from "../types";
import {
  AREAS_GUESSED,
  EPIC_STATE_LABEL,
  ITEM_STATE_LABEL,
  ROADMAP_AREA_LABEL,
  areasText,
  doneText,
  epicAreasText,
  itemStateText,
  rollupText,
  GROUPING_SKIP_KINDS,
  GROUPING_SKIP_LABEL,
  belongsText,
  categoryNameFrom,
  groupNowBlocked,
  groupingCountsText,
  groupingLeftOutLines,
  groupingLine,
  groupingSkipLines,
  inTheWayText,
  itemSentence,
  itemText,
  itemUrl,
  joinedByText,
  lateText,
  observedParts,
  parseIssueInput,
  parseItemInput,
  sourceTag,
  sourceText,
  skippedTotal,
  subIssuesText,
} from "./roadmapText";

const way = (decisions: number, questions: number, expectations: number) => ({
  inTheWay: {
    decisions: Array.from({ length: decisions }, (_, i) => `D-${i + 1}`),
    questions: Array.from({ length: questions }, (_, i) => `Q-${i + 1}`),
    expectations: Array.from({ length: expectations }, (_, i) => `E-${i + 1}`),
  },
});

const seen = (extra: Partial<EpicObserved> = {}): EpicObserved => ({
  title: "Epic: keys",
  open: true,
  milestone: null,
  subIssues: null,
  url: "https://github.com/dashpay/platform/issues/7005",
  observedAt: "2026-12-17T12:00:00Z",
  ...extra,
});

describe("core's words", () => {
  it("should name each state exactly as EpicState::label does", () => {
    const labels: Record<string, string> = {};
    for (const m of coreMod.matchAll(/EpicState::(\w+)(?: \{ \.\. \})? => "([^"]*)"/g)) {
      labels[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
    }
    expect(labels).toEqual(EPIC_STATE_LABEL);
    expect(Object.values(EPIC_STATE_LABEL)).toEqual(["Open", "Done", "Dropped"]);
  });

  /** The `Kind::Variant => "words"` arms of core's `fn label`, in order. */
  const labelsIn = (source: string, kind: string): [string, string][] => {
    const body = source.split("pub fn label(self)")[1]?.split("\n    }\n")[0] ?? "";
    return [...body.matchAll(new RegExp(`${kind}::(\\w+) => "([^"]*)"`, "g"))].map((m) => [m[1].charAt(0).toLowerCase() + m[1].slice(1), m[2]]);
  };

  it("should name each area exactly as Area::label does, in core's order", () => {
    const labels = labelsIn(coreArea, "Area");
    expect(Object.fromEntries(labels)).toEqual(ROADMAP_AREA_LABEL);
    expect(labels.map(([area]) => area)).toEqual(ROADMAP_AREAS);
    expect(coreArea).toContain("pub const ALL: [Area; 3] = [Area::Mobile, Area::Platform, Area::Core];");
  });

  it("should name where an item stands exactly as ItemState::label does", () => {
    const labels = labelsIn(coreProgress, "ItemState");
    expect(Object.fromEntries(labels)).toEqual(ITEM_STATE_LABEL);
    expect(Object.values(ITEM_STATE_LABEL)).toEqual(["Done", "Open", "Dropped", "Not read yet"]);
  });
});

describe("words for areas and progress", () => {
  const rollup = (extra: Partial<Rollup> = {}): Rollup => ({
    areas: ["mobile", "platform"],
    epics: { done: 3, open: 11, dropped: 1 },
    items: { done: 41, open: 12, dropped: 2, unseen: 4 },
    emptyOpenEpics: 2,
    inTheWay: { decisions: [], questions: [], expectations: [] },
    ...extra,
  });

  it("should say an epic's areas, and that they were guessed when they were", () => {
    expect(areasText(["mobile", "core"])).toBe("Mobile, Core");
    expect(epicAreasText({ areas: ["platform"], areasGuessed: true })).toBe(`Platform (${AREAS_GUESSED})`);
    expect(epicAreasText({ areas: ["mobile", "platform"], areasGuessed: false })).toBe("Mobile, Platform");
  });

  it("should say how much is done, counting every item", () => {
    expect(doneText({ done: 2, open: 3, dropped: 1, unseen: 2 })).toBe("2 of 8 done");
    expect(doneText({ done: 0, open: 0, dropped: 0, unseen: 0 })).toBeNull();
    expect(rollupText(rollup())).toBe("3 of 15 epics done · 41 of 59 items done");
    expect(rollupText(rollup({ epics: { done: 0, open: 1, dropped: 0 }, items: { done: 0, open: 0, dropped: 0, unseen: 0 } }))).toBe(
      "0 of 1 epic done",
    );
  });

  it("should say where an item stands, with the day a done one was done", () => {
    expect(itemStateText("open", null)).toBe("Open");
    expect(itemStateText("unseen", null)).toBe("Not read yet");
    expect(itemStateText("dropped", "2026-12-18T12:00:00Z")).toBe("Dropped");
    const day = new Date(Date.UTC(2026, 11, 18, 12)).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
    expect(itemStateText("done", "2026-12-18T12:00:00Z")).toBe(`Done ${day}`);
  });
});

describe("words for an epic", () => {
  it("should say what is in its way in plain words, and nothing when nothing is", () => {
    expect(inTheWayText(way(2, 1, 1))).toBe("2 decisions, 1 question, 1 expectation in its way");
    expect(inTheWayText(way(1, 0, 0))).toBe("1 decision in its way");
    expect(inTheWayText(way(0, 2, 3))).toBe("2 questions, 3 expectations in its way");
    expect(inTheWayText(way(0, 0, 0))).toBeNull();
    expect(lateText({ lateExpectations: 1 })).toBe("1 late or at risk");
    expect(lateText({ lateExpectations: 0 })).toBeNull();
  });

  it("should count the issues and pull requests that belong to it", () => {
    expect(belongsText({ issues: 2, pullRequests: 1 })).toBe("2 issues, 1 pull request");
    expect(belongsText({ issues: 1, pullRequests: 0 })).toBe("1 issue");
    expect(belongsText({ issues: 0, pullRequests: 3 })).toBe("3 pull requests");
    expect(belongsText({ issues: 0, pullRequests: 0 })).toBeNull();
  });

  it("should say what was last seen of its GitHub issue", () => {
    expect(subIssuesText({ total: 8, done: 3 })).toBe("3 of 8 sub-issues done");
    expect(subIssuesText({ total: 1, done: 0 })).toBe("0 of 1 sub-issue done");
    expect(observedParts(null)).toEqual([]);
    expect(observedParts(seen())).toEqual([]);
    expect(observedParts(seen({ milestone: "v5.2", subIssues: { total: 8, done: 3 } }))).toEqual(["Milestone v5.2", "3 of 8 sub-issues done"]);
    // Closed says so, in place of the milestone.
    expect(observedParts(seen({ open: false, milestone: "v5.2" }))).toEqual(["Closed on GitHub"]);
  });

  it("should say who made an epic and who joined an item", () => {
    expect(sourceTag({ kind: "machine" })).toBe("Grouped automatically");
    expect(sourceTag({ kind: "import" })).toBe("From GitHub");
    expect(sourceTag({ kind: "person", login: "sam" })).toBeNull();
    expect(sourceText({ kind: "person", login: "Sam" }, "sam")).toBe("you");
    expect(sourceText({ kind: "person", login: "ana" }, "sam")).toBe("ana");
    expect(sourceText({ kind: "machine" })).toBe("the automatic grouping");
    expect(joinedByText({ kind: "machine" })).toBe("Joined automatically");
    expect(joinedByText({ kind: "import" })).toBe("From GitHub");
    expect(joinedByText({ kind: "person", login: "ana" }, "sam")).toBe("Joined by ana");
    expect(joinedByText({ kind: "person", login: "sam" }, "SAM")).toBe("Joined by you");
  });

  it("should write an item as its reference, and know where it is on GitHub", () => {
    const issue = { kind: "issue", repo: "dashpay/platform", number: 7100 } as const;
    const pull = { kind: "pullRequest", repo: "dashpay/platform", number: 6101 } as const;
    expect(itemText(issue)).toBe("dashpay/platform#7100");
    expect(itemSentence(pull)).toBe("pull request dashpay/platform#6101");
    expect(itemSentence({ kind: "decision", decision: "D-5" })).toBe("decision D-5");
    expect(itemUrl(issue)).toBe("https://github.com/dashpay/platform/issues/7100");
    expect(itemUrl(pull)).toBe("https://github.com/dashpay/platform/pull/6101");
    expect(itemUrl({ kind: "question", question: "Q-3" })).toBeNull();
    expect(itemText({ kind: "expectation", expectation: "E-7" })).toBe("E-7");
  });
});

describe("what a person types", () => {
  it("should read an id as a decision, a question or an expectation", () => {
    expect(parseItemInput(" d-12 ")).toEqual({ kind: "decision", decision: "D-12" });
    expect(parseItemInput("Q-3")).toEqual({ kind: "question", question: "Q-3" });
    expect(parseItemInput("e-7")).toEqual({ kind: "expectation", expectation: "E-7" });
    // A restricted decision has a decision's shape: the backend says why it cannot be joined.
    expect(parseItemInput("L-3")).toEqual({ kind: "decision", decision: "L-3" });
    expect(parseItemInput("R-2")).toBe("An epic cannot belong to another epic.");
  });

  it("should read a reference or a link as an issue or a pull request", () => {
    expect(parseItemInput("dashpay/platform#7100")).toEqual({ kind: "issue", repo: "dashpay/platform", number: 7100 });
    expect(parseItemInput("dashpay/platform#6101", "pullRequest")).toEqual({ kind: "pullRequest", repo: "dashpay/platform", number: 6101 });
    // A link says which it is by itself.
    expect(parseItemInput("https://github.com/dashpay/platform/pull/6101")).toEqual({ kind: "pullRequest", repo: "dashpay/platform", number: 6101 });
    expect(parseItemInput("https://github.com/dashpay/platform/issues/7100", "pullRequest")).toEqual({
      kind: "issue",
      repo: "dashpay/platform",
      number: 7100,
    });
    expect(parseItemInput("")).toBe("Enter what to add: an issue or pull request, or an id such as D-12.");
    expect(parseItemInput("the keys epic")).toBe("Use owner/name#123, a github.com link, or an id such as D-12, Q-3 or E-7.");
  });

  it("should read the GitHub issue of an epic, or nothing", () => {
    expect(parseIssueInput("  ")).toBeNull();
    expect(parseIssueInput("dashpay/platform#7005")).toEqual({ repo: "dashpay/platform", number: 7005 });
    expect(parseIssueInput("https://github.com/dashpay/platform/issues/7005")).toEqual({ repo: "dashpay/platform", number: 7005 });
    expect(parseIssueInput("https://github.com/dashpay/platform/pull/6101")).toBe("That is a pull request. An epic is a GitHub issue.");
    expect(parseIssueInput("7005")).toBe("Use owner/name#123 or the issue's github.com link.");
  });

  it("should make a category's short name from its title", () => {
    expect(categoryNameFrom("PQAI")).toBe("pqai");
    expect(categoryNameFrom("  Core platform ")).toBe("core-platform");
    expect(categoryNameFrom("Wallets & apps!")).toBe("wallets-apps");
    expect(categoryNameFrom("x".repeat(60))).toHaveLength(39);
    expect(categoryNameFrom("***")).toBe("");
  });
});

describe("words for the automatic grouping", () => {
  const NOW = Date.UTC(2026, 11, 20, 15);
  const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
  const outcome = (extra: Partial<GroupingOutcome> = {}): GroupingOutcome => ({
    categoriesMade: [],
    epicsMade: ["R-9", "R-10"],
    joined: 14,
    categoriesSet: 1,
    leftAlone: 5,
    areasSet: 0,
    skipped: { held: 1, takenOut: 2, inAnotherEpic: 0, alreadyThere: 0, closedEpic: 0, joinedTwice: 0, unknownCategory: 0, unknownProject: 0, refused: 0, areasSet: 0 },
    ...extra,
  });
  const last = (extra: Partial<LastGrouping> = {}): LastGrouping => ({
    id: "g_3",
    startedBy: "sam",
    computer: "Sam's Mac Studio",
    requestedByPerson: false,
    startedAt: ago(192),
    state: { state: "done", outcome: outcome(), notes: "Two epics about wallets.", finishedAt: ago(180) },
    candidates: 22,
    leftOutCount: 0,
    untrustedCount: 3,
    nextAllowedAt: new Date(NOW + 17 * 3_600_000).toISOString(),
    nextByPersonAt: null,
    ...extra,
  });
  const runner = (extra: Partial<RunnerSettings> = {}): RunnerSettings => ({
    enabled: true,
    maxStartsPerDay: 5,
    gradeNewDecisions: true,
    groupRoadmap: true,
    draftMeetings: false,
    answerWhatsLeft: false,
    runQa: false,
    ...extra,
  });

  it("should name each skip reason exactly as SkipKind::label does, in core's order", () => {
    const labels: [string, string][] = [];
    for (const m of coreGrouping.matchAll(/SkipKind::(\w+) => "([^"]*)"/g)) labels.push([m[1].charAt(0).toLowerCase() + m[1].slice(1), m[2]]);
    expect(Object.fromEntries(labels)).toEqual(GROUPING_SKIP_LABEL);
    expect(labels.map(([kind]) => kind)).toEqual(GROUPING_SKIP_KINDS);
    expect(GROUPING_SKIP_KINDS).toHaveLength(10);
  });

  it("should say in one line what the last run did, who ran it and when", () => {
    expect(groupingLine(last(), NOW)).toBe("Grouped automatically 3 h ago by sam: 2 epics made, 14 items joined, 5 left alone, 3 skipped");
    expect(groupingLine(last(), NOW, "SAM")).toMatch(/^Grouped automatically 3 h ago by you: /);
    expect(groupingCountsText(outcome({ epicsMade: ["R-9"], joined: 1, leftAlone: 0, skipped: outcome().skipped }))).toBe(
      "1 epic made, 1 item joined, 0 left alone, 3 skipped",
    );
    // A category it made is said first.
    expect(groupingCountsText(outcome({ categoriesMade: ["wallet"], epicsMade: [] }))).toBe(
      "1 category made, 0 epics made, 14 items joined, 5 left alone, 3 skipped",
    );
    expect(skippedTotal(outcome().skipped)).toBe(3);
  });

  it("should say that a run is in flight, and why one failed, in plain words", () => {
    expect(groupingLine(last({ state: { state: "running" }, startedAt: ago(4) }), NOW)).toBe("Grouping now… Started 4 min ago by sam.");
    expect(groupingLine(last({ state: { state: "running" }, startedAt: ago(0) }), NOW, "sam")).toBe("Grouping now… Started just now by you.");
    expect(groupingLine(last({ state: { state: "failed", error: "The grouping thread failed or was stopped.", at: ago(2) } }), NOW)).toBe(
      "The last grouping failed: The grouping thread failed or was stopped.",
    );
  });

  it("should list the skip reasons that happened with their counts, and what was left out and why", () => {
    expect(groupingSkipLines(outcome().skipped)).toEqual(["A person set the category by hand: 1", "A person took it out of that epic: 2"]);
    expect(
      groupingSkipLines({ held: 0, takenOut: 0, inAnotherEpic: 0, alreadyThere: 0, closedEpic: 0, joinedTwice: 0, unknownCategory: 0, unknownProject: 0, refused: 0, areasSet: 0 }),
    ).toEqual([]);
    // The reasons a report itself gives cause for are said in words too.
    expect(
      groupingSkipLines({ held: 0, takenOut: 0, inAnotherEpic: 0, alreadyThere: 0, closedEpic: 2, joinedTwice: 3, unknownCategory: 0, unknownProject: 1, refused: 0, areasSet: 1 }),
    ).toEqual([
      "The epic is done or dropped: 2",
      "The report joined it more than once: 3",
      "The repository was not in what the thread was given: 1",
      "The epic's areas were set already: 1",
    ]);
    expect(groupingLeftOutLines(last())).toEqual([
      "22 candidates were given to the thread.",
      "3 issues or pull requests were left out because someone outside the project wrote them.",
      "0 more were left out because there were too many.",
    ]);
    expect(groupingLeftOutLines({ candidates: 1, untrustedCount: 1, leftOutCount: 1 })).toEqual([
      "1 candidate was given to the thread.",
      "1 issue or pull request was left out because someone outside the project wrote it.",
      "1 more was left out because there were too many.",
    ]);
  });

  it("should say why Group now cannot be pressed, and nothing when it can", () => {
    expect(groupNowBlocked(last(), runner(), NOW)).toBeNull();
    expect(groupNowBlocked(null, runner(), NOW)).toBeNull();
    expect(groupNowBlocked(last(), null, NOW)).toBe("Reading this computer's settings…");
    expect(groupNowBlocked(last(), runner({ enabled: false }), NOW)).toBe(
      "Turn on “This computer carries out decisions” in the Decisions settings to group the roadmap here.",
    );
    // The first switch is named first, when both are off.
    expect(groupNowBlocked(last(), runner({ enabled: false, groupRoadmap: false }), NOW)).toMatch(/This computer carries out decisions/);
    expect(groupNowBlocked(last(), runner({ groupRoadmap: false }), NOW)).toBe(
      "Turn on “Group the roadmap on this computer” in the Decisions settings to group the roadmap here.",
    );
    expect(groupNowBlocked(last({ state: { state: "running" } }), runner(), NOW)).toBe("A grouping is running now. Wait for it to end.");
    const soon = last({ nextByPersonAt: new Date(NOW + 25 * 60_000 + 40_000).toISOString() });
    expect(groupNowBlocked(soon, runner(), NOW)).toBe("The last grouping started less than an hour ago. You can ask again in 26 minutes.");
    expect(groupNowBlocked(last({ nextByPersonAt: new Date(NOW + 20_000).toISOString() }), runner(), NOW)).toBe(
      "The last grouping started less than an hour ago. You can ask again in 1 minute.",
    );
    // The time has come: it can be pressed.
    expect(groupNowBlocked(last({ nextByPersonAt: new Date(NOW - 1).toISOString() }), runner(), NOW)).toBeNull();
  });
});
