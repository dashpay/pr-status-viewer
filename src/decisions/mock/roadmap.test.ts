// The roadmap in the mock backend: the made-up data, and the calls of the
// contract over it, with core's refusals.
import { describe, expect, it, vi } from "vitest";
import { createMockDecisionsApi } from "./mockApi";
import { MOCK_VIEWER } from "./data";
import {
  MOCK_COMPUTER,
  MOCK_EPICS,
  MOCK_OFFERED,
  MOCK_SEEDED_OFFERED,
  MOCK_SEEDED_REPORT,
  MOCK_SEEDED_RUN_MS,
  MOCK_UNTRUSTED,
  mockGroupingReport,
  mockRoadmapData,
  type MockEpicIssueReport,
} from "./roadmap";
import { MOCK_GROUP_RUNNER_OFF, MOCK_GROUP_SWITCH_OFF } from "./mockApi";
import { applySteps, finishRun, inputOf, reportProblems, reportSteps, startRun } from "./groupingEngine";
import { epicNumber } from "./roadmapEngine";
import type { DecisionsChange, EpicItem, EpicView, NewEpic, RoadmapView } from "../types";

const NOW = Date.UTC(2026, 11, 17, 12);
const REPO = "dashpay/platform";

const mock = (options: Parameters<typeof createMockDecisionsApi>[0] = {}) => createMockDecisionsApi({ latencyMs: 0, now: NOW, ...options });

const everyEpic = (roadmap: RoadmapView): EpicView[] => [...roadmap.categories.flatMap((c) => c.epics), ...roadmap.uncategorized];
async function everything(api = mock()): Promise<Record<string, EpicView>> {
  return Object.fromEntries(everyEpic(await api.roadmap({ show: "all" })).map((v) => [v.epic.id, v]));
}
const issue = (number: number): EpicItem => ({ kind: "issue", repo: REPO, number });
const pullRequest = (number: number): EpicItem => ({ kind: "pullRequest", repo: REPO, number });
const fresh = (extra: Partial<NewEpic> = {}): NewEpic => ({ title: "Voting keys", ...extra });
const seen = (number: number, extra: Partial<MockEpicIssueReport> = {}): MockEpicIssueReport => ({
  repo: REPO,
  number,
  title: `Epic ${number}`,
  open: true,
  milestone: null,
  subIssues: null,
  url: `https://github.com/${REPO}/issues/${number}`,
  observedAt: new Date(NOW).toISOString(),
  ...extra,
});
const refusal = (pending: Promise<unknown>) => pending.then(() => expect.unreachable("it was not refused"), (e: unknown) => e);
const me = { kind: "person", login: MOCK_VIEWER };

