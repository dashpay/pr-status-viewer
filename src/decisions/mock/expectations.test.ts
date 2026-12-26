// Expectations and teams in the mock backend: the made-up data, and the
// calls of the contract over it, with core's refusals.
import { describe, expect, it } from "vitest";
import { createMockDecisionsApi } from "./mockApi";
import { MOCK_VIEWER } from "./data";
import { MOCK_LEAD, MOCK_SECOND, MOCK_THIRD } from "./expectations";
import type { DecisionsChange, ExpectationView, NewExpectation } from "../types";

const NOW = Date.UTC(2026, 11, 17, 12);
const DAY = 86_400_000;
const day = (offset: number) => new Date(NOW + offset * DAY).toISOString().slice(0, 10);

const mock = (options: Parameters<typeof createMockDecisionsApi>[0] = {}) => createMockDecisionsApi({ latencyMs: 0, now: NOW, ...options });

async function everything(api = mock()): Promise<Record<string, ExpectationView>> {
  const { items } = await api.expectations({ show: "all", limit: 200 });
  return Object.fromEntries(items.map((v) => [v.expectation.id, v]));
}

const filing = (extra: Partial<NewExpectation> = {}): NewExpectation => ({
  what: "The wallet shows the new key type.",
  why: "",
  expectedOf: { kind: "person", login: MOCK_LEAD },
  due: day(5),
  parent: null,
  project: null,
  about: [],
  ...extra,
});

const refusal = (pending: Promise<unknown>) => pending.then(() => expect.unreachable("it was not refused"), (e: unknown) => e);

describe("the made-up expectations", () => {
  it("should hold a chain of three whose deepest one is late, which puts the two above it at risk", async () => {
    const all = await everything();
    // A feature expected of a team's lead, a part expected of a second person, a part of that of a third.
    expect(all["E-1"].expectation).toMatchObject({ expectedBy: MOCK_VIEWER, expectedOf: { kind: "team", team: "mobile", answers: MOCK_LEAD }, parent: null });
    expect(all["E-2"].expectation).toMatchObject({ expectedBy: MOCK_LEAD, expectedOf: { kind: "person", login: MOCK_SECOND }, parent: "E-1" });
    expect(all["E-3"].expectation).toMatchObject({ expectedBy: MOCK_SECOND, expectedOf: { kind: "person", login: MOCK_THIRD }, parent: "E-2" });
    expect(all["E-1"].subExpectations).toEqual(["E-2"]);
    expect(all["E-2"].subExpectations).toEqual(["E-3"]);
    expect(all["E-3"]).toMatchObject({ standing: "late", daysLate: 2 });
    expect(all["E-2"].standing).toBe("atRisk");
    expect(all["E-1"].standing).toBe("atRisk");
    // The feature's date moved once: the first date is kept.
    expect(all["E-1"].expectation).toMatchObject({ due: day(10), firstDue: day(8) });

    const api = mock();
    const trace = await api.traceExpectation("E-1");
    expect(trace.steps.map((s) => [s.expectation, s.depth])).toEqual([
      ["E-1", 0],
      ["E-2", 1],
      ["E-3", 2],
    ]);
    expect(trace.steps[2].troubles).toEqual(["late"]);
    expect(trace.causes).toEqual(["E-3"]);
    expect(trace.decisions).toEqual(["D-15"]);
  });

  it("should hold one that waits on the viewer, one countered, one the viewer agreed to that is due soon, one met and one declined", async () => {
    const all = await everything();
    expect(all["E-4"]).toMatchObject({ standing: "unanswered", waitsOn: MOCK_VIEWER, responseOverdue: true, criticalForMe: true });
    expect(all["E-4"].moves).toEqual(["agree", "counter", "ask", "decline"]);
    // An agent set E-4 in the lead's name: it is the lead's in every other way, and the only one marked.
    expect(all["E-4"].expectation).toMatchObject({ expectedBy: MOCK_LEAD, setByAgent: { computer: `decide on ${MOCK_LEAD}'s Mac`, thread: "thr_release-notes" } });
    expect(all["E-4"].expectation.exchange[0]).toMatchObject({ kind: "proposed", by: MOCK_LEAD });
    expect(Object.values(all).filter((v) => v.expectation.setByAgent != null).map((v) => v.expectation.id)).toEqual(["E-4"]);
    expect(all["E-4"].expectation.exchange[0].setByAgent).toEqual(all["E-4"].expectation.setByAgent);
    expect(all["E-5"].expectation.exchange[1].setByAgent).toEqual({ computer: "decide on shumkov's Mac", thread: "thr_rename" });
    expect(all["E-5"].expectation.state).toEqual({ state: "countered", due: day(9), agreed: false });
    expect(all["E-5"]).toMatchObject({ waitsOn: MOCK_VIEWER, criticalForMe: true, responseOverdue: false });
    expect(all["E-5"].moves).toEqual(["accept", "hold", "propose", "withdraw"]);
    expect(all["E-7"]).toMatchObject({ standing: "onTrack", waitsOn: null, criticalForMe: true });
    expect(all["E-7"].moves).toEqual(["counter", "deliver", "explain"]);
    expect(all["E-6"]).toMatchObject({ standing: "met", criticalForMe: false });
    expect(all["E-8"]).toMatchObject({ standing: "declined", criticalForMe: false });
    // What the viewer does not take part in offers them nothing.
    expect(all["E-2"].moves).toEqual([]);
    expect(all["E-3"].moves).toEqual([]);
  });

  it("should list open ones when not told otherwise, newest first, and filter as core's query does", async () => {
    const api = mock();
    const ids = async (query: Parameters<typeof api.expectations>[0]) => (await api.expectations(query)).items.map((v) => v.expectation.id);
    expect(await ids({})).toEqual(["E-7", "E-5", "E-4", "E-3", "E-2", "E-1"]);
    expect(await ids({ show: "closed" })).toEqual(["E-8", "E-6"]);
    expect(await ids({ waitsOn: MOCK_VIEWER })).toEqual(["E-5", "E-4"]);
    expect(await ids({ involves: MOCK_THIRD, show: "all" })).toEqual(["E-8", "E-3"]);
    expect(await ids({ team: "mobile" })).toEqual(["E-1"]);
    expect(await ids({ parent: "E-1" })).toEqual(["E-2"]);
    const first = await api.expectations({ limit: 4 });
    expect(first.items).toHaveLength(4);
    expect((await api.expectations({ limit: 4, cursor: first.nextCursor })).items.map((v) => v.expectation.id)).toEqual(["E-2", "E-1"]);
  });

  it("should have nothing where the register is empty", async () => {
    const api = mock({ state: "empty" });
    expect((await api.expectations({ show: "all" })).items).toEqual([]);
    expect(await api.teams()).toEqual([]);
  });
});

