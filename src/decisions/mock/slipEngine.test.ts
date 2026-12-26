// The mock's copy of core's rules for why an epic slipped, held to core's
// fixture (`crates/decisions-core/tests/fixtures/epic-slip.json`): the records
// there go through these rules and must come out as the slip the file shows,
// field for field. A few of core's own cases (`roadmap/slip.rs`) are held here
// too, made through the mock's rules move by move.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/epic-slip.json";
import type { Decision, Epic, EpicSlip, Expectation, Move, NewExpectation, Question } from "../types";
import { applyMove, fromFiling, NO_MOVE_CONTEXT, type MoveContext } from "./expectationEngine";
import { epicFromIssue, epicViewOf } from "./roadmapEngine";
import { MAX_SLIP_EVENTS, epicSlipOf, oneEpicViewOf } from "./slipEngine";

const noon = (year: number, month: number, day: number) => Date.UTC(year, month - 1, day, 12);
const REPO = "dashpay/platform";
const ABOUT_EPIC = [{ kind: "epic" as const, repo: REPO, number: 7005 }];

const epic = (): Epic =>
  epicFromIssue(
    { repo: REPO, number: 7005 },
    {
      title: "Epic: post-quantum identity keys",
      open: true,
      milestone: "v5.2",
      subIssues: { total: 8, done: 3 },
      url: `https://github.com/${REPO}/issues/7005`,
      observedAt: new Date(noon(2026, 12, 17)).toISOString(),
    },
    "R-1",
    noon(2026, 12, 17),
  );

const filing = (of: string, due: string, extra: Partial<NewExpectation> = {}): NewExpectation => ({
  what: "Post-quantum identity registration is complete on iOS.",
  why: "",
  expectedOf: { kind: "person", login: of },
  due,
  parent: null,
  project: null,
  about: [],
  ...extra,
});

function go(e: Expectation, who: string, at: number, move: Move, context: MoveContext = NO_MOVE_CONTEXT): Expectation {
  return applyMove(e, move, who, e.version, context, at);
}