describe("the made-up roadmap", () => {
  it("should hold three categories, one of them PQAI, in the order of their titles", async () => {
    const roadmap = await mock().roadmap({ show: "all" });
    expect(roadmap.categories.map((c) => [c.category.name, c.category.title])).toEqual([
      ["core-platform", "Core platform"],
      ["pqai", "PQAI"],
      ["wallets", "Wallets"],
    ]);
    expect(roadmap.categories[1].category.summary).toBe("Post-quantum cryptography and what the AI agents build.");
  });

  it("should hold eight epics: most imported, one grouped automatically, one made by hand, one done", async () => {
    const all = await everything();
    expect(Object.keys(all)).toHaveLength(8);
    const by = (kind: string) => Object.values(all).filter((v) => v.epic.madeBy.kind === kind).map((v) => v.epic.id);
    expect(by("import")).toHaveLength(6);
    expect(by("machine")).toEqual([MOCK_EPICS.segwit]);
    expect(by("person")).toEqual([MOCK_EPICS.backups]);
    expect(all[MOCK_EPICS.segwit].epic).toMatchObject({ title: "Segwit", category: "pqai", madeBy: { kind: "machine" }, anchor: null, observed: null });
    expect(all[MOCK_EPICS.backups].epic).toMatchObject({ madeBy: me, held: { title: true, summary: true, category: true } });
    expect(all[MOCK_EPICS.withdrawals].epic.state.state).toBe("done");
    // Every imported one has its GitHub issue and what was last seen of it.
    for (const id of by("import")) {
      expect(all[id].epic.anchor?.repo).toBe(REPO);
      expect(all[id].epic.observed?.url).toBe(`https://github.com/${REPO}/issues/${all[id].epic.anchor!.number}`);
    }
    // One is closed on GitHub and still open here: the viewer holds its state.
    expect(all[MOCK_EPICS.proofs].epic).toMatchObject({ state: { state: "open" }, held: { state: true }, observed: { open: false } });
  });

  it("should hold items of every kind", async () => {
    const all = await everything();
    const kinds = new Set(Object.values(all).flatMap((v) => v.epic.items.map((j) => j.item.kind)));
    expect([...kinds].sort()).toEqual(["decision", "expectation", "issue", "pullRequest", "question"]);
    expect(all[MOCK_EPICS.keys].counts).toEqual({ issues: 2, pullRequests: 2 });
    expect(all[MOCK_EPICS.keys].epic.items.map((j) => j.by.kind)).toEqual(["machine", "machine", "machine", "person", "person"]);
  });

  it("should work out what is in an epic's way from the mock's own decisions, questions and expectations", async () => {
    const api = mock();
    const all = await everything(api);
    // Through the GitHub issue: D-12 blocks it, Q-5 waits on it, E-1 is about it. D-15 was joined by hand.
    expect(all[MOCK_EPICS.keys].inTheWay).toEqual({ decisions: ["D-12", "D-15"], questions: ["Q-5"], expectations: ["E-1"] });
    // E-1 has a sub-expectation in trouble, so it stands at risk.
    expect(all[MOCK_EPICS.keys].lateExpectations).toBe(1);
    expect((await api.expectation("E-1")).standing).toBe("atRisk");
    expect(all[MOCK_EPICS.service].inTheWay).toEqual({ decisions: ["D-14"], questions: [], expectations: [] });
    // Only joined: this epic has no GitHub issue.
    expect(all[MOCK_EPICS.backups].inTheWay).toEqual({ decisions: [], questions: ["Q-1"], expectations: ["E-4"] });
    expect(all[MOCK_EPICS.segwit].inTheWay).toEqual({ decisions: [], questions: [], expectations: [] });
    // Each of them exists in the mock.
    for (const id of ["D-12", "D-14", "D-15"]) expect((await api.read(id)).decision.id).toBe(id);
    for (const id of ["Q-1", "Q-5"]) expect((await api.question(id)).question.id).toBe(id);
    for (const id of ["E-1", "E-4"]) expect((await api.expectation(id)).expectation.id).toBe(id);
  });

  it("should take a question out of an epic's way once it is answered", async () => {
    const api = mock();
    await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    expect((await api.epic(MOCK_EPICS.backups)).inTheWay.questions).toEqual([]);
  });

  it("should show the open epics unless asked for the closed ones, open ones first then by title", async () => {
    const api = mock();
    const open = await api.roadmap({});
    expect(open.categories.map((c) => c.epics.map((v) => v.epic.id))).toEqual([
      [MOCK_EPICS.proofs, MOCK_EPICS.service, MOCK_EPICS.tokens],
      [MOCK_EPICS.keys, MOCK_EPICS.segwit],
      [MOCK_EPICS.backups],
    ]);
    expect(open.uncategorized.map((v) => v.epic.id)).toEqual([MOCK_EPICS.migrations]);
    const closed = await api.roadmap({ show: "closed" });
    expect(everyEpic(closed).map((v) => v.epic.id)).toEqual([MOCK_EPICS.withdrawals]);
    // Every category is listed, with or without epics.
    expect(closed.categories).toHaveLength(3);
  });

  it("should start with nothing in the empty state", async () => {
    const roadmap = await mock({ state: "empty" }).roadmap({ show: "all" });
    expect(roadmap).toMatchObject({ categories: [], uncategorized: [], lastGrouping: null });
    expect(roadmap.uncategorizedRollup.epics).toEqual({ done: 0, open: 0, dropped: 0 });
  });
});

