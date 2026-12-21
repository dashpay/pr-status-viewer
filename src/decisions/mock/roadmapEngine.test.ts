// The mock's copy of core's rules for the roadmap, held to the same cases as
// core's own tests (`crates/decisions-core/src/roadmap/`), and to core's
// fixture: the example there is replayed through these rules, change by
// change, and must come out as the file shows it. A roadmap read with each
// part's detail is held to `roadmap-detail.json` the same way: the records in,
// the view out.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/epic.json";
import detailFixture from "../../../crates/decisions-core/tests/fixtures/roadmap-detail.json";
import { DecisionsError } from "../api";
import type { Category, Decision, Epic, EpicItem, EpicObserved, Expectation, GithubState, Question, ReadRoadmapQuery, RoadmapSource, RoadmapView, Sighting } from "../types";
import { mockData } from "./data";
import { applyMove, fromFiling } from "./expectationEngine";
import { applyQuestionMove, questionFromFiling } from "./questionEngine";
import {
  EPIC_FIELD_LABEL,
  MAX_EPIC_ITEMS,
  MAX_EPIC_LEFT_OUT,
  anchoredTo,
  applyEpicChanges,
  areaOfProject,
  categoryProblem,
  categoryRemoved,
  cleanRelease,
  describeItem,
  effectiveAreas,
  effectiveRelease,
  epicFromIssue,
  epicFromNew,
  epicViewOf,
  guessRelease,
  hasItem,
  holderOf,
  inTheWay,
  isCategoryName,
  itemReportProblems,
  itemStatesOf,
  joinAmong,
  joinItem,
  leaveItem,
  noLaterThan,
  partDetailOf,
  percentDone,
  putCategory,
  releaseLabel,
  releaseOrder,
  releasesOf,
  reportSighting,
  roadmapViewOf,
  seeIssue,
  seeItem,
  subMillisecondNanos,
  tasksOf,
} from "./roadmapEngine";

/** Noon UTC on a day of December 2026. */
const dec = (day: number) => Date.UTC(2026, 11, day, 12);
const at = (day: number) => new Date(dec(day)).toISOString();

const REPO = "dashpay/platform";
const sam: RoadmapSource = { kind: "person", login: "sam" };
const ana: RoadmapSource = { kind: "person", login: "ana" };
const machine: RoadmapSource = { kind: "machine" };
const theImport: RoadmapSource = { kind: "import" };
const issue = (number: number): EpicItem => ({ kind: "issue", repo: REPO, number });
const pullRequest = (number: number): EpicItem => ({ kind: "pullRequest", repo: REPO, number });

const seen = (number: number, title: string, open: boolean, extra: Partial<EpicObserved> = {}): EpicObserved => ({
  title,
  open,
  milestone: "v5.2",
  subIssues: { total: 8, done: 3 },
  url: `https://github.com/${REPO}/issues/${number}`,
  observedAt: at(17),
  ...extra,
});

/** What an app saw of an issue or a pull request, as core's testing `sighting` makes it: closed at noon on the 19th when closed. */
const sighting = (title: string, state: GithubState, day: number): Sighting => ({
  title,
  state,
  closedAt: state === "open" ? null : at(19),
  observedAt: at(day),
});

/** `R-<number>`, made by sam at noon on 2026-12-17. */
const epic = (number: number): Epic => epicFromNew({ title: "Segwit" }, `R-${number}`, sam, dec(17));
/** `R-<number>`, imported from the open epic issue `anchor`. */
const imported = (number: number, anchor: number): Epic =>
  epicFromIssue({ repo: REPO, number: anchor }, seen(anchor, "Epic: post-quantum identity keys", true), `R-${number}`, dec(17));

const change = (e: Epic, by: RoadmapSource, day: number, changes: Parameters<typeof applyEpicChanges>[1]) =>
  applyEpicChanges(e, changes, by, e.version, dec(day));
const join = (e: Epic, by: RoadmapSource, item: EpicItem, day = 18) => joinItem(e, item, by, e.version, dec(day));
const leave = (e: Epic, by: RoadmapSource, item: EpicItem, day = 19) => leaveItem(e, item, by, e.version, dec(day)).epic;
/** What taking `item` out was skipped with, when it was. */
const leaveSkipped = (e: Epic, by: RoadmapSource, item: EpicItem) => leaveItem(e, item, by, e.version, dec(19)).skipped;