describe("moving an expectation", () => {
  it("should make the viewer's move, raise the version and announce the change", async () => {
    const api = mock();
    const seen: DecisionsChange[] = [];
    await api.onChange((c) => seen.push(c));
    const before = await api.expectation("E-4");
    const moved = await api.moveExpectation("E-4", { version: before.expectation.version, move: "agree" });
    expect(moved.expectation.state).toEqual({ state: "agreed" });
    expect(moved.expectation.version).toBe(before.expectation.version + 1);
    expect(moved).toMatchObject({ standing: "onTrack", waitsOn: null, moves: ["counter", "deliver", "explain"] });
    expect(seen).toEqual([{ subject: "expectation", seq: expect.any(Number), at: expect.any(String), expectation: "E-4", version: 2 }]);
  });

  it("should send a move's own fields beside the version", async () => {
    const api = mock();
    const countered = await api.moveExpectation("E-4", { version: 1, move: "counter", due: day(12), reason: "Not before the freeze." });
    expect(countered.expectation.state).toEqual({ state: "countered", due: day(12), agreed: false });
    expect(countered.expectation.exchange[1]).toMatchObject({ kind: "countered", due: day(12), note: "Not before the freeze." });
    expect(countered.waitsOn).toBe(MOCK_LEAD);
    expect(countered.criticalForMe).toBe(false);
  });

  it("should refuse the other side's move, a stale version, and a move the state does not take", async () => {
    const api = mock();
    // E-1 is the viewer's to expect: agreeing is the mobile team's lead's.
    expect(await refusal(api.moveExpectation("E-1", { version: 5, move: "deliver", note: null }))).toMatchObject({
      code: "not_allowed",
      message: `Only ${MOCK_LEAD}, whom it is expected of, can do this.`,
    });
    expect(await refusal(api.moveExpectation("E-4", { version: 9, move: "agree" }))).toMatchObject({ code: "version_conflict", currentVersion: 1 });
    expect(await refusal(api.moveExpectation("E-7", { version: 2, move: "agree" }))).toMatchObject({
      code: "invalid_transition",
      message: '"Agree" is not possible for an expectation that is agreed.',
    });
    expect(await refusal(api.moveExpectation("E-99", { version: 1, move: "agree" }))).toMatchObject({ code: "not_found", message: "There is no expectation E-99." });
  });

  it("should close as not met only after the date", async () => {
    const api = mock();
    // The viewer expects E-1, agreed for ten days from now.
    const early = await refusal(api.moveExpectation("E-1", { version: 5, move: "miss", note: null }));
    expect(early).toMatchObject({ code: "invalid_transition", message: `It can be closed as not met only after ${day(10)}.` });
    expect((await api.expectation("E-1")).moves).toEqual(["confirm", "withdraw"]);

    // The same register eleven days on: the date is over, and the move is offered and taken.
    const moving = laterMock(11);
    expect((await moving.expectation("E-1")).moves).toEqual(["confirm", "miss", "withdraw"]);
    const missed = await moving.moveExpectation("E-1", { version: 5, move: "miss", note: "The release went out without it." });
    expect(missed).toMatchObject({ standing: "notMet", daysLate: 1, moves: [] });
  });

  it("should leave a viewer's move unmarked even with a thread", async () => {
    const moved = await mock().moveExpectation("E-4", { version: 1, move: "agree", thread: "thr_viewer" });
    expect(moved.expectation.exchange[1]).not.toHaveProperty("setByAgent");
  });

  it("should take an explanation that names a sub-expectation or a decision the register has, and no other", async () => {
    const api = mock();
    const note = "The mobile build was cut late.";
    expect(await refusal(api.moveExpectation("E-7", { version: 2, move: "explain", note, because: { kind: "expectation", expectation: "E-3" } }))).toMatchObject({
      code: "invalid_input",
      problems: [{ field: "because", message: "E-3 is not a sub-expectation of E-7." }],
    });
    expect(await refusal(api.moveExpectation("E-7", { version: 2, move: "explain", note, because: { kind: "decision", decision: "D-999" } }))).toMatchObject({
      problems: [{ field: "because", message: "There is no decision D-999." }],
    });
    const said = await api.moveExpectation("E-7", { version: 2, move: "explain", note, because: { kind: "decision", decision: "D-15" } });
    expect(said.expectation.exchange[2]).toMatchObject({ kind: "explained", note, because: { kind: "decision", decision: "D-15" } });
    expect(said.expectation.state).toEqual({ state: "agreed" });
  });
});