describe("the roadmap's calls", () => {
  it("should make an epic once per key, by the viewer, and refuse one core refuses with every problem", async () => {
    const api = mock();
    const made = await api.createEpic({ key: "ui-epic-0001", epic: fresh({ category: "pqai", project: REPO }) });
    expect(made.alreadyExisted).toBe(false);
    expect(made.epic.epic).toMatchObject({ id: "R-9", title: "Voting keys", category: "pqai", madeBy: me, state: { state: "open" }, version: 1 });
    const again = await api.createEpic({ key: "ui-epic-0001", epic: fresh({ title: "Something else" }) });
    expect(again).toMatchObject({ alreadyExisted: true, epic: { epic: { id: "R-9", title: "Voting keys" } } });
    expect(Object.keys(await everything(api))).toHaveLength(9);

    const bad = await refusal(api.createEpic({ key: "ui-epic-0002", epic: fresh({ title: " ", category: "nowhere", anchor: { repo: REPO, number: 7005 } }) }));
    expect(bad).toMatchObject({ code: "invalid_input" });
    expect((bad as { problems: { field: string; message: string }[] }).problems).toEqual([
      { field: "title", message: "The title is empty." },
      { field: "category", message: "There is no category named nowhere." },
      { field: "anchor", message: "Epic R-1 is already the GitHub issue dashpay/platform#7005." },
    ]);
    expect(await refusal(api.epic("R-99"))).toMatchObject({ code: "not_found", message: "There is no epic R-99." });
  });

  it("should change an epic at the version it was read, hold what the viewer sets, and keep one epic per GitHub issue", async () => {
    const api = mock();
    const before = (await api.epic(MOCK_EPICS.migrations)).epic;
    const changed = await api.updateEpic(before.id, {
      version: before.version,
      changes: [
        { field: "title", value: "Contract migrations" },
        { field: "category", value: "core-platform" },
        { field: "state", value: "dropped" },
      ],
    });
    expect(changed.skipped).toEqual([]);
    expect(changed.epic.epic).toMatchObject({ title: "Contract migrations", category: "core-platform", version: before.version + 1, state: { state: "dropped" } });
    expect(changed.epic.epic.held).toEqual({ title: true, summary: false, category: true, state: true, project: false, anchor: false, areas: false, release: false });
    // Against the version before: refused, with the version it has now.
    expect(await refusal(api.updateEpic(before.id, { version: before.version, changes: [{ field: "title", value: "Later" }] }))).toMatchObject({
      code: "version_conflict",
      currentVersion: before.version + 1,
    });
    const taken = await refusal(
      api.updateEpic(before.id, { version: before.version + 1, changes: [{ field: "anchor", value: { repo: "DashPay/Platform", number: 7005 } }] }),
    );
    expect(taken).toMatchObject({ code: "invalid_input", problems: [{ field: "anchor" }] });
    const missing = await refusal(api.updateEpic(before.id, { version: before.version + 1, changes: [{ field: "category", value: "nowhere" }] }));
    expect(missing).toMatchObject({ code: "invalid_input", problems: [{ field: "category", message: "There is no category named nowhere." }] });
  });

  it("should keep an issue in one epic, name the other in the refusal, and move it when asked", async () => {
    const api = mock();
    const segwit = (await api.epic(MOCK_EPICS.segwit)).epic;
    // #7101 belongs to the keys epic.
    const refused = await refusal(api.joinEpic(segwit.id, { version: segwit.version, item: issue(7101) }));
    expect(refused).toMatchObject({
      code: "invalid_transition",
      message: "Issue dashpay/platform#7101 is already in epic R-1. An issue or a pull request belongs to one epic. Move it here to take it out of R-1.",
      problems: [{ field: "move" }],
    });
    const moved = await api.joinEpic(segwit.id, { version: segwit.version, item: issue(7101), move: true });
    expect(moved).toMatchObject({ movedFrom: MOCK_EPICS.keys, skipped: null, epic: { counts: { issues: 3 } } });
    const keys = (await api.epic(MOCK_EPICS.keys)).epic;
    expect(keys.items.map((j) => j.item)).not.toContainEqual(issue(7101));
    // The epic it left remembers that a person took it out.
    expect(keys.leftOut).toEqual([issue(7101)]);
    // The machine's join there is skipped from then on.
    const again = await (await api.roadmapMock()).joinAsMachine(MOCK_EPICS.backups, issue(7101)).catch((e: unknown) => e);
    expect(again).toMatchObject({ code: "invalid_transition" });
    await api.leaveEpic(segwit.id, { version: segwit.version + 1, item: issue(7101) });
    expect(await (await api.roadmapMock()).joinAsMachine(MOCK_EPICS.keys, issue(7101))).toMatchObject({
      skipped: "A person took the issue dashpay/platform#7101 out of this epic, so it is not joined again automatically.",
    });
    // Twice in one epic is refused.
    expect(await refusal(api.joinEpic(segwit.id, { version: segwit.version + 2, item: issue(7130) }))).toMatchObject({
      code: "invalid_input",
      problems: [{ field: "item", message: "Issue dashpay/platform#7130 is already in this epic." }],
    });
  });

  it("should join only decisions, questions and expectations the register holds, and let one be in two epics", async () => {
    const api = mock();
    const segwit = (await api.epic(MOCK_EPICS.segwit)).epic;
    const tryJoin = (item: EpicItem) => refusal(api.joinEpic(segwit.id, { version: segwit.version, item }));
    expect(await tryJoin({ kind: "decision", decision: "D-999" })).toMatchObject({ problems: [{ field: "item", message: "There is no decision D-999." }] });
    expect(await tryJoin({ kind: "decision", decision: "L-3" })).toMatchObject({
      problems: [{ field: "item", message: "L-3 is a local decision, kept on one computer. Only a decision in the team's register can be named here." }],
    });
    expect(await tryJoin({ kind: "question", question: "Q-99" })).toMatchObject({ problems: [{ message: "There is no question Q-99." }] });
    expect(await tryJoin({ kind: "expectation", expectation: "E-99" })).toMatchObject({ problems: [{ message: "There is no expectation E-99." }] });
    // D-15 is in the keys epic already, and may be in this one too.
    const joined = await api.joinEpic(segwit.id, { version: segwit.version, item: { kind: "decision", decision: "D-15" } });
    expect(joined.movedFrom).toBeNull();
    expect(joined.epic.inTheWay.decisions).toEqual(["D-15"]);
    expect((await api.epic(MOCK_EPICS.keys)).inTheWay.decisions).toContain("D-15");
  });

  it("should take an item out and remember it, and forget that when the viewer joins it again", async () => {
    const api = mock();
    const segwit = (await api.epic(MOCK_EPICS.segwit)).epic;
    const left = await api.leaveEpic(segwit.id, { version: segwit.version, item: issue(7130) });
    expect(left.epic.leftOut).toEqual([issue(7130)]);
    expect(left.counts.issues).toBe(1);
    expect(await refusal(api.leaveEpic(segwit.id, { version: left.epic.version, item: issue(7130) }))).toMatchObject({
      code: "invalid_input",
      problems: [{ field: "item", message: "Issue dashpay/platform#7130 is not in this epic." }],
    });
    const back = await api.joinEpic(segwit.id, { version: left.epic.version, item: issue(7130) });
    expect(back.epic.epic.leftOut).toEqual([]);
    expect(back.epic.epic.items[back.epic.epic.items.length - 1].by).toEqual(me);
  });

  it("should make and edit a category, and free its epics when it is removed", async () => {
    const api = mock();
    const made = await api.putCategory("tools", { title: " Tools ", summary: "What the team builds with." });
    expect(made).toMatchObject({ name: "tools", title: "Tools", summary: "What the team builds with.", madeBy: me });
    const edited = await api.putCategory("pqai", { title: "Post-quantum and AI" });
    // Who made it stays, and so does when.
    expect(edited).toMatchObject({ title: "Post-quantum and AI", summary: null, madeBy: me });
    expect(await refusal(api.putCategory("tools", { title: " " }))).toMatchObject({ code: "invalid_input", problems: [{ field: "title" }] });
    expect(await refusal(api.putCategory("Not A Name", { title: "x" }))).toMatchObject({ code: "invalid_input" });

    // Removing refuses nothing: its epics are in no category after, and that is no longer held.
    await api.removeCategory("pqai");
    const roadmap = await api.roadmap({});
    expect(roadmap.categories.map((c) => c.category.name)).toEqual(["core-platform", "tools", "wallets"]);
    expect(roadmap.uncategorized.map((v) => v.epic.id)).toEqual([MOCK_EPICS.migrations, MOCK_EPICS.keys, MOCK_EPICS.segwit]);
    const keys = (await api.epic(MOCK_EPICS.keys)).epic;
    expect(keys).toMatchObject({ category: null, held: { category: false } });
    expect(await refusal(api.removeCategory("pqai"))).toMatchObject({ code: "not_found", message: "There is no category named pqai." });
  });

  it("should import each reported issue once, refresh what was seen after, and never change what a person holds", async () => {
    const api = mock();
    const roadmap = await api.roadmapMock();
    const first = await roadmap.reportEpicIssues([seen(7030, { title: "Epic: light clients" }), seen(7031, { open: false })]);
    expect(first).toEqual({ created: ["R-9", "R-10"], changed: [] });
    expect((await api.epic("R-9")).epic).toMatchObject({ title: "Epic: light clients", madeBy: { kind: "import" }, project: REPO, anchor: { number: 7030 }, state: { state: "open" } });
    expect((await api.epic("R-10")).epic.state.state).toBe("done");
    // The same again makes nothing and changes nothing.
    expect(await roadmap.reportEpicIssues([seen(7030, { title: "Epic: light clients" }), seen(7031, { open: false })])).toEqual({ created: [], changed: [] });

    // The viewer gives one a title of their own. The issue is renamed and closed on GitHub later.
    const mine = (await api.epic("R-9")).epic;
    await api.updateEpic("R-9", { version: mine.version, changes: [{ field: "title", value: "Light clients" }, { field: "state", value: "open" }] });
    const later = new Date(NOW + 3_600_000).toISOString();
    const after = await roadmap.reportEpicIssues([seen(7030, { title: "Epic: SPV", open: false, observedAt: later })]);
    expect(after).toEqual({ created: [], changed: ["R-9"] });
    expect((await api.epic("R-9")).epic).toMatchObject({ title: "Light clients", state: { state: "open" }, observed: { title: "Epic: SPV", open: false } });

    // An issue whose epic lost its GitHub issue is not imported again.
    const held = (await api.epic("R-10")).epic;
    await api.updateEpic("R-10", { version: held.version, changes: [{ field: "anchor", value: null }] });
    expect(await roadmap.reportEpicIssues([seen(7031, { open: false })])).toEqual({ created: [], changed: [] });

    const odd = await refusal(roadmap.reportEpicIssues([seen(7040, { url: "https://example.org/7040" }), seen(7040)]));
    expect(odd).toMatchObject({ code: "invalid_input" });
    expect((odd as { problems: { field: string }[] }).problems.map((p) => p.field)).toEqual(["issues[0].url", "issues[1]"]);
  });

  it("should note where the items of epics stand on GitHub, never closing an epic for it", async () => {
    const api = mock();
    const roadmap = await api.roadmapMock();
    const at = new Date(NOW).toISOString();
    const keys = await api.epic(MOCK_EPICS.keys);
    // 6034 is in the keys epic and not read yet; 9999 is in no epic.
    expect(keys.itemStates?.find((s) => s.item.kind === "pullRequest" && s.item.number === 6034)?.state).toBe("unseen");
    const report = await roadmap.reportEpicItems([
      { item: pullRequest(6034), title: " feat(identity): keys in the SDK ", state: "merged", closedAt: at, observedAt: at },
      { item: issue(9999), title: "Elsewhere", state: "open", closedAt: null, observedAt: at },
    ]);
    expect(report).toEqual({ changed: [MOCK_EPICS.keys] });
    const after = await api.epic(MOCK_EPICS.keys);
    expect(after.epic.version).toBe(keys.epic.version);
    expect(after.epic.state).toEqual({ state: "open" });
    const join = after.epic.items.find((j) => j.item.kind === "pullRequest" && j.item.number === 6034)!;
    expect(join.seen).toMatchObject({ title: "feat(identity): keys in the SDK", state: "merged" });
    expect(after.progress.all.done).toBe(keys.progress.all.done + 1);
    // The same again changes nothing; a state that kind cannot be in is refused whole.
    expect(await roadmap.reportEpicItems([{ item: pullRequest(6034), title: "feat(identity): keys in the SDK", state: "merged", closedAt: at, observedAt: at }])).toEqual({ changed: [] });
    const odd = await refusal(roadmap.reportEpicItems([{ item: issue(7102), title: "x", state: "merged", closedAt: at, observedAt: at }]));
    expect((odd as { problems: { field: string }[] }).problems.map((p) => p.field)).toEqual(["items[0].state"]);
  });

  it("should announce each change as one change of the roadmap, and a report only when a screen would show something new", async () => {
    const api = mock();
    const seenChanges: DecisionsChange[] = [];
    await api.onChange((change) => seenChanges.push(change));
    const count = () => seenChanges.filter((c) => c.subject === "roadmap").length;
    await api.putCategory("tools", { title: "Tools" });
    const made = await api.createEpic({ key: "ui-epic-0003", epic: fresh() });
    expect(count()).toBe(2);
    // A move changes two epics and is one change.
    await api.joinEpic(made.epic.epic.id, { version: 1, item: issue(7101), move: true });
    expect(count()).toBe(3);
    await api.leaveEpic(made.epic.epic.id, { version: 2, item: issue(7101) });
    await api.updateEpic(made.epic.epic.id, { version: 3, changes: [{ field: "state", value: "done" }] });
    await api.removeCategory("tools");
    expect(count()).toBe(6);
    // A refusal announces nothing.
    await refusal(api.updateEpic(made.epic.epic.id, { version: 1, changes: [{ field: "title", value: "Later" }] }));
    expect(count()).toBe(6);
    const roadmap = await api.roadmapMock();
    await roadmap.reportEpicIssues([seen(7050)]);
    expect(count()).toBe(7);
    await roadmap.reportEpicIssues([seen(7050)]);
    expect(count()).toBe(7);
    await roadmap.reportEpicIssues([seen(7050, { subIssues: { total: 2, done: 1 }, observedAt: new Date(NOW + 60_000).toISOString() })]);
    expect(count()).toBe(8);
    expect(seenChanges.every((c) => c.subject !== "roadmap" || Object.keys(c).sort().join() === "at,seq,subject")).toBe(true);
  });

  it("should answer nothing of the roadmap while the team's service is away or the viewer is signed out", async () => {
    for (const [state, code] of [
      ["unreachable", "unavailable"],
      ["signedOut", "unauthorized"],
    ] as const) {
      const api = mock({ state });
      expect(await refusal(api.roadmap({}))).toMatchObject({ code });
      expect(await refusal(api.epic(MOCK_EPICS.keys))).toMatchObject({ code });
      expect(await refusal(api.createEpic({ key: "ui-epic-0009", epic: fresh() }))).toMatchObject({ code });
      expect(await refusal(api.putCategory("tools", { title: "Tools" }))).toMatchObject({ code });
    }
  });

  it("should offer the roadmap on the web page too", async () => {
    const web = mock({ mode: "web" });
    expect(web.features.roadmap).toBe(true);
    expect((await web.roadmap({})).categories).toHaveLength(3);
  });
});