/** The refusal of a call, as the API says it. */
function refusal(run: () => unknown): DecisionsError {
  try {
    run();
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("it was not refused");
}

describe("making an epic", () => {
  it("should start open at version 1, with the title held when a person makes it", () => {
    const made = epic(3);
    expect(made).toMatchObject({ id: "R-3", title: "Segwit", state: { state: "open" }, madeBy: sam, version: 1, items: [], leftOut: [], observed: null });
    expect(made.held).toEqual({ title: true, summary: false, category: false, state: false, project: false, anchor: false, areas: false, release: false });
  });

  it("should hold the summary and the category a person gave, and nothing for the machine", () => {
    const fresh = { title: "  Segwit ", summary: " Smaller signatures on chain.\n", category: "pqai", project: REPO, anchor: { repo: REPO, number: 7005 } };
    const byHand = epicFromNew(fresh, "R-1", sam, dec(17));
    expect(byHand).toMatchObject({ title: "Segwit", summary: "Smaller signatures on chain." });
    expect(byHand.held).toEqual({ title: true, summary: true, category: true, state: false, project: true, anchor: true, areas: false, release: false });
    expect(epicFromNew(fresh, "R-2", machine, dec(17)).held).toEqual({
      title: false,
      summary: false,
      category: false,
      state: false,
      project: false,
      anchor: false,
      areas: false,
      release: false,
    });
    expect(epicFromNew({ title: "Segwit", summary: "  " }, "R-3", sam, dec(17))).toMatchObject({ summary: null, held: { summary: false } });
  });

  it("should name every problem of a new epic, not only the first", () => {
    const error = refusal(() =>
      epicFromNew({ title: `${"x".repeat(120)}\nmore`, summary: "x".repeat(2001), anchor: { repo: REPO, number: 0 } }, "R-1", sam, dec(17)),
    );
    expect(error.code).toBe("invalid_input");
    expect(error.problems.map((p) => p.field)).toEqual(["title", "title", "summary", "anchor.number"]);
    expect(error.problems[0].message).toBe("The title is 125 characters long; the most is 120.");
    expect(error.problems[1].message).toBe("The title must be one line.");
    expect(refusal(() => epicFromNew({ title: " " }, "R-1", sam, dec(17))).problems[0].message).toBe("The title is empty.");
  });

  it("should make the epic of an issue an app saw, done when the issue is closed", () => {
    const made = imported(4, 7005);
    expect(made).toMatchObject({ title: "Epic: post-quantum identity keys", madeBy: theImport, project: REPO, anchor: { repo: REPO, number: 7005 }, version: 1 });
    expect(made.held).toEqual({ title: false, summary: false, category: false, state: false, project: false, anchor: false, areas: false, release: false });
    expect(made.observed?.milestone).toBe("v5.2");
    const closed = epicFromIssue({ repo: REPO, number: 7006 }, seen(7006, "Epic: withdrawals", false), "R-5", dec(18));
    expect(closed.state).toEqual({ state: "done", at: at(18) });
    // A long title is cut to one line that fits; what was seen keeps it whole.
    const long = `${"x".repeat(120)} tail`;
    const cut = epicFromIssue({ repo: REPO, number: 7007 }, seen(7007, long, true), "R-6", dec(17));
    expect(cut.title).toBe("x".repeat(120));
    expect(cut.observed?.title).toBe(long);
  });

  it("should refuse what an app could not have seen", () => {
    const odd = seen(7005, " ", true, { url: "https://example.org/issues/7005", milestone: "m".repeat(301), subIssues: { total: 2, done: 3 } });
    const error = refusal(() => epicFromIssue({ repo: REPO, number: 0 }, odd, "R-1", dec(17)));
    expect(error.problems.map((p) => p.field)).toEqual(["observed.title", "observed.milestone", "observed.url", "observed.subIssues", "anchor.number"]);
    expect(error.problems[3].message).toBe("3 sub-issues are done, of only 2.");
  });

  it("should make a category, and keep who made it when it is edited", () => {
    const made = putCategory(null, "pqai", " PQAI ", " Post-quantum and AI work. ", sam, dec(17));
    expect(made).toEqual({
      name: "pqai",
      title: "PQAI",
      summary: "Post-quantum and AI work.",
      madeBy: sam,
      held: { title: true, summary: true },
      createdAt: at(17),
      updatedAt: at(17),
    });
    const edited = putCategory(made, "pqai", "Post-quantum", "  ", ana, dec(19));
    expect(edited).toEqual({
      name: "pqai",
      title: "Post-quantum",
      summary: null,
      madeBy: sam,
      // Ana removed the summary Sam wrote: that is her choice, and held.
      held: { title: true, summary: true },
      createdAt: at(17),
      updatedAt: at(19),
    });
    // What a person set of a category is held, and the machine's change to it is not made.
    const byMachine = putCategory(null, "wallet", "Wallet", "Wallet work.", machine, dec(17));
    expect(byMachine.held).toEqual({ title: false, summary: false });
    const titled = putCategory(byMachine, "wallet", "Wallet apps", "Wallet work.", sam, dec(18));
    expect(titled.held).toEqual({ title: true, summary: false });
    const changed = putCategory(titled, "wallet", "Something else", "Everything about wallets.", machine, dec(19));
    expect(changed).toMatchObject({ title: "Wallet apps", summary: "Everything about wallets.", madeBy: machine });
    expect(putCategory(null, "core", "Core", null, sam, dec(17)).held).toEqual({ title: true, summary: false });
    expect(refusal(() => putCategory(null, "pqai", "t".repeat(101), "s".repeat(1001), machine, dec(17))).problems.map((p) => p.field)).toEqual(["title", "summary"]);
    expect(refusal(() => putCategory(null, "pqai", " ", null, sam, dec(17))).problems[0].message).toBe("The category's title is empty.");
    expect(categoryProblem("core", [made])).toEqual({ field: "category", message: "There is no category named core." });
    expect(categoryProblem("pqai", [made])).toBeNull();
    expect(categoryProblem(null, [made])).toBeNull();
    for (const good of ["pqai", "platform-sdk", "v3", "a"]) expect(isCategoryName(good), good).toBe(true);
    for (const bad of ["", "PQAI", "pq ai", "-pqai", "pqai-", "a".repeat(40)]) expect(isCategoryName(bad), bad).toBe(false);
  });
});

describe("changing an epic", () => {
  it("should make each change a person asks for, in one version, and hold what can be held", () => {
    let e = change(imported(1, 7005), sam, 18, [{ field: "title", value: "  Post-quantum keys " }]).epic;
    expect(e).toMatchObject({ title: "Post-quantum keys", version: 2, updatedAt: at(18) });
    expect(e.held).toEqual({ title: true, summary: false, category: false, state: false, project: false, anchor: false, areas: false, release: false });
    e = change(e, sam, 18, [
      { field: "summary", value: " Identity keys that survive. " },
      { field: "category", value: "pqai" },
      { field: "project", value: "dashpay/grovedb" },
      { field: "anchor", value: { repo: REPO, number: 7010 } },
      { field: "state", value: "dropped" },
    ]).epic;
    expect(e).toMatchObject({ version: 3, summary: "Identity keys that survive.", category: "pqai", project: "dashpay/grovedb", state: { state: "dropped", at: at(18) } });
    expect(e.anchor).toEqual({ repo: REPO, number: 7010 });
    // What was seen was seen of the old issue.
    expect(e.observed).toBeNull();
    expect(e.held).toEqual({ title: true, summary: true, category: true, state: true, project: true, anchor: true, areas: false, release: false });
    e = change(e, sam, 19, [
      { field: "state", value: "open" },
      { field: "summary", value: "  " },
      { field: "category", value: null },
      { field: "anchor", value: null },
      { field: "project", value: null },
    ]).epic;
    expect(e).toMatchObject({ state: { state: "open" }, summary: null, category: null, anchor: null, project: null, version: 4 });
  });

  it("should keep the time an epic was done when it is marked done again", () => {
    let e = change(epic(1), sam, 18, [{ field: "state", value: "done" }]).epic;
    e = change(e, ana, 20, [{ field: "state", value: "done" }]).epic;
    expect(e.state).toEqual({ state: "done", at: at(18) });
  });

  it("should skip a held field for the import and the machine, and say why", () => {
    const held = change(imported(1, 7005), sam, 18, [
      { field: "title", value: "Post-quantum keys" },
      { field: "state", value: "open" },
    ]).epic;
    for (const by of [theImport, machine]) {
      const tried = change(held, by, 19, [
        { field: "title", value: "Something else" },
        { field: "state", value: "done" },
      ]);
      expect(tried.skipped).toEqual([
        { field: "title", reason: "A person set the title by hand, so it is not changed automatically." },
        { field: "state", reason: "A person set the state by hand, so it is not changed automatically." },
      ]);
      // All skipped: nothing has changed, not even the version.
      expect(tried.epic).toBe(held);
    }
    const mixed = change(held, machine, 19, [
      { field: "title", value: "Something else" },
      { field: "category", value: "pqai" },
      { field: "summary", value: "Grouped from its issues." },
    ]);
    expect(mixed.skipped.map((s) => s.field)).toEqual(["title"]);
    expect(mixed.epic).toMatchObject({ title: "Post-quantum keys", category: "pqai", summary: "Grouped from its issues.", version: held.version + 1 });
    expect(mixed.epic.held).toMatchObject({ category: false, summary: false });
    // A person then sets the category: now it is held.
    const byAna = change(mixed.epic, ana, 20, [{ field: "category", value: null }]).epic;
    expect(byAna.held.category).toBe(true);
    expect(change(byAna, machine, 21, [{ field: "category", value: "pqai" }])).toMatchObject({ skipped: [{ field: "category" }], epic: { category: null } });
    expect(EPIC_FIELD_LABEL.anchor).toBe("the GitHub issue");
  });

  it("should refuse a change made against another version, and one that leaves a bad epic", () => {
    const e = epic(1);
    const conflict = refusal(() => applyEpicChanges(e, [{ field: "title", value: "Later" }], ana, 7, dec(18)));
    expect(conflict).toMatchObject({ code: "version_conflict", currentVersion: 1, message: "The epic has changed since it was read: it is at version 1, not 7." });
    expect(refusal(() => joinItem(e, issue(1), ana, 7, dec(18))).code).toBe("version_conflict");
    expect(refusal(() => leaveItem(e, issue(1), ana, 7, dec(18))).code).toBe("version_conflict");
    const bad = refusal(() =>
      change(e, sam, 18, [
        { field: "title", value: "x".repeat(121) },
        { field: "summary", value: "x".repeat(2001) },
        { field: "anchor", value: { repo: REPO, number: 0 } },
      ]),
    );
    expect(bad.problems.map((p) => p.field)).toEqual(["title", "summary", "anchor.number"]);
    expect(refusal(() => change(e, sam, 18, [])).problems).toEqual([{ field: "changes", message: "There is nothing to change." }]);
  });

  it("should leave its category, no longer held, when the category is removed", () => {
    const e = change(epic(1), sam, 18, [{ field: "category", value: "pqai" }]).epic;
    expect(categoryRemoved(e, "core", dec(19))).toBeNull();
    expect(categoryRemoved(e, "pqai", dec(19))).toMatchObject({ category: null, held: { category: false }, version: 3, updatedAt: at(19) });
  });
});

describe("what belongs to an epic", () => {
  const decision: EpicItem = { kind: "decision", decision: "D-5" };

  it("should join items of every kind and say who joined each, and no item twice", () => {
    let e = imported(1, 7005);
    const items: EpicItem[] = [issue(7100), pullRequest(6101), decision, { kind: "question", question: "Q-3" }, { kind: "expectation", expectation: "E-7" }];
    for (const item of items) e = join(e, sam, item).epic;
    e = join(e, machine, issue(7101)).epic;
    e = join(e, theImport, issue(7102)).epic;
    expect(e.items.map((j) => j.by.kind)).toEqual(["person", "person", "person", "person", "person", "machine", "import"]);
    expect(e.version).toBe(8);
    expect(e.items[0].at).toBe(at(18));
    for (const item of items) expect(hasItem(e, item)).toBe(true);
    const twice = refusal(() => join(e, machine, { kind: "issue", repo: "DashPay/Platform", number: 7100 }));
    expect(twice.code).toBe("invalid_input");
    expect(twice.problems).toEqual([{ field: "item", message: "Issue DashPay/Platform#7100 is already in this epic." }]);
    expect(describeItem(pullRequest(6101))).toBe("pull request dashpay/platform#6101");
  });

  it("should refuse a number of zero and the epic's own issue", () => {
    const e = imported(1, 7005);
    expect(refusal(() => join(e, sam, pullRequest(0))).problems).toEqual([{ field: "item.number", message: "The number must be above zero." }]);
    expect(refusal(() => join(e, sam, issue(7005))).problems).toEqual([
      { field: "item", message: "Issue dashpay/platform#7005 is the epic itself, so it cannot also belong to it." },
    ]);
  });

  it("should remember what a person took out, and keep the machine from joining it again", () => {
    let e = join(join(imported(1, 7005), machine, issue(7100)).epic, machine, issue(7101)).epic;
    // Only a person takes something out: asked by the machine or the import it is skipped, and nothing changes.
    for (const by of [machine, theImport]) {
      expect(leaveSkipped(e, by, issue(7101))).toEqual({
        field: "items",
        reason: "Only a person takes something out of an epic, so the issue dashpay/platform#7101 stays.",
      });
      expect(leave(e, by, issue(7101))).toBe(e);
    }
    expect(e.leftOut).toEqual([]);
    // Taken out by a person: remembered, and skipped for the machine and the import.
    e = leave(e, sam, issue(7100));
    expect(e.leftOut).toEqual([issue(7100)]);
    for (const by of [machine, theImport]) {
      const tried = join(e, by, issue(7100));
      expect(tried.skipped).toEqual({
        field: "items",
        reason: "A person took the issue dashpay/platform#7100 out of this epic, so it is not joined again automatically.",
      });
      expect(tried.epic).toBe(e);
    }
    // A person may join it again, and that forgets it was taken out.
    const back = join(e, ana, issue(7100)).epic;
    expect(back.leftOut).toEqual([]);
    expect(back.items[back.items.length - 1].by).toEqual(ana);
    expect(refusal(() => leave(back, sam, pullRequest(9))).problems[0].message).toBe("Pull request dashpay/platform#9 is not in this epic.");
  });

  it("should keep at most five hundred items, and never forget one a person took out", () => {
    let e = imported(1, 7005);
    for (let n = 1; n <= MAX_EPIC_ITEMS; n++) e = join(e, machine, issue(10_000 + n)).epic;
    expect(refusal(() => join(e, sam, issue(1))).problems[0].message).toBe("This epic already has 500 items. Take one out, or make another epic.");
    for (let n = 1; n <= MAX_EPIC_ITEMS; n++) e = leave(e, sam, issue(10_000 + n));
    expect(e.leftOut).toHaveLength(MAX_EPIC_LEFT_OUT);
    // One more cannot be remembered, so a person's taking it out is refused: none is forgotten to make room.
    const full = join(e, machine, issue(1)).epic;
    expect(refusal(() => leave(full, sam, issue(1))).problems).toEqual([
      {
        field: "item",
        message:
          "This epic already remembers 500 items that people took out of it, which is the most. It cannot remember one more, so the issue dashpay/platform#1 stays.",
      },
    ]);
    // The machine takes nothing out, so it is no way around that.
    expect(leaveSkipped(full, machine, issue(1))).not.toBeNull();
    expect(leave(full, machine, issue(1))).toBe(full);
    expect(full.leftOut).toContainEqual(issue(10_001));
  });

  it("should keep an issue in one epic, and let a person move it", () => {
    let epics = joinAmong([imported(1, 7005), imported(2, 7006)], "R-1", issue(7100), sam, 1, false, dec(18)).epics;
    for (const [by, move] of [
      [sam, false],
      [machine, false],
      [machine, true],
    ] as const) {
      const refused = refusal(() => joinAmong(epics, "R-2", issue(7100), by, 1, move, dec(19)));
      expect(refused.code).toBe("invalid_transition");
      expect(refused.problems.map((p) => p.field)).toEqual(["move"]);
      expect(refused.message).toBe(
        "Issue dashpay/platform#7100 is already in epic R-1. An issue or a pull request belongs to one epic. Move it here to take it out of R-1.",
      );
    }
    const moved = joinAmong(epics, "R-2", issue(7100), sam, 1, true, dec(19));
    expect(moved.movedFrom).toBe("R-1");
    epics = moved.epics;
    expect(epics[0]).toMatchObject({ items: [], leftOut: [issue(7100)], version: 3 });
    expect(hasItem(epics[1], issue(7100))).toBe(true);
    expect(holderOf(epics, issue(7100), "R-1")?.id).toBe("R-2");
    // A decision may be in several epics.
    const both = joinAmong(joinAmong(epics, "R-1", decision, sam, 3, false, dec(19)).epics, "R-2", decision, sam, 2, false, dec(19));
    expect(both.movedFrom).toBeNull();
    expect(holderOf(both.epics, decision, "R-1")).toBeNull();
    expect(refusal(() => joinAmong(epics, "R-9", issue(1), sam, 1, false, dec(19)))).toMatchObject({ code: "not_found", message: "There is no epic R-9." });
    // The wrong version of the epic it is moved to: nothing moves.
    expect(refusal(() => joinAmong(epics, "R-1", issue(7100), sam, 9, true, dec(19))).code).toBe("version_conflict");
    expect(anchoredTo(epics, { repo: "DashPay/Platform", number: 7006 }, null)?.id).toBe("R-2");
    expect(anchoredTo(epics, { repo: REPO, number: 7006 }, "R-2")).toBeNull();
  });
});

describe("what an app saw on GitHub", () => {
  it("should note it without raising the version, and keep the time the same sight was first seen", () => {
    const e = imported(1, 7005);
    const again = seeIssue(e, seen(7005, "Epic: post-quantum identity keys", true, { observedAt: at(20) }));
    expect(again).toEqual({ epic: e, changed: false });
    const progress = seen(7005, "Epic: PQ keys", true, { subIssues: { total: 8, done: 5 }, observedAt: at(21) });
    const noted = seeIssue(e, progress);
    expect(noted.changed).toBe(true);
    // The epic's own title stays: once made, it is its own record.
    expect(noted.epic).toMatchObject({ title: "Epic: post-quantum identity keys", version: 1, updatedAt: at(17), observed: progress });
    // An older sight is ignored.
    expect(seeIssue(noted.epic, seen(7005, "Old", true, { observedAt: at(18) })).changed).toBe(false);
  });

  it("should keep an epic open when its issue closes on GitHub: only a person closes one", () => {
    const closed = (day: number) => seen(7005, "Epic: post-quantum identity keys", false, { observedAt: at(day) });
    const noted = seeIssue(imported(1, 7005), closed(20));
    expect(noted.changed).toBe(true);
    expect(noted.epic).toMatchObject({ state: { state: "open" }, version: 1, observed: { open: false } });
    expect(seeIssue(noted.epic, closed(21)).changed).toBe(false);
  });

  it("should note what an app saw of an item, never raising the version or closing the epic", () => {
    let e = imported(1, 7005);
    for (const item of [issue(7100), pullRequest(6101)]) e = join(e, machine, item, 17).epic;
    const open = sighting("Hybrid signer", "open", 18);
    const first = seeItem(e, pullRequest(6101), open);
    expect(first.changed).toBe(true);
    expect(first.epic.items[1].seen).toEqual(open);
    expect(first.epic.version).toBe(e.version);
    expect(seeItem(first.epic, pullRequest(6101), { ...open, observedAt: at(20) }).changed).toBe(false);
    const merged = sighting("Hybrid signer", "merged", 21);
    const later = seeItem(first.epic, pullRequest(6101), merged).epic;
    expect(seeItem(later, pullRequest(6101), open).changed).toBe(false);
    const all = seeItem(later, issue(7100), sighting("Signer", "completed", 21)).epic;
    expect(all.state).toEqual({ state: "open" });
    expect(seeItem(all, issue(9999), open).changed).toBe(false);
    expect(seeItem(all, { kind: "decision", decision: "D-5" }, open).changed).toBe(false);
  });

  it("should carry what was seen of an item when a person moves it", () => {
    let epics = [imported(1, 7005), imported(2, 7006)];
    epics = joinAmong(epics, "R-1", pullRequest(6101), sam, 1, false, dec(18)).epics;
    const merged = sighting("Hybrid signer", "merged", 19);
    epics = [seeItem(epics[0], pullRequest(6101), merged).epic, epics[1]];
    epics = joinAmong(epics, "R-2", pullRequest(6101), sam, 1, true, dec(20)).epics;
    expect(epics[1].items[0].seen).toEqual(merged);
  });

  it("should name every problem of a report of items", () => {
    const report = (item: EpicItem, state: GithubState) => ({
      item,
      title: " Hybrid signer ",
      state,
      closedAt: state === "open" ? null : at(19),
      observedAt: at(20),
    });
    expect(itemReportProblems([report(issue(7100), "notPlanned"), report(pullRequest(6101), "merged")])).toEqual([]);
    const fields = itemReportProblems([
      report(issue(0), "open"),
      report(issue(7100), "merged"),
      { ...report(issue(7101), "open"), title: " " },
      { ...report(pullRequest(6102), "open"), closedAt: at(19) },
      report({ kind: "decision", decision: "D-5" }, "open"),
      report(issue(7100), "completed"),
    ]).map((p) => p.field);
    expect(fields).toEqual(["items[0].item.number", "items[1].state", "items[2].title", "items[3].closedAt", "items[4].item", "items[5]"]);
  });

  it("should clean an item's title as core does: one line, no control, hidden or backtick character, cut", () => {
    const report = (title: string) => ({ item: issue(7102), title, state: "open" as const, closedAt: null, observedAt: at(20) });
    expect(reportSighting(report(" Hybrid signer ")).title).toBe("Hybrid signer");
    expect(reportSighting(report("\u001b[31mHybrid\u200b `signer`\n\tfor keys\u0007")).title).toBe("[31mHybrid signer for keys");
    expect([...reportSighting(report("é".repeat(310))).title]).toHaveLength(300);
    expect(itemReportProblems([report("é".repeat(310))])).toEqual([]);
    expect(itemReportProblems([report("\u001b\u0007\n")]).map((p) => p.field)).toEqual(["items[0].title"]);
  });

  it("should keep a sight from a clock that runs ahead as seen no later than now", () => {
    const fast = sighting("Hybrid signer", "open", 19);
    expect(noLaterThan({ ...fast, observedAt: new Date(Date.UTC(2027, 11, 19, 12)).toISOString() }, dec(19)).observedAt).toBe(at(19));
    expect(noLaterThan(fast, dec(20))).toEqual(fast);
    let e = join(epic(1), sam, pullRequest(6101)).epic;
    e = seeItem(e, pullRequest(6101), noLaterThan({ ...fast, observedAt: at(400) }, dec(19))).epic;
    const merged = seeItem(e, pullRequest(6101), sighting("Hybrid signer", "merged", 20));
    expect(merged.changed).toBe(true);
    expect(merged.epic.items[0].seen?.state).toBe("merged");
  });
});

describe("areas and progress", () => {
  it("should guess the area of a project from core's one table", () => {
    expect(areaOfProject("dashpay/dash")).toBe("core");
    expect(areaOfProject("DashPay/Rust-DashCore")).toBe("core");
    expect(areaOfProject("dashpay/dashwallet-ios")).toBe("mobile");
    expect(areaOfProject("dashpay/dash-wallet")).toBe("mobile");
    expect(areaOfProject("dashpay/dashj")).toBe("mobile");
    expect(areaOfProject("dashpay/platform")).toBe("platform");
    expect(areaOfProject(null)).toBe("platform");
    const set = change(epic(1), sam, 18, [{ field: "areas", value: ["core", "mobile", "core"] }]).epic;
    expect(set.areas).toEqual(["mobile", "core"]);
    expect(set.held.areas).toBe(true);
    expect(effectiveAreas(set)).toEqual({ areas: ["mobile", "core"], guessed: false });
    expect(effectiveAreas(epic(2))).toEqual({ areas: ["platform"], guessed: true });
    // The machine may set them while nobody holds them, and holds nothing.
    const byMachine = change(epic(3), machine, 18, [{ field: "areas", value: ["platform"] }]);
    expect(byMachine.epic.held.areas).toBe(false);
    expect(change(set, machine, 19, [{ field: "areas", value: ["platform"] }]).skipped).toEqual([
      { field: "areas", reason: "A person set the areas by hand, so it is not changed automatically." },
    ]);
  });

  it("should say where each item stands and count them, by GitHub and by the register", () => {
    let e = epic(1);
    for (const item of [issue(1), issue(2), issue(3), pullRequest(4), pullRequest(5), pullRequest(6)]) e = join(e, sam, item).epic;
    for (const item of [
      { kind: "decision", decision: "D-1" },
      { kind: "decision", decision: "D-2" },
      { kind: "decision", decision: "D-3" },
      { kind: "decision", decision: "D-9" },
    ] as EpicItem[]) {
      e = join(e, sam, item).epic;
    }
    e = seeItem(e, issue(1), sighting("Done", "completed", 19)).epic;
    e = seeItem(e, issue(2), sighting("Not planned", "notPlanned", 19)).epic;
    e = seeItem(e, pullRequest(4), sighting("Merged", "merged", 19)).epic;
    e = seeItem(e, pullRequest(5), sighting("Closed", "closed", 19)).epic;
    e = seeItem(e, pullRequest(6), sighting("Open", "open", 19)).epic;
    const needsYou = mockData(dec(17)).decisions.find((d) => d.status.state === "needsYou")!;
    const waiting = (id: string, _anchor: null): Decision => ({ ...needsYou, id, links: [] });
    const decisions = [
      { ...waiting("D-1", null), status: { state: "done" }, outcome: { answer: { kind: "other", text: "x" }, note: null, decidedBy: "sam", decidedAt: at(19) } },
      waiting("D-2", null),
      { ...waiting("D-3", null), status: { state: "withdrawn" } },
    ] as Decision[];
    const world = { decisions, questions: [], expectations: [] };
    const states = itemStatesOf(e, world);
    expect(states.map((s) => s.state)).toEqual(["done", "dropped", "unseen", "done", "dropped", "open", "done", "open", "dropped", "unseen"]);
    expect(states[0].at).toBe(at(19));
    expect(states[6].at).toBe(at(19));
    const view = epicViewOf(e, world, dec(20));
    expect(view.progress.all).toEqual({ done: 3, open: 2, dropped: 3, unseen: 2 });
    expect(view.progress.pullRequests).toEqual({ done: 1, open: 1, dropped: 1, unseen: 0 });
    expect(view.areas).toEqual(["platform"]);
    expect(view.areasGuessed).toBe(true);
  });
});

describe("what is in an epic's way", () => {
  const data = mockData(dec(17));
  const waiting = (id: string, anchor: number | null): Decision => ({
    ...data.decisions.find((d) => d.status.state === "needsYou")!,
    id,
    links:
      anchor == null
        ? []
        : [{ id: "1", target: { kind: "epic", repo: REPO, number: anchor, release: false, nextStep: false }, direction: "blocks", onChoice: [], addedBy: "sam" }],
  });
  const asked = (number: number, anchor: number | null): Question =>
    questionFromFiling(
      {
        question: "Are we using ML-DSA-44 for voting keys?",
        context: "",
        askedOf: { kind: "person", login: "petra" },
        choices: ["Yes", "No"],
        project: null,
        blocks: anchor == null ? [] : [{ kind: "epic", repo: REPO, number: anchor }],
        threads: [],
      },
      `Q-${number}`,
      "sam",
      { team: null },
      dec(17),
    );
  const expected = (number: number, anchor: number | null, due: string): Expectation =>
    fromFiling(
      {
        what: "Post-quantum identity registration is complete on iOS.",
        why: "",
        expectedOf: { kind: "person", login: "bruno" },
        due,
        parent: null,
        project: null,
        about: anchor == null ? [] : [{ kind: "epic", repo: REPO, number: anchor }],
      },
      `E-${number}`,
      "sam",
      { parent: null, team: null },
      dec(17),
    );

  it("should find what names the epic's GitHub issue, and what was joined to it", () => {
    const anchored = imported(1, 7005);
    const decisions = [waiting("D-1", 7005), waiting("D-2", 7006), waiting("D-3", null)];
    const questions = [asked(1, 7005), asked(2, null)];
    const expectations = [expected(1, 7006, "2027-01-15"), expected(2, 7005, "2027-01-15")];
    expect(inTheWay(anchored, decisions, questions, expectations)).toEqual({ decisions: ["D-1"], questions: ["Q-1"], expectations: ["E-2"] });
    // An epic with no GitHub issue: only what is joined can be in its way.
    let byHand = epic(2);
    for (const item of [
      { kind: "decision", decision: "D-3" },
      { kind: "question", question: "Q-2" },
      { kind: "expectation", expectation: "E-1" },
    ] as EpicItem[]) {
      byHand = join(byHand, sam, item).epic;
    }
    expect(inTheWay(byHand, decisions, questions, expectations)).toEqual({ decisions: ["D-3"], questions: ["Q-2"], expectations: ["E-1"] });
    // Both ways at once is still once.
    expect(inTheWay(join(anchored, sam, { kind: "decision", decision: "D-1" }).epic, decisions, [], []).decisions).toEqual(["D-1"]);
  });

  it("should leave out what is no longer open, what only waits on the epic, and every restricted decision", () => {
    const e = imported(1, 7005);
    const decided: Decision = { ...waiting("D-1", 7005), status: { state: "done" } as Decision["status"] };
    const answered = applyQuestionMove(asked(1, 7005), { move: "answer", choice: 0, text: null }, "petra", 1, dec(18));
    const declined = applyMove(
      expected(1, 7005, "2027-01-15"),
      { move: "decline", reason: "Not this quarter." },
      "bruno",
      1,
      { cause: null, decisionExists: false },
      dec(18),
    );
    expect(inTheWay(e, [decided], [answered], [declined])).toEqual({ decisions: [], questions: [], expectations: [] });
    const waitsOnIt: Decision = { ...waiting("D-2", 7005), links: waiting("D-2", 7005).links.map((l) => ({ ...l, direction: "blockedBy" as const })) };
    const anIssue: Decision = { ...waiting("D-3", null), links: [{ id: "1", target: { kind: "issue", repo: REPO, number: 7005 }, direction: "blocks", onChoice: [], addedBy: "sam" }] };
    expect(inTheWay(e, [waitsOnIt, anIssue, waiting("L-1", 7005)], [], []).decisions).toEqual([]);
  });

  it("should count what belongs to it, and the expectations in its way that are late", () => {
    let e = imported(1, 7005);
    for (const item of [issue(7100), issue(7101), pullRequest(6101)]) e = join(e, machine, item, 17).epic;
    const agree = (x: Expectation) => applyMove(x, { move: "agree" }, "bruno", 1, { cause: null, decisionExists: false }, dec(18));
    const world = {
      decisions: [waiting("D-1", 7005)],
      questions: [asked(1, 7005)],
      expectations: [agree(expected(1, 7005, "2026-12-20")), agree(expected(2, 7005, "2027-03-01")), expected(3, null, "2026-12-20")],
    };
    const view = epicViewOf(e, world, dec(22));
    expect(view.inTheWay).toEqual({ decisions: ["D-1"], questions: ["Q-1"], expectations: ["E-1", "E-2"] });
    expect(view.lateExpectations).toBe(1);
    expect(view.counts).toEqual({ issues: 2, pullRequests: 1 });
    expect(epicViewOf(e, world, dec(19)).lateExpectations).toBe(0);
  });
});

describe("the roadmap's layout", () => {
  const put = (name: string, title: string): Category => putCategory(null, name, title, null, sam, dec(17));
  const made = (number: number, title: string, category: string | null): Epic => epicFromNew({ title, category }, `R-${number}`, sam, dec(17));
  const done = (e: Epic) => change(e, sam, 18, [{ field: "state", value: "done" }]).epic;
  const world = { decisions: [], questions: [], expectations: [] };
  const titles = (views: { epic: Epic }[]) => views.map((v) => v.epic.title);

  it("should list categories by title, and inside each the open epics first, then by title", () => {
    const categories = [put("wallet", "wallet"), put("pqai", "PQAI"), put("core", "Core")];
    const epics = [
      made(1, "segwit", "pqai"),
      done(made(2, "Addresses", "pqai")),
      made(3, "Voting keys", "pqai"),
      made(4, "Backups", "wallet"),
      made(5, "Zebra", null),
      made(6, "apple", null),
      made(8, "apple", null),
      // A category the register no longer has.
      made(7, "Orphan", "gone"),
    ];
    const all = roadmapViewOf(categories, epics, "all", world, dec(19));
    // Each part adds up every epic, whatever the list shows.
    const pqai = roadmapViewOf(categories, epics, "open", world, dec(19)).categories[1];
    expect(pqai.rollup.epics).toEqual({ done: 1, open: 2, dropped: 0 });
    expect(pqai.rollup.emptyOpenEpics).toBe(2);
    expect(pqai.rollup.areas).toEqual(["platform"]);
    expect(all.categories.map((c) => c.category.name)).toEqual(["core", "pqai", "wallet"]);
    expect(all.categories[0].epics).toEqual([]);
    expect(titles(all.categories[1].epics)).toEqual(["segwit", "Voting keys", "Addresses"]);
    expect(titles(all.uncategorized)).toEqual(["apple", "apple", "Orphan", "Zebra"]);
    expect(all.uncategorized[0].epic.id).toBe("R-6");
    expect(titles(roadmapViewOf(categories, epics, "open", world, dec(19)).categories[1].epics)).toEqual(["segwit", "Voting keys"]);
    const closed = roadmapViewOf(categories, epics, "closed", world, dec(19));
    expect(titles(closed.categories[1].epics)).toEqual(["Addresses"]);
    expect(closed.uncategorized).toEqual([]);
    // Every category is listed, with or without epics.
    expect(closed.categories).toHaveLength(3);
  });

  it("should list only the epics in an area, and only the categories that have one", () => {
    const categories = [put("wallet", "Wallet"), put("pqai", "PQAI")];
    const mobile = change(made(1, "Wallet keys", "pqai"), sam, 18, [{ field: "areas", value: ["mobile"] }]).epic;
    const guessed = change(made(2, "Backups", "wallet"), sam, 18, [{ field: "project", value: "dashpay/dash-wallet" }]).epic;
    const epics = [mobile, guessed, made(3, "Segwit", "pqai"), made(4, "Loose", null)];
    const view = roadmapViewOf(categories, epics, "open", world, dec(19), null, "mobile");
    expect(view.categories.map((c) => c.category.name)).toEqual(["pqai", "wallet"]);
    expect(titles(view.categories[0].epics)).toEqual(["Wallet keys"]);
    expect(view.categories[0].rollup.epics.open).toBe(1);
    expect(view.uncategorized).toEqual([]);
    expect(view.uncategorizedRollup.epics).toEqual({ done: 0, open: 0, dropped: 0 });
    const core = roadmapViewOf(categories, epics, "open", world, dec(19), null, "core");
    expect(core.categories).toEqual([]);
  });

  it("should count a decision in two epics of one category once", () => {
    const needsYou = mockData(dec(17)).decisions.find((d) => d.status.state === "needsYou")!;
    const answered = {
      ...needsYou,
      id: "D-1",
      links: [],
      status: { state: "done" },
      outcome: { answer: { kind: "other", text: "x" }, note: null, decidedBy: "sam", decidedAt: at(18) },
    } as Decision;
    const tie = (e: Epic) => join(e, sam, { kind: "decision", decision: "D-1" }).epic;
    const epics = [tie(made(1, "Segwit", "pqai")), tie(made(2, "Addresses", "pqai"))];
    const view = roadmapViewOf([put("pqai", "PQAI")], epics, "all", { decisions: [answered], questions: [], expectations: [] }, dec(19));
    expect(view.categories[0].rollup.items).toEqual({ done: 1, open: 0, dropped: 0, unseen: 0 });
    // Each epic still counts it as its own.
    expect(view.categories[0].epics.map((v) => v.progress.all.done)).toEqual([1, 1]);
  });
});

describe("core's fixture", () => {
  it("should come out as core's fixture shows it when its example is replayed change by change", () => {
    let e = epicFromIssue({ repo: REPO, number: 7012 }, seen(7012, "Epic: post-quantum identity keys", true), "R-3", dec(17));
    const first = change(e, machine, 17, [
      { field: "category", value: "pqai" },
      { field: "summary", value: "Identity keys that stay safe against a quantum computer." },
      { field: "areas", value: ["platform"] },
    ]);
    expect(first.skipped).toEqual([]);
    e = first.epic;
    for (const item of [issue(7100), issue(7101), pullRequest(6101)]) e = join(e, machine, item, 17).epic;
    e = change(e, sam, 18, [
      { field: "title", value: "Post-quantum identity keys" },
      { field: "areas", value: ["platform", "mobile"] },
      { field: "release", value: "Platform v5.2.0" },
    ]).epic;
    for (const item of [
      { kind: "decision", decision: "D-15" },
      { kind: "question", question: "Q-3" },
      { kind: "expectation", expectation: "E-7" },
    ] as EpicItem[]) {
      e = join(e, sam, item, 18).epic;
    }
    e = leave(e, sam, issue(7101), 18);
    // The machine comes back: what Sam set by hand stays.
    expect(change(e, machine, 19, [{ field: "title", value: "PQ keys" }]).skipped).toHaveLength(1);
    expect(join(e, machine, issue(7101), 19).skipped).not.toBeNull();
    e = seeItem(e, pullRequest(6101), sighting("Hybrid signer for identity keys", "merged", 19)).epic;
    e = seeItem(e, issue(7100), sighting("Key rotation for identity keys", "completed", 19)).epic;
    e = seeIssue(e, seen(7012, "Epic: post-quantum identity keys", false, { subIssues: { total: 8, done: 6 }, observedAt: at(19) })).epic;
    // Seen closed on GitHub: still open. Only Sam closes it.
    expect(e.state).toEqual({ state: "open" });
    e = change(e, sam, 20, [{ field: "state", value: "done" }]).epic;

    // Core writes whole seconds without a fraction; a JavaScript date writes `.000`.
    const core = JSON.parse(JSON.stringify(fixture).replace(/(\d\d:\d\d:\d\d)Z/g, "$1.000Z")) as Epic;
    expect(e).toEqual(core);
    // Field for field, in core's order.
    expect(Object.keys(e)).toEqual(Object.keys(fixture));
    expect(Object.keys(e.items[0])).toEqual(Object.keys(fixture.items[0]));
    expect(Object.keys(e.items[0].seen!)).toEqual(Object.keys(fixture.items[0].seen!));
    expect(Object.keys(e.held)).toEqual(Object.keys(fixture.held));
    expect(Object.keys(e.observed!)).toEqual(Object.keys(fixture.observed));
  });
});

describe("core's fixture of a read with each part's detail", () => {
  const records = detailFixture as unknown as {
    now: string;
    viewer: string;
    categories: Category[];
    epics: Epic[];
    decisions: Decision[];
    questions: Question[];
    expectations: Expectation[];
    query: ReadRoadmapQuery;
    view: RoadmapView;
  };
  const world = { decisions: records.decisions, questions: records.questions, expectations: records.expectations };
  const read = (detailFor: string | null) =>
    roadmapViewOf(
      records.categories,
      records.epics,
      records.query.show ?? "open",
      world,
      Date.parse(records.now),
      null,
      records.query.area ?? null,
      detailFor,
      records.query.releases ? { category: records.query.category ?? null } : null,
    );

  it("should lay the roadmap out, with what each part has done and has left, exactly as core writes it", () => {
    expect(read(records.viewer)).toEqual(records.view);
  });

  it("should send no detail when the read does not ask for it", () => {
    const plain = read(null);
    expect(plain.categories.every((part) => part.detail === undefined)).toBe(true);
    expect("uncategorizedDetail" in plain).toBe(false);
  });

  it("should list a decision or question in several epics of a part once, under the first that lists it", () => {
    const [keys, , hybrid] = records.epics;
    const by = { kind: "person" as const, login: "sam" };
    let shared = joinItem(hybrid, { kind: "question", question: "Q-1" }, by, hybrid.version, Date.parse(records.now)).epic;
    shared = joinItem(shared, { kind: "decision", decision: "D-1" }, by, shared.version, Date.parse(records.now)).epic;
    const detail = partDetailOf([keys, shared], { decisions: [], questions: [], expectations: [] }, world, records.viewer);
    expect(detail.done.filter((entry) => entry.item.kind === "question").map((entry) => entry.epic)).toEqual(["R-1"]);
    expect(detail.left.filter((entry) => entry.item.kind === "decision").map((entry) => entry.epic)).toEqual(["R-1"]);
  });

  it("should say a part is the viewer's only when they decide an open decision in its way", () => {
    const pqai = records.view.categories[0];
    const epics = records.epics.filter((epic) => epic.category === "pqai");
    expect(partDetailOf(epics, pqai.rollup.inTheWay, world, "SAM").yours).toBe(true);
    expect(partDetailOf(epics, pqai.rollup.inTheWay, world, "petra").yours).toBe(false);
  });
});

describe("versions", () => {
  it("should name a project as core's table does, keep a version tidy, and guess one from a milestone", () => {
    expect(releaseLabel("dashpay/platform")).toBe("Platform");
    expect(releaseLabel("DashPay/Dash")).toBe("Core");
    expect(releaseLabel("dashpay/dash-evo-tool")).toBe("Dash Evo Tool");
    expect(releaseLabel("dashpay/grovedb")).toBe("GroveDB");
    expect(releaseLabel("dashpay/dashj")).toBe("dashj");
    expect(cleanRelease("  Platform   v5.2.0 ")).toBe("Platform v5.2.0");
    expect(cleanRelease(" \t ")).toBeNull();
    expect(guessRelease("dashpay/platform", "v5.2.0")).toBe("Platform v5.2.0");
    expect(guessRelease("dashpay/dash", " v24 ")).toBe("Core v24");
    expect(guessRelease("dashpay/platform", "platform v6")).toBe("platform v6");
    expect(guessRelease("dashpay/platform", "  ")).toBeNull();
  });

  it("should order versions by their words and their numbers as numbers, as core does", () => {
    const releases = ["Platform v5.10.0", "platform v5.9.0", "Core v24", "Platform v6.0.0", "Core v9", "Platform v5.2.0"];
    expect([...releases].sort(releaseOrder)).toEqual(["Core v9", "Core v24", "Platform v5.2.0", "platform v5.9.0", "Platform v5.10.0", "Platform v6.0.0"]);
    expect(releaseOrder("core v1", "Core v1")).toBeGreaterThan(0);
    expect(releaseOrder("Core v1", "Core v1")).toBe(0);
  });

  it("should hold the version a person sets, skip the machine's, and guess it from the milestone otherwise", () => {
    let e = imported(1, 7005);
    expect(effectiveRelease(e)).toEqual({ release: "Platform v5.2", guessed: true });
    e = change(e, sam, 18, [{ field: "release", value: "  Platform   v5.3.0 " }]).epic;
    expect(e.release).toBe("Platform v5.3.0");
    expect(e.held.release).toBe(true);
    expect(effectiveRelease(e)).toEqual({ release: "Platform v5.3.0", guessed: false });
    expect(change(e, machine, 19, [{ field: "release", value: "Platform v6" }]).skipped).toEqual([
      { field: "release", reason: "A person set the version by hand, so it is not changed automatically." },
    ]);
    expect(refusal(() => change(e, sam, 20, [{ field: "release", value: "v".repeat(61) }])).problems[0].field).toBe("release");
    // Nothing but spaces is none: guessed from the milestone again, and still held.
    e = change(e, ana, 21, [{ field: "release", value: "  " }]).epic;
    expect(e.release).toBeNull();
    expect(e.held.release).toBe(true);
    expect(effectiveRelease(e)).toEqual({ release: "Platform v5.2", guessed: true });
    // No GitHub issue: no version at all.
    expect(effectiveRelease(epic(2))).toEqual({ release: null, guessed: false });
    expect(epicFromNew({ title: "Keys", release: " Core  v24 " }, "R-3", sam, dec(17))).toMatchObject({ release: "Core v24", held: { release: true } });
    expect(epicFromNew({ title: "Keys", release: "Core v24" }, "R-3", machine, dec(17)).held.release).toBe(false);
  });

  it("should say how far an epic has got as core's percent_done does", () => {
    const tally = (done: number, open: number, dropped: number, unseen: number) => ({ done, open, dropped, unseen });
    expect(percentDone("done", tally(0, 3, 0, 0))).toBe(100);
    expect(percentDone("dropped", tally(3, 0, 0, 0))).toBeNull();
    expect(percentDone("open", tally(1, 1, 0, 2))).toBe(25);
    expect(percentDone("open", tally(1, 0, 5, 0))).toBe(100);
    expect(percentDone("open", tally(199, 1, 0, 0))).toBe(99);
    expect(percentDone("open", tally(0, 0, 2, 0))).toBeNull();
  });

  it("should list an epic's tasks with what is left first, then what is done, newest first, then what was dropped", () => {
    let e = epic(1);
    for (const item of [pullRequest(6101), issue(7101), issue(7102), { kind: "decision", decision: "D-1" } as EpicItem, pullRequest(6102), issue(7103)]) e = join(e, sam, item).epic;
    const saw = (item: EpicItem, title: string, state: GithubState, closed: number | null) =>
      (e = seeItem(e, item, { title, state, closedAt: closed == null ? null : at(closed), observedAt: at(20) }).epic);
    saw(pullRequest(6101), "Hybrid signer", "merged", 14);
    saw(issue(7101), "Key registry", "completed", 19);
    saw(issue(7102), "Wallet migration", "open", null);
    saw(pullRequest(6102), "A dead end", "closed", 15);
    const world = { decisions: [], questions: [], expectations: [] };
    const tasks = tasksOf(e, world);
    expect(tasks.map((task) => [describeItem(task.item), task.state])).toEqual([
      [describeItem(issue(7102)), "open"],
      ["decision D-1", "unseen"],
      [describeItem(issue(7103)), "unseen"],
      [describeItem(issue(7101)), "done"],
      [describeItem(pullRequest(6101)), "done"],
      [describeItem(pullRequest(6102)), "dropped"],
    ]);
    expect(tasks[0]).toMatchObject({ epic: "R-1", title: "Wallet migration", at: null });
    expect(tasks[2].title).toBeNull();
    expect(tasks[3].at).toBe(at(19));
    // 2 done of the 5 that count.
    expect(epicViewOf(e, world, dec(20)).percent).toBe(40);
  });

  it("should lay epics out by version as core's ReleaseView does, whatever is listed", () => {
    const world = { decisions: [], questions: [], expectations: [] };
    const planned = (number: number, title: string, release: string | null, done = false) => {
      let e = epicFromNew({ title, release }, `R-${number}`, sam, dec(17));
      if (done) e = change(e, sam, 18, [{ field: "state", value: "done" }]).epic;
      return epicViewOf(e, world, dec(20));
    };
    // Already in the order epics are listed in: open first, then by title.
    const views = [planned(2, "Alpha", "platform v5.10.0"), planned(3, "Keys", "Platform v5.9.0"), planned(5, "Loose", null), planned(1, "Zeta", "Platform v5.10.0"), planned(4, "Old", "Platform v5.1.0", true)];
    const all = releasesOf(views, "all", world);
    expect(all.map((view) => [view.release, view.epics])).toEqual([
      ["Platform v5.9.0", ["R-3"]],
      ["Platform v5.10.0", ["R-2", "R-1"]],
      ["Platform v5.1.0", ["R-4"]],
      [null, ["R-5"]],
    ]);
    expect(all[2].percent).toBe(100);
    expect(all[0].percent).toBe(0);
    // Only the open ones listed: the finished version is left out.
    expect(releasesOf(views, "open", world).map((view) => view.release)).toEqual(["Platform v5.9.0", "Platform v5.10.0", null]);
  });
});

describe("subMillisecondNanos", () => {
  it("should read the digits below the millisecond, as core's nanosecond order needs", () => {
    expect(subMillisecondNanos("2026-12-18T10:00:00.123456789Z")).toBe(456789);
    expect(subMillisecondNanos("2026-12-18T10:00:00.123457Z")).toBe(457000);
    expect(subMillisecondNanos("2026-12-18T10:00:00.5Z")).toBe(0);
    expect(subMillisecondNanos("2026-12-18T10:00:00Z")).toBe(0);
  });
});