/** The mock some days on: the made-up data is built around NOW, and the clock then moves. */
function laterMock(days: number) {
  const options = { latencyMs: 0, now: NOW };
  const api = createMockDecisionsApi(options);
  options.now = NOW + days * DAY;
  return api;
}

describe("filing an expectation", () => {
  it("should file one for the viewer, announce it, and answer a retry with the same one", async () => {
    const api = mock();
    const seen: DecisionsChange[] = [];
    await api.onChange((c) => seen.push(c));
    const filed = await api.fileExpectation({ key: "ui-key-0001", expectation: filing() });
    // What a person files from the app carries no agent's mark, as the register writes it.
    expect("setByAgent" in filed.expectation.expectation).toBe(false);
    expect(filed.alreadyExisted).toBe(false);
    expect(filed.expectation.expectation).toMatchObject({ id: "E-9", expectedBy: MOCK_VIEWER, state: { state: "proposed" }, version: 1 });
    expect(filed.expectation).toMatchObject({ waitsOn: MOCK_LEAD, moves: ["propose", "withdraw"] });
    expect(seen).toHaveLength(1);
    expect(seen[0]).toMatchObject({ subject: "expectation", expectation: "E-9", version: 1 });
    const again = await api.fileExpectation({ key: "ui-key-0001", expectation: filing() });
    expect(again).toMatchObject({ alreadyExisted: true, expectation: { expectation: { id: "E-9" } } });
    expect(seen).toHaveLength(1);
  });

  it("should address an expectation of a team to its lead", async () => {
    const filed = await mock().fileExpectation({ key: "ui-key-0002", expectation: filing({ expectedOf: { kind: "team", team: "platform-sdk" } }) });
    expect(filed.expectation.expectation.expectedOf).toEqual({ kind: "team", team: "platform-sdk", answers: MOCK_SECOND });
  });

  it("should refuse a filing with every problem named by its field", async () => {
    const api = mock();
    const bad = await refusal(
      api.fileExpectation({
        key: "ui-key-0003",
        expectation: filing({
          what: " ",
          expectedOf: { kind: "person", login: "nobody-here" },
          due: day(-1),
          about: [{ kind: "decision", decision: "D-999" }],
        }),
      }),
    );
    expect(bad).toMatchObject({ code: "invalid_input" });
    expect((bad as { problems: { field: string; message: string }[] }).problems).toEqual([
      { field: "what", message: "What is expected is empty." },
      { field: "due", message: "The date has already passed." },
      { field: "expectedOf", message: "nobody-here is not on the list of people who may sign in, so could never answer." },
      { field: "about[0]", message: "There is no decision D-999." },
    ]);
    expect((bad as Error).message).toBe("4 things need fixing. The first: what: What is expected is empty.");
  });

  it("should let only whoever it is expected of add a sub-expectation", async () => {
    const api = mock();
    // E-7 is expected of the viewer; E-1 is not.
    const added = await api.fileExpectation({ key: "ui-key-0004", expectation: filing({ parent: "E-7", due: day(1) }) });
    expect(added.expectation.expectation.parent).toBe("E-7");
    expect((await api.expectation("E-7")).subExpectations).toEqual(["E-9"]);
    expect(await refusal(api.fileExpectation({ key: "ui-key-0005", expectation: filing({ parent: "E-1" }) }))).toMatchObject({
      problems: [{ field: "parent", message: `Only ${MOCK_LEAD}, whom E-1 is expected of, can add a sub-expectation to it.` }],
    });
  });
});