describe("the automatic grouping in the mock", () => {
  const HOUR = 3_600_000;
  /** A mock whose clock the test moves. */
  function clocked() {
    const clock = { now: NOW };
    const options = { latencyMs: 0 };
    Object.defineProperty(options, "now", { get: () => clock.now, enumerable: true });
    return { api: createMockDecisionsApi(options), clock };
  }
  const BOTH_ON = { enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: true, draftMeetings: false, answerWhatsLeft: false, runQa: false };

  it("should seed one finished run that is exactly what the rules give for its report", async () => {
    const data = mockRoadmapData(NOW, MOCK_VIEWER);
    expect(data.groupingRuns).toHaveLength(1);
    const seeded = data.groupingRuns![0];
    // The roadmap as it was before the run: everything made before Segwit.
    const segwit = data.epics.find((epic) => epic.id === MOCK_EPICS.segwit)!;
    const before = data.epics.filter((epic) => epicNumber(epic.id) < epicNumber(segwit.id)).map((epic) => ({ ...epic }));
    const input = inputOf(data.categories, before, MOCK_SEEDED_OFFERED, MOCK_UNTRUSTED);
    const finished = Date.parse(segwit.createdAt);
    const started = startRun("g_1", "lklimek", "dev_lklimek", "lklimek's Mac Studio", false, input, finished - MOCK_SEEDED_RUN_MS);
    const applied = applySteps(reportSteps(MOCK_SEEDED_REPORT, input), data.categories, before, epicNumber(segwit.id), MOCK_SEEDED_REPORT.leftAlone, finished);
    const replayed = finishRun(started, "dev_lklimek", applied.outcome, MOCK_SEEDED_REPORT.notes, seeded.thread!, seeded.model!, finished);
    expect(seeded).toEqual(replayed);
    // And the epic it made is the epic the data holds, before an app saw its items on GitHub.
    const unseen = { ...segwit, items: segwit.items.map(({ item, by, at }) => ({ item, by, at })) };
    expect(applied.epics[applied.epics.length - 1]).toEqual(unseen);
    expect(applied.outcome).toMatchObject({ epicsMade: [MOCK_EPICS.segwit], joined: 3, leftAlone: 2 });
  });

  it("should show the seeded run on the roadmap, with when the next may start", async () => {
    const last = (await mock().roadmap({})).lastGrouping!;
    expect(last).toMatchObject({
      id: "g_1",
      startedBy: "lklimek",
      computer: "lklimek's Mac Studio",
      requestedByPerson: false,
      candidates: 5,
      leftOutCount: 0,
      untrustedCount: MOCK_UNTRUSTED,
      // Four days old: a run may start by itself, and a person may ask.
      nextAllowedAt: null,
      nextByPersonAt: null,
    });
    expect(last.state).toMatchObject({ state: "done", outcome: { epicsMade: [MOCK_EPICS.segwit], joined: 3 } });
    // The web page shows it too.
    expect((await mock({ mode: "web" }).roadmap({})).lastGrouping?.id).toBe("g_1");
  });

  it("should refuse Group now on the web page and with either switch off, each with one plain sentence", async () => {
    await expect(refusal(mock({ mode: "web" }).groupRoadmapNow())).resolves.toMatchObject({
      code: "not_allowed",
      message: "Grouping the roadmap is only in the PR Status app.",
    });
    const api = mock();
    await expect(refusal(api.groupRoadmapNow())).resolves.toMatchObject({ code: "not_allowed", message: MOCK_GROUP_RUNNER_OFF });
    await api.setRunnerSettings({ ...BOTH_ON, groupRoadmap: false });
    await expect(refusal(api.groupRoadmapNow())).resolves.toMatchObject({ code: "not_allowed", message: MOCK_GROUP_SWITCH_OFF });
    await api.setRunnerSettings({ ...BOTH_ON, enabled: false });
    await expect(refusal(api.groupRoadmapNow())).resolves.toMatchObject({ code: "not_allowed", message: MOCK_GROUP_RUNNER_OFF });
    // Nothing was started.
    expect((await api.roadmap({})).lastGrouping?.id).toBe("g_1");
  });

  it("should start a run from Group now, apply the made-up report as the machine, and only add", async () => {
    const api = mock();
    const changes: DecisionsChange[] = [];
    await api.onChange((change) => changes.push(change));
    await api.setRunnerSettings(BOTH_ON);
    const before = await everything(api);
    await api.groupRoadmapNow();
    const running = (await api.roadmap({})).lastGrouping!;
    expect(running).toMatchObject({ id: "g_2", startedBy: MOCK_VIEWER, computer: MOCK_COMPUTER, requestedByPerson: true, state: { state: "running" } });
    // Nine of the twelve offered are in no epic yet.
    expect(running.candidates).toBe(9);
    expect(changes.filter((change) => change.subject === "roadmap")).toHaveLength(1);
    // One at a time.
    await expect(refusal(api.groupRoadmapNow())).resolves.toMatchObject({
      code: "invalid_transition",
      message: expect.stringMatching(/^This Mac is grouping the roadmap now, and holds that until /),
    });

    const done = await (await api.roadmapMock()).finishGrouping();
    expect(done.state).toMatchObject({
      state: "done",
      outcome: { categoriesMade: [], epicsMade: ["R-9"], joined: 7, categoriesSet: 0, areasSet: 1, leftAlone: 2, skipped: { held: 0, takenOut: 0, inAnotherEpic: 0 } },
      notes: "Three items about rotating identity keys made one new epic. The flaky test and the contributing guide fit no epic.",
    });
    expect(changes.filter((change) => change.subject === "roadmap")).toHaveLength(2);
    const after = await everything(api);
    expect(after["R-9"].epic).toMatchObject({ title: "Identity key rotation", category: "pqai", madeBy: { kind: "machine" }, project: REPO, anchor: null });
    expect(after["R-9"].epic.items.map((j) => j.by.kind)).toEqual(["machine", "machine", "machine"]);
    expect(Object.values(after["R-9"].epic.held)).toEqual([false, false, false, false, false, false, false, false]);
    // The token rules had no areas: the machine gave them Platform, and holds nothing.
    expect(before[MOCK_EPICS.tokens].epic.areas).toEqual([]);
    expect(after[MOCK_EPICS.tokens].epic.areas).toEqual(["platform"]);
    expect(after[MOCK_EPICS.tokens].epic.held.areas).toBe(false);
    // What was there says what it said, and holds what it held, with what it had still in its place.
    for (const [id, was] of Object.entries(before)) {
      const is = after[id].epic;
      for (const field of ["title", "summary", "category", "state", "anchor", "project", "madeBy", "held", "leftOut"] as const) {
        expect(is[field], `${id} ${field}`).toEqual(was.epic[field]);
      }
      // Only an epic with no areas gets some.
      if (was.epic.areas.length) expect(is.areas, `${id} areas`).toEqual(was.epic.areas);
      expect(is.items.slice(0, was.epic.items.length)).toEqual(was.epic.items);
    }
    expect(after[MOCK_EPICS.backups].epic.items.slice(-3).map((j) => j.by.kind)).toEqual(["machine", "machine", "machine"]);
    expect(after[MOCK_EPICS.tokens].epic.items.slice(-1)[0]).toMatchObject({ item: issue(7180), by: { kind: "machine" } });
    // The categories are as they were.
    expect((await api.roadmap({ show: "all" })).categories.map((c) => c.category.title)).toEqual(["Core platform", "PQAI", "Wallets"]);
  });

  it("should let a person ask again once the last run is an hour old, and say when until then", async () => {
    const { api, clock } = clocked();
    await api.setRunnerSettings(BOTH_ON);
    const roadmap = await api.roadmapMock();
    await api.groupRoadmapNow();
    clock.now += 10 * 60_000;
    await roadmap.finishGrouping();
    const view = (await api.roadmap({})).lastGrouping!;
    expect(view.nextByPersonAt).toBe(new Date(NOW + HOUR).toISOString());
    expect(view.nextAllowedAt).toBe(new Date(NOW + 20 * HOUR).toISOString());
    clock.now = NOW + 59 * 60_000;
    await expect(refusal(api.groupRoadmapNow())).resolves.toMatchObject({
      code: "invalid_transition",
      message: `The roadmap was last grouped at 2026-12-17 12:00:00 UTC. A person may ask for a grouping once the last one is an hour old. The next run may start at 2026-12-17 13:00:00 UTC.`,
    });
    // By itself it waits twenty hours, on whoever's computer.
    await expect(refusal(roadmap.groupElsewhere("lklimek", "lklimek's Mac Studio"))).resolves.toMatchObject({
      code: "invalid_transition",
      message: expect.stringContaining("It is grouped by itself at most once every 20 hours for the whole team."),
    });
    clock.now = NOW + HOUR;
    await api.groupRoadmapNow();
    // The second run finds less to do: what the first one joined is in an epic now.
    const second = await roadmap.finishGrouping();
    expect(second).toMatchObject({ id: "g_3", candidates: 2 });
    expect(second.state).toMatchObject({ state: "done", outcome: { epicsMade: [], joined: 0, leftAlone: 2 }, notes: "Nothing new belonged together. What fits no epic was left alone." });
    clock.now = NOW + HOUR + 20 * HOUR;
    expect((await roadmap.groupElsewhere("lklimek", "lklimek's Mac Studio")).startedBy).toBe("lklimek");
  });

  it("should never touch what a person holds or took out, and never move an item", async () => {
    const api = mock();
    await api.setRunnerSettings(BOTH_ON);
    const roadmap = await api.roadmapMock();
    await api.groupRoadmapNow();
    // While the thread works: the viewer joins 7170 to the keys epic, joins 7171 to backups and takes it out again,
    // and takes the tokens epic out of its category by hand.
    const keys = await api.epic(MOCK_EPICS.keys);
    await api.joinEpic(MOCK_EPICS.keys, { version: keys.epic.version, item: issue(7170) });
    const backups = await api.epic(MOCK_EPICS.backups);
    const joined = await api.joinEpic(MOCK_EPICS.backups, { version: backups.epic.version, item: issue(7171) });
    await api.leaveEpic(MOCK_EPICS.backups, { version: joined.epic.epic.version, item: issue(7171) });
    const done = await roadmap.finishGrouping({
      ...mockGroupingReport(inputOf([], [], MOCK_OFFERED.slice(3), 0), { backups: "R-6", tokens: "R-7" }),
      newEpics: [],
      joins: [
        { epic: MOCK_EPICS.backups, item: `${REPO}#7170` },
        { epic: MOCK_EPICS.backups, item: `${REPO}#7171` },
        { epic: MOCK_EPICS.backups, item: `${REPO}#6160` },
      ],
      categoriesSet: [{ epic: MOCK_EPICS.backups, category: "pqai" }],
      newCategories: [{ name: "pqai", title: "Renamed", summary: "" }],
      areasSet: [],
      leftAlone: 6,
    });
    expect(done.state).toMatchObject({
      state: "done",
      outcome: { joined: 1, categoriesSet: 0, skipped: { held: 1, takenOut: 1, inAnotherEpic: 1, alreadyThere: 1, unknownCategory: 0, refused: 0 } },
    });
    const after = await everything(api);
    // 7170 stayed in the keys epic, joined by the viewer.
    expect(after[MOCK_EPICS.keys].epic.items.slice(-1)[0]).toMatchObject({ item: issue(7170), by: me });
    // 7171 is still out of backups, and remembered as taken out.
    expect(after[MOCK_EPICS.backups].epic.leftOut).toEqual([issue(7171)]);
    expect(after[MOCK_EPICS.backups].epic.items.some((j) => j.item.kind === "issue" && j.item.number === 7171)).toBe(false);
    // The viewer chose its category when making it: it stays in Wallets.
    expect(after[MOCK_EPICS.backups].epic.category).toBe("wallets");
    expect((await api.roadmap({ show: "all" })).categories.find((c) => c.category.name === "pqai")?.category.title).toBe("PQAI");
  });

  it("should refuse a report that names what the thread was not given, and change nothing", async () => {
    const api = mock();
    await api.setRunnerSettings(BOTH_ON);
    const roadmap = await api.roadmapMock();
    await api.groupRoadmapNow();
    const before = await everything(api);
    const error = (await refusal(
      roadmap.finishGrouping({
        newCategories: [],
        newEpics: [],
        joins: [
          { epic: MOCK_EPICS.backups, item: `${REPO}#7170` },
          { epic: MOCK_EPICS.backups, item: `${REPO}#9999` },
          { epic: "R-99", item: `${REPO}#7171` },
        ],
        categoriesSet: [],
        areasSet: [],
        leftAlone: 0,
        notes: "",
      }),
    )) as { code: string; problems: { field: string }[] };
    expect(error.code).toBe("invalid_input");
    expect(error.problems.map((p) => p.field)).toEqual(["joins[1].item", "joins[2].epic"]);
    expect(await everything(api)).toEqual(before);
    // The run is still in flight, to be failed.
    expect((await api.roadmap({})).lastGrouping?.state.state).toBe("running");
    const failed = await roadmap.failGrouping(" The register did not accept the grouping report. ");
    expect(failed.state).toMatchObject({ state: "failed", error: "The register did not accept the grouping report." });
    expect(await everything(api)).toEqual(before);
    await expect(refusal(roadmap.finishGrouping())).resolves.toMatchObject({ code: "invalid_transition", message: "This grouping run is already over." });
  });

  it("should show a run whose computer went away as failed, and let a person start another", async () => {
    const { api, clock } = clocked();
    await api.setRunnerSettings(BOTH_ON);
    const roadmap = await api.roadmapMock();
    await api.groupRoadmapNow();
    clock.now = NOW + 3 * HOUR;
    const gone = (await api.roadmap({})).lastGrouping!;
    expect(gone.state).toEqual({
      state: "failed",
      error: "The computer that ran it stopped reporting, and its hold ran out.",
      at: new Date(NOW + 3 * HOUR).toISOString(),
    });
    expect(gone.nextByPersonAt).toBeNull();
    await api.groupRoadmapNow();
    expect((await api.roadmap({})).lastGrouping?.id).toBe("g_3");
    // The first one's late report is refused: only the run in flight is handed in, and it is the new one.
    expect((await roadmap.finishGrouping()).id).toBe("g_3");
  });

  it("should end a run by itself a moment later in a browser, so the screen can be seen changing", async () => {
    vi.useFakeTimers();
    try {
      const api = mock({ simulateRunner: true });
      await api.setRunnerSettings(BOTH_ON);
      await api.groupRoadmapNow();
      expect((await api.roadmap({})).lastGrouping?.state.state).toBe("running");
      await vi.advanceTimersByTimeAsync(3_000);
      expect((await api.roadmap({})).lastGrouping?.state.state).toBe("running");
      await vi.advanceTimersByTimeAsync(2_000);
      // The made-up report is applied through the rules.
      await vi.waitFor(async () => expect((await api.roadmap({})).lastGrouping?.state.state).toBe("done"));
      expect((await api.epic("R-9")).epic).toMatchObject({ title: "Identity key rotation", madeBy: { kind: "machine" } });
    } finally {
      vi.useRealTimers();
    }
  });

  it("should make up a report the rules take, whatever was grouped before", async () => {
    const data = mockRoadmapData(NOW, MOCK_VIEWER);
    const input = inputOf(data.categories, data.epics, MOCK_OFFERED, MOCK_UNTRUSTED);
    expect(input.candidates.map((c) => c.ref)).toEqual(MOCK_OFFERED.slice(3).map((c) => c.ref));
    const report = mockGroupingReport(input, { backups: "R-6", tokens: "R-7" });
    expect(reportProblems(report, input)).toEqual([]);
    // A new epic only for three candidates that belong together, in a category that exists.
    expect(report.newEpics.map((e) => [e.key, e.category])).toEqual([["key-rotation", "pqai"]]);
    expect(report.joins.filter((j) => j.epic === "key-rotation")).toHaveLength(3);
    expect(report.leftAlone).toBe(2);
    // With nothing left to group, it joins nothing and makes nothing.
    const empty = mockGroupingReport({ ...input, candidates: input.candidates.slice(-2) }, { backups: "R-6", tokens: "R-7" });
    expect(empty).toMatchObject({ newEpics: [], joins: [], leftAlone: 2 });
    expect(reportProblems(empty, input)).toEqual([]);
  });
});