/** Sam expects the keys of Bruno by 15 January, about the epic's issue, and Bruno agrees. */
function keys(): Expectation {
  const filed = fromFiling(filing("bruno", "2027-01-15", { about: ABOUT_EPIC }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
  return go(filed, "bruno", noon(2026, 12, 18), { move: "agree" });
}

function sub(parent: Expectation, id: string, of: string, due: string): Expectation {
  return fromFiling(filing(of, due, { parent: parent.id }), id, parent.expectedOf.kind === "person" ? parent.expectedOf.login : parent.expectedOf.answers, { parent, team: null }, noon(2026, 12, 18));
}

const world = (expectations: Expectation[], decisions: Decision[] = [], questions: Question[] = []) => ({ decisions, questions, expectations });

const told = (slip: EpicSlip) => slip.events.map((event) => `${event.kind} ${"expectation" in event ? event.expectation : event.decision}`);

describe("core's fixture", () => {
  it("should work out the slip exactly as core writes it", () => {
    const records = fixture as unknown as {
      now: string;
      epic: Epic;
      decisions: Decision[];
      questions: Question[];
      expectations: Expectation[];
      slip: EpicSlip;
    };
    const slip = epicSlipOf(records.epic, world(records.expectations, records.decisions, records.questions), Date.parse(records.now));
    expect(slip).toEqual(records.slip);
    // The causes first, with the chain of who waited on whom.
    expect(slip.causes[0]).toEqual({ kind: "expectation", expectation: "E-3", at: "2027-01-05T00:00:00Z", chain: ["E-1", "E-2", "E-3"] });
  });
});

describe("epicSlipOf", () => {
  it("should say there are no dates when nothing is tied to the epic", () => {
    const other = fromFiling(filing("bruno", "2027-01-15", { about: [{ kind: "epic", repo: REPO, number: 7006 }] }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
    const slip = epicSlipOf(epic(), world([other]), noon(2027, 1, 20));
    expect(slip).toEqual({ level: "noDates", causes: [], waits: [], events: [], expectations: [], decisions: [], truncated: false });
  });

  it("should never make a date the two agreed to move a cause", () => {
    const top = keys();
    let signer = go(sub(top, "E-2", "berenice", "2027-01-06"), "berenice", noon(2026, 12, 18), { move: "agree" });
    signer = go(signer, "berenice", noon(2026, 12, 19), { move: "counter", due: "2027-01-12", reason: null });
    signer = go(signer, "bruno", noon(2026, 12, 19), { move: "accept" });
    const slip = epicSlipOf(epic(), world([top, signer]), noon(2026, 12, 20));
    expect(slip.level).toBe("onTrack");
    expect(slip.causes).toEqual([]);
    expect(told(slip)).toEqual(["dateMoved E-2"]);
    expect(slip.events[0]).toMatchObject({ by: "bruno", offeredBy: "berenice", from: "2027-01-06", to: "2027-01-12", days: 6, agreed: true });
  });

  it("should put a declined sub-expectation at the time it was declined", () => {
    const top = keys();
    const signer = go(sub(top, "E-2", "berenice", "2027-01-06"), "berenice", noon(2026, 12, 21), { move: "decline", reason: "Not this quarter." });
    const slip = epicSlipOf(epic(), world([top, signer]), noon(2026, 12, 22));
    expect(slip.level).toBe("atRisk");
    expect(slip.causes).toEqual([{ kind: "expectation", expectation: "E-2", at: new Date(noon(2026, 12, 21)).toISOString(), chain: ["E-1", "E-2"] }]);
  });

  it("should say a date passed before it was moved", () => {
    let top = keys();
    top = go(top, "bruno", noon(2027, 1, 17), { move: "counter", due: "2027-01-20", reason: null });
    top = go(top, "sam", noon(2027, 1, 18), { move: "accept" });
    top = go(top, "sam", noon(2027, 1, 19), { move: "confirm" });
    const slip = epicSlipOf(epic(), world([top]), noon(2027, 1, 22));
    expect(slip.level).toBe("onTrack");
    expect(told(slip)).toEqual(["datePassed E-1", "dateMoved E-1", "met E-1"]);
    expect(slip.events[0]).toEqual({ kind: "datePassed", expectation: "E-1", at: "2027-01-16T00:00:00Z", due: "2027-01-15", agreed: true });
  });

  it("should list one that only waits on an answer", () => {
    const top = keys();
    const signer = sub(top, "E-2", "berenice", "2027-01-06");
    const slip = epicSlipOf(epic(), world([top, signer]), noon(2026, 12, 19));
    expect(slip.waits).toEqual([
      { about: { kind: "expectation", expectation: "E-2" }, what: signer.what, on: "berenice", by: "bruno", since: signer.createdAt, overdue: false },
    ]);
    expect(slip.expectations.map((e) => [e.id, e.tied, e.troubles])).toEqual([
      ["E-1", true, []],
      ["E-2", false, []],
    ]);
  });

  it("should be at risk when trouble lies beneath one not agreed yet", () => {
    // Asked for 15 February, not agreed yet, and not due.
    const top = fromFiling(filing("bruno", "2027-02-15", { about: ABOUT_EPIC }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
    const signer = go(sub(top, "E-2", "berenice", "2027-01-06"), "berenice", noon(2026, 12, 18), { move: "agree" });
    const slip = epicSlipOf(epic(), world([top, signer]), noon(2027, 1, 20));
    expect(slip.level).toBe("atRisk");
    expect(slip.causes).toEqual([{ kind: "expectation", expectation: "E-2", at: "2027-01-07T00:00:00Z", chain: ["E-1", "E-2"] }]);
  });

  it("should say met late when what slipped beneath was met since", () => {
    let top = keys();
    let signer = go(sub(top, "E-2", "berenice", "2027-01-06"), "berenice", noon(2026, 12, 18), { move: "agree" });
    signer = go(signer, "bruno", noon(2027, 1, 8), { move: "confirm" });
    top = go(top, "sam", noon(2027, 1, 14), { move: "confirm" });
    const slip = epicSlipOf(epic(), world([top, signer]), noon(2027, 1, 20));
    expect(slip.level).toBe("metLate");
    expect(slip.causes.map((cause) => cause.at)).toEqual(["2027-01-07T00:00:00Z"]);
  });

  it("should date a cause from the first of its dates that passed", () => {
    const filed = fromFiling(filing("bruno", "2027-01-06", { about: ABOUT_EPIC }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
    let top = go(filed, "bruno", noon(2026, 12, 18), { move: "agree" });
    // Late on the 7th, moved on the 8th to the 12th, late again on the 13th.
    top = go(top, "bruno", noon(2027, 1, 8), { move: "counter", due: "2027-01-12", reason: null });
    top = go(top, "sam", noon(2027, 1, 8), { move: "accept" });
    const slip = epicSlipOf(epic(), world([top]), noon(2027, 1, 20));
    expect(slip.level).toBe("late");
    expect(slip.causes.map((cause) => cause.at)).toEqual(["2027-01-07T00:00:00Z"]);
    expect(told(slip)).toEqual(["datePassed E-1", "dateMoved E-1", "datePassed E-1"]);
  });

  it("should say whether a date was agreed when its day ended", () => {
    const filed = fromFiling(filing("bruno", "2027-01-06", { about: ABOUT_EPIC }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
    // Agreed only on the 10th, after its day.
    const top = go(filed, "bruno", noon(2027, 1, 10), { move: "agree" });
    const slip = epicSlipOf(epic(), world([top]), noon(2027, 1, 20));
    expect(slip.events).toEqual([{ kind: "datePassed", expectation: "E-1", at: "2027-01-07T00:00:00Z", due: "2027-01-06", agreed: false }]);
  });

  it("should list who waits beneath a withdrawn sub-expectation", () => {
    const filed = fromFiling(filing("bruno", "2027-02-15", { about: ABOUT_EPIC }), "E-1", "sam", { parent: null, team: null }, noon(2026, 12, 17));
    const top = go(filed, "bruno", noon(2026, 12, 18), { move: "agree" });
    const signer = sub(top, "E-2", "berenice", "2027-02-01");
    // Asked of petra beneath it, not answered yet; then it was withdrawn.
    const review = sub(signer, "E-3", "petra", "2027-01-30");
    const withdrawn = go(signer, "bruno", noon(2026, 12, 19), { move: "withdraw", reason: null });
    const slip = epicSlipOf(epic(), world([top, withdrawn, review]), noon(2027, 1, 20));
    expect(slip.waits.map((wait) => [wait.about, wait.on])).toEqual([[{ kind: "expectation", expectation: "E-3" }, "petra"]]);
    expect(slip.truncated).toBe(false);
  });

  it("should keep the latest events and say the rest were left out", () => {
    const all = ["E-1", "E-2"].map((id) => {
      let e = { ...keys(), id };
      for (let i = 0; i < 110; i++) e = go(e, "bruno", noon(2027, 1, 17), { move: "explain", note: "Still on it.", because: null });
      return e;
    });
    const slip = epicSlipOf(epic(), world(all), noon(2027, 1, 20));
    expect(slip.events).toHaveLength(MAX_SLIP_EVENTS);
    expect(slip.truncated).toBe(true);
    expect(slip.events.every((event) => event.kind === "explained")).toBe(true);
  });
});

describe("oneEpicViewOf", () => {
  it("should add why it slipped, where each item stands and its tasks to the view a list shows", () => {
    const records = world([keys()]);
    const one = oneEpicViewOf(epic(), records, noon(2027, 1, 20));
    expect(one.slip?.level).toBe("late");
    const { slip, itemStates, tasks, ...rest } = one;
    expect(slip).toBeDefined();
    expect(itemStates).toHaveLength(epic().items.length);
    expect(tasks).toHaveLength(epic().items.length);
    expect(rest).toEqual(epicViewOf(epic(), records, noon(2027, 1, 20)));
    expect("slip" in epicViewOf(epic(), records, noon(2027, 1, 20))).toBe(false);
    expect("itemStates" in epicViewOf(epic(), records, noon(2027, 1, 20))).toBe(false);
  });
});