describe("teams", () => {
  it("should list them, and let an admin add, change and remove one", async () => {
    const api = mock();
    expect((await api.teams()).map((t) => [t.name, t.lead])).toEqual([
      ["mobile", MOCK_LEAD],
      ["platform-sdk", MOCK_SECOND],
    ]);
    const made = await api.putTeam("core", { title: " Core ", lead: MOCK_THIRD, members: [MOCK_LEAD] });
    expect(made).toEqual({ name: "core", title: "Core", lead: MOCK_THIRD, members: [MOCK_LEAD] });
    await api.putTeam("core", { title: "Core", lead: MOCK_LEAD, members: [] });
    expect((await api.teams()).find((t) => t.name === "core")).toMatchObject({ lead: MOCK_LEAD, members: [] });
    await api.removeTeam("core");
    expect((await api.teams()).map((t) => t.name)).toEqual(["mobile", "platform-sdk"]);
    expect(await refusal(api.removeTeam("core"))).toMatchObject({ code: "not_found", message: "There is no team named core." });
  });

  it("should refuse a team with no title, a member twice, or someone who cannot sign in", async () => {
    const bad = await refusal(mock().putTeam("core", { title: "", lead: "nobody-here", members: [MOCK_LEAD, MOCK_LEAD] }));
    expect((bad as { problems: { field: string }[] }).problems.map((p) => p.field)).toEqual(["title", "members[1]", "lead"]);
    expect(await refusal(mock().putTeam("Core Team", { title: "Core", lead: MOCK_LEAD, members: [] }))).toMatchObject({
      code: "invalid_input",
      message: '"Core Team" is not a valid team name.',
    });
  });
});

describe("without the team's service", () => {
  it("should answer unavailable to every expectation and team call, in the app and on the web page", async () => {
    for (const mode of ["app", "web"] as const) {
      const api = mock({ mode, state: "unreachable" });
      for (const call of [
        api.expectations({}),
        api.expectation("E-1"),
        api.fileExpectation({ key: "ui-key-0006", expectation: filing() }),
        api.moveExpectation("E-4", { version: 1, move: "agree" }),
        api.traceExpectation("E-1"),
        api.teams(),
        api.putTeam("core", { title: "Core", lead: MOCK_LEAD, members: [] }),
        api.removeTeam("mobile"),
      ]) {
        expect(await refusal(call)).toMatchObject({ code: "unavailable" });
      }
    }
    expect(await refusal(mock({ state: "signedOut" }).expectations({}))).toMatchObject({ code: "unauthorized" });
  });
});
