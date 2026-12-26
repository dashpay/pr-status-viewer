// The mock's copy of core's rules for expectations, held to the same cases
// as core's own tests (`crates/decisions-core/src/expectation/`), and to
// core's fixture: the example there is replayed through these rules, move by
// move, and must come out as the file shows it.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/expectation.json";
import { DecisionsError } from "../api";
import type { Expectation, Move, NewExpectation, Team } from "../types";
import {
  MOVE_KINDS,
  MOVE_ROLE,
  NO_MOVE_CONTEXT,
  Tree,
  applyMove,
  applyMoveByAgent,
  fromFilingByAgent,
  daysLate,
  expectationViewOf,
  filingProblems,
  fits,
  fromFiling,
  isCriticalFor,
  movesFor,
  ownStanding,
  responseOverdue,
  teamProblems,
  waitsOn,
  type MoveContext,
} from "./expectationEngine";
import { MOVE_KIND_LABEL } from "../lib/expectationText";

/** Noon UTC on that day. */
const noon = (year: number, month: number, day: number) => Date.UTC(year, month - 1, day, 12);
const dec = (day: number) => noon(2026, 12, day);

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

/** `E-<number>`, expected by `by` of the person `of`, filed at noon on 2026-12-17. */
const expectation = (number: number, by: string, of: string, due: string): Expectation =>
  fromFiling(filing(of, due), `E-${number}`, by, { parent: null, team: null }, dec(17));

/** A sub-expectation of `parent`, filed by whoever `parent` is expected of. */
const sub = (parent: Expectation, number: number, of: string, due: string): Expectation =>
  fromFiling(
    filing(of, due, { parent: parent.id }),
    `E-${number}`,
    parent.expectedOf.kind === "person" ? parent.expectedOf.login : parent.expectedOf.answers,
    { parent, team: null },
    dec(18),
  );

/** Makes the move at the expectation's current version. */
const go = (e: Expectation, who: string, at: number, move: Move, context: MoveContext = NO_MOVE_CONTEXT) =>
  applyMove(e, move, who, e.version, context, at);

/** The refusal of a move, as the API says it. */
function refusal(run: () => unknown): DecisionsError {
  try {
    run();
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("the move was not refused");
}

const agreed = (number: number, due: string) => go(expectation(number, "sam", "bruno", due), "bruno", dec(18), { move: "agree" });

describe("whose move it is", () => {
  it("should mark only the steps made through an agent", () => {
    const agent = { computer: "decide", thread: null };
    const e = fromFilingByAgent(filing("bruno", "2027-01-15"), "E-1", "sam", agent, { parent: null, team: null }, dec(17));
    expect(e.exchange[0].setByAgent).toEqual(agent);
    const given = agreed(1, "2027-01-15");
    const movement = { move: "explain", note: "Waiting.", because: null } as const;
    const person = go(given, "bruno", dec(19), movement);
    const moved = applyMoveByAgent(given, movement, "bruno", agent, given.version, NO_MOVE_CONTEXT, dec(19));
    expect(moved).toEqual({ ...person, exchange: [...given.exchange, { ...person.exchange[2], setByAgent: agent }] });
    expect(new Tree([moved]).trace("E-1", "2027-01-20")!.steps[0].explanations[0].setByAgent).toEqual(agent);
    expect(given.exchange).toHaveLength(2);
  });

  it("should offer each side only its own moves, in the order a screen offers them", () => {
    const e = expectation(1, "sam", "bruno", "2027-01-15");
    expect(movesFor(e, "bruno", dec(18))).toEqual(["agree", "counter", "ask", "decline"]);
    expect(movesFor(e, "sam", dec(18))).toEqual(["propose", "withdraw"]);
    expect(movesFor(e, "petra", dec(18))).toEqual([]);
  });

  it("should refuse a move by the wrong side and by anyone else, and change nothing", () => {
    const e = expectation(1, "sam", "bruno", "2027-01-15");
    const wrongSide = refusal(() => go(e, "sam", dec(18), { move: "agree" }));
    expect(wrongSide).toMatchObject({ code: "not_allowed", message: "Only bruno, whom it is expected of, can do this." });
    const stranger = refusal(() => go(e, "petra", dec(18), { move: "withdraw", reason: null }));
    expect(stranger).toMatchObject({ code: "not_allowed", message: "Only sam, who expects it, can do this." });
    expect(e.version).toBe(1);
    // Letter case aside, it is the same person, written as the expectation spells them.
    const moved = go(e, "Bruno", dec(18), { move: "agree" });
    expect(moved.exchange[1].by).toBe("bruno");
  });

  it("should address a team expectation to its lead, who answers for it", () => {
    const mobile: Team = { name: "mobile", title: "Mobile", lead: "bruno", members: [] };
    const e = fromFiling(filing("x", "2027-01-15", { expectedOf: { kind: "team", team: "mobile" } }), "E-1", "sam", { parent: null, team: mobile }, dec(17));
    expect(e.expectedOf).toEqual({ kind: "team", team: "mobile", answers: "bruno" });
    expect(waitsOn(e)).toBe("bruno");
    expect(movesFor(e, "bruno", dec(18))).toContain("agree");
  });

  it("should give every kind a side, a label and at least one state", () => {
    const states: Expectation["state"][] = [
      { state: "proposed" },
      { state: "asked" },
      { state: "countered", due: "2027-01-20", agreed: false },
      { state: "countered", due: "2027-01-20", agreed: true },
      { state: "agreed" },
      { state: "delivered" },
      { state: "met", on: "2027-01-15" },
      { state: "notMet" },
      { state: "declined" },
      { state: "withdrawn" },
    ];
    for (const kind of MOVE_KINDS) {
      expect(states.some((state) => fits(kind, state)), kind).toBe(true);
      expect(MOVE_KIND_LABEL[kind]).not.toBe("");
      expect(["expectedBy", "expectedOf"]).toContain(MOVE_ROLE[kind]);
    }
    // Nothing but an explanation is taken once it is final.
    for (const state of states.slice(6, 8)) expect(MOVE_KINDS.filter((kind) => fits(kind, state))).toEqual(["explain"]);
    expect(MOVE_KINDS.filter((kind) => fits(kind, { state: "withdrawn" }))).toEqual([]);
  });
});

describe("the moves", () => {
  it("should become a commitment when agreed", () => {
    const e = agreed(1, "2027-01-15");
    expect(e.state).toEqual({ state: "agreed" });
    expect(e.version).toBe(2);
    expect(e.exchange[1]).toMatchObject({ kind: "agreed", by: "bruno", due: "2027-01-15" });
    expect(e.updatedAt).toBe(new Date(dec(18)).toISOString());
    expect(waitsOn(e)).toBeNull();
  });

  it("should agree on the date offered when a counter is accepted, and keep the first date", () => {
    let e = expectation(1, "sam", "bruno", "2027-01-15");
    e = go(e, "bruno", dec(18), { move: "counter", due: "2027-01-20", reason: "  The Android build lands on the 16th.  " });
    expect(e.state).toEqual({ state: "countered", due: "2027-01-20", agreed: false });
    // The date in force is still the one asked for.
    expect(e.due).toBe("2027-01-15");
    expect(e.exchange[1].note).toBe("The Android build lands on the 16th.");
    expect(waitsOn(e)).toBe("sam");
    e = go(e, "sam", dec(19), { move: "accept" });
    expect(e.state).toEqual({ state: "agreed" });
    expect(e.due).toBe("2027-01-20");
    expect(e.firstDue).toBe("2027-01-15");
    expect(e.exchange[2].due).toBe("2027-01-20");
  });

  it("should go back to proposed when a first counter is not taken, and keep an agreement when a later one is not", () => {
    let first = expectation(1, "sam", "bruno", "2027-01-15");
    first = go(first, "bruno", dec(18), { move: "counter", due: "2027-01-20", reason: null });
    first = go(first, "sam", dec(19), { move: "hold", reason: null });
    expect(first.state).toEqual({ state: "proposed" });
    expect(waitsOn(first)).toBe("bruno");

    let later = agreed(1, "2027-01-15");
    later = go(later, "bruno", dec(20), { move: "counter", due: "2027-01-22", reason: "We lost a week to the outage." });
    expect(later.state).toEqual({ state: "countered", due: "2027-01-22", agreed: true });
    later = go(later, "sam", dec(21), { move: "hold", reason: "The release is cut on the 16th." });
    expect(later.state).toEqual({ state: "agreed" });
    expect(later.due).toBe("2027-01-15");
  });

  it("should propose again after a follow-up is answered", () => {
    let e = expectation(1, "sam", "bruno", "2027-01-15");
    e = go(e, "bruno", dec(18), { move: "ask", question: "Does that include the iPad layout?" });
    expect(e.state).toEqual({ state: "asked" });
    expect(waitsOn(e)).toBe("sam");
    e = go(e, "sam", dec(18), { move: "answer", text: "No, phones only." });
    expect(e.state).toEqual({ state: "proposed" });
    expect(waitsOn(e)).toBe("bruno");
    expect(e.exchange[2].kind).toBe("answered");
  });

  it("should stay declined until it is asked again or withdrawn", () => {
    let e = expectation(1, "sam", "bruno", "2027-01-15");
    e = go(e, "bruno", dec(18), { move: "decline", reason: "Mobile does not own that screen." });
    expect(e.state).toEqual({ state: "declined" });
    expect(waitsOn(e)).toBeNull();
    expect(movesFor(e, "sam", dec(18))).toEqual(["propose", "withdraw"]);
    expect(movesFor(e, "bruno", dec(18))).toEqual([]);
    e = go(e, "sam", dec(19), { move: "propose", due: "2027-02-01", note: "Then only the part mobile owns." });
    expect(e.state).toEqual({ state: "proposed" });
    expect(e.due).toBe("2027-02-01");
    expect(e.firstDue).toBe("2027-01-15");
  });

  it("should record the day of delivery as the day it was met, and count the last delivery", () => {
    let inTime = agreed(1, "2026-12-22");
    inTime = go(inTime, "bruno", dec(21), { move: "deliver", note: null });
    expect(inTime.state).toEqual({ state: "delivered" });
    expect(waitsOn(inTime)).toBe("sam");
    // Confirmed after the date, delivered before it: met in time.
    inTime = go(inTime, "sam", dec(28), { move: "confirm" });
    expect(inTime.state).toEqual({ state: "met", on: "2026-12-21" });
    expect(ownStanding(inTime, "2026-12-28")).toBe("met");
    // Met in time: there is nothing to say why about.
    expect(movesFor(inTime, "bruno", dec(29))).toEqual([]);
    expect(refusal(() => go(inTime, "bruno", dec(29), { move: "explain", note: "It went fine.", because: null }))).toMatchObject({
      code: "invalid_transition",
      message: '"Say why" is not possible for an expectation that is met in time.',
    });

    let sentBack = agreed(2, "2026-12-22");
    sentBack = go(sentBack, "bruno", dec(21), { move: "deliver", note: null });
    sentBack = go(sentBack, "sam", dec(21), { move: "notYet", reason: "Registration still fails on iOS 17." });
    expect(sentBack.state).toEqual({ state: "agreed" });
    sentBack = go(sentBack, "bruno", dec(24), { move: "deliver", note: null });
    sentBack = go(sentBack, "sam", dec(24), { move: "confirm" });
    expect(sentBack.state).toEqual({ state: "met", on: "2026-12-24" });
    expect(ownStanding(sentBack, "2026-12-30")).toBe("metLate");
    expect(daysLate(sentBack, "2026-12-30")).toBe(2);
    // Met late: whoever it was expected of can still say why.
    expect(movesFor(sentBack, "bruno", dec(30))).toEqual(["explain"]);
  });

  it("should close as not met only after the date", () => {
    const e = agreed(1, "2026-12-22");
    const early = refusal(() => go(e, "sam", dec(22), { move: "miss", note: null }));
    expect(early).toMatchObject({ code: "invalid_transition", message: "It can be closed as not met only after 2026-12-22." });
    expect(movesFor(e, "sam", dec(22))).not.toContain("miss");
    expect(movesFor(e, "sam", dec(23))).toContain("miss");
    const missed = go(e, "sam", dec(23), { move: "miss", note: null });
    expect(missed.state).toEqual({ state: "notMet" });
    expect(daysLate(missed, "2027-01-30")).toBe(1);
    // Final for whoever expected it; the other side can still say why.
    expect(movesFor(missed, "sam", dec(24))).toEqual([]);
    expect(movesFor(missed, "bruno", dec(24))).toEqual(["explain"]);
  });

  it("should refuse a move made against an old version, and say which version it is at", () => {
    const e = agreed(1, "2027-01-15");
    const stale = refusal(() => applyMove(e, { move: "withdraw", reason: null }, "sam", 1, NO_MOVE_CONTEXT, dec(19)));
    expect(stale).toMatchObject({
      code: "version_conflict",
      currentVersion: 2,
      message: "The expectation has changed since it was read: it is at version 2, not 1.",
    });
  });

  it("should refuse a move the state does not take", () => {
    const e = agreed(1, "2027-01-15");
    const refused = refusal(() => go(e, "bruno", dec(19), { move: "decline", reason: "No." }));
    expect(refused).toMatchObject({ code: "invalid_transition", message: '"Decline" is not possible for an expectation that is agreed.' });
    const withdrawn = go(e, "sam", dec(19), { move: "withdraw", reason: null });
    for (const move of [{ move: "confirm" }, { move: "withdraw", reason: null }, { move: "propose", due: "2027-02-01", note: null }] as Move[]) {
      expect(refusal(() => go(withdrawn, "sam", dec(20), move)).code).toBe("invalid_transition");
    }
  });

  it("should refuse empty text and dates that do not work, naming the field", () => {
    const e = expectation(1, "sam", "bruno", "2027-01-15");
    const problem = (who: string, move: Move) => refusal(() => go(e, who, dec(18), move));
    expect(problem("bruno", { move: "decline", reason: " " })).toMatchObject({
      code: "invalid_input",
      message: "reason: The reason is empty.",
      problems: [{ field: "reason", message: "The reason is empty." }],
    });
    expect(problem("bruno", { move: "ask", question: "" }).problems).toEqual([{ field: "question", message: "The follow-up is empty." }]);
    expect(problem("bruno", { move: "counter", due: "2027-01-15", reason: null }).problems).toEqual([
      { field: "due", message: "That is the date already in force." },
    ]);
    expect(problem("bruno", { move: "counter", due: "2026-12-01", reason: null }).problems).toEqual([
      { field: "due", message: "The date has already passed." },
    ]);
    expect(problem("sam", { move: "propose", due: "2026-12-01", note: null }).problems).toEqual([
      { field: "due", message: "The date has already passed." },
    ]);
    expect(problem("bruno", { move: "decline", reason: "x".repeat(2001) }).problems[0].message).toBe(
      "The reason is 2001 characters long; the most is 2000.",
    );
  });

  it("should keep an explanation and the sub-expectation it names, and refuse one that is not beneath it", () => {
    const parent = agreed(1, "2026-12-22");
    const child = sub(parent, 2, "berenice", "2026-12-20");
    const stranger = expectation(3, "sam", "berenice", "2026-12-20");
    const explain = (of: Expectation): Move => ({ move: "explain", note: "The signer was not ready.", because: { kind: "expectation", expectation: of.id } });
    expect(refusal(() => go(parent, "bruno", dec(23), explain(child))).message).toBe("because: There is no expectation E-2.");
    expect(refusal(() => go(parent, "bruno", dec(23), explain(stranger), { cause: stranger, decisionExists: false })).message).toBe(
      "because: E-3 is not a sub-expectation of E-1.",
    );
    const said = go(parent, "bruno", dec(23), explain(child), { cause: child, decisionExists: false });
    // Saying why changes no state.
    expect(said.state).toEqual({ state: "agreed" });
    expect(said.version).toBe(parent.version + 1);
    expect(said.exchange[said.exchange.length - 1]).toMatchObject({ kind: "explained", because: { kind: "expectation", expectation: "E-2" } });

    const naming: Move = { move: "explain", note: "We waited for the key choice.", because: { kind: "decision", decision: "D-15" } };
    expect(refusal(() => go(parent, "bruno", dec(23), naming)).message).toBe("because: There is no decision D-15.");
    expect(go(parent, "bruno", dec(23), naming, { cause: null, decisionExists: true }).version).toBe(parent.version + 1);
  });

  it("should stop taking steps at the limit", () => {
    const e = agreed(1, "2027-01-15");
    const full = { ...e, exchange: Array.from({ length: 200 }, () => e.exchange[1]) };
    expect(refusal(() => go(full, "sam", dec(19), { move: "withdraw", reason: null })).message).toMatch(/^exchange: This expectation already has 200 steps\./);
  });
});

describe("filing", () => {
  it("should start proposed at version 1 with the proposal as its first step", () => {
    const e = expectation(1, "sam", "bruno", "2027-01-15");
    expect(e).toMatchObject({ state: { state: "proposed" }, version: 1, due: "2027-01-15", firstDue: "2027-01-15" });
    expect(e.exchange).toEqual([{ kind: "proposed", by: "sam", at: new Date(dec(17)).toISOString(), due: "2027-01-15", note: null, because: null }]);
  });

  it("should refuse a filing and name every problem", () => {
    const bad = filing("sam", "2026-12-01", {
      what: "  ",
      parent: "E-9",
      about: [
        { kind: "epic", repo: "dashpay/platform", number: 0 },
        { kind: "issue", repo: "dashpay/platform", number: 7041 },
        { kind: "issue", repo: "DashPay/Platform", number: 7041 },
      ],
    });
    const problems = filingProblems(bad, "Sam", { parent: null, team: null }, dec(17));
    expect(problems.map((p) => p.field)).toEqual(["what", "expectedOf", "due", "parent", "about[0].number", "about[2]"]);
    expect(problems[1].message).toBe("An expectation is of someone else. Name another person or a team.");
    expect(problems[5].message).toBe("The issue DashPay/Platform#7041 is listed twice.");
  });

  it("should accept a date of today and refuse yesterday", () => {
    const none = { parent: null, team: null };
    expect(filingProblems(filing("bruno", "2026-12-17"), "sam", none, dec(17))).toEqual([]);
    expect(filingProblems(filing("bruno", "2026-12-16"), "sam", none, dec(17)).map((p) => p.field)).toEqual(["due"]);
  });

  it("should refuse a team the register does not have and one the filer leads", () => {
    const mobile: Team = { name: "mobile", title: "Mobile", lead: "bruno", members: [] };
    const of = (team: string) => filing("x", "2027-01-15", { expectedOf: { kind: "team", team } });
    expect(filingProblems(of("core"), "sam", { parent: null, team: mobile }, dec(17))[0].message).toBe("There is no team named core.");
    expect(filingProblems(of("mobile"), "sam", { parent: null, team: mobile }, dec(17))).toEqual([]);
    expect(filingProblems(of("mobile"), "bruno", { parent: null, team: mobile }, dec(17))[0].message).toBe(
      "You answer for the mobile team yourself. Name the person you expect it of.",
    );
  });

  it("should let only whoever it is expected of add a sub-expectation, and only to an open one", () => {
    const parent = expectation(1, "sam", "bruno", "2027-01-15");
    const under = filing("berenice", "2027-01-06", { parent: "E-1" });
    expect(filingProblems(under, "bruno", { parent, team: null }, dec(18))).toEqual([]);
    expect(filingProblems(under, "sam", { parent, team: null }, dec(18))[0].message).toBe(
      "Only bruno, whom E-1 is expected of, can add a sub-expectation to it.",
    );
    const closed = go(parent, "sam", dec(18), { move: "withdraw", reason: null });
    expect(filingProblems(under, "bruno", { parent: closed, team: null }, dec(18))[0].message).toBe("E-1 is withdrawn and takes no sub-expectation.");
  });

  it("should find what is wrong with a team", () => {
    expect(teamProblems({ name: "mobile", title: "Mobile", lead: "bruno", members: [] })).toEqual([]);
    expect(teamProblems({ name: "mobile", title: "", lead: "bruno", members: ["berenice", "BERENICE"] }).map((p) => p.field)).toEqual(["title", "members[1]"]);
  });
});

describe("how it stands", () => {
  it("should say how it stands by its date", () => {
    const proposed = expectation(1, "sam", "bruno", "2027-01-15");
    expect(ownStanding(proposed, "2027-02-01")).toBe("unanswered");
    expect(daysLate(proposed, "2027-02-01")).toBeNull();
    const e = agreed(1, "2027-01-15");
    expect(ownStanding(e, "2027-01-15")).toBe("onTrack");
    expect(ownStanding(e, "2027-01-16")).toBe("late");
    expect(daysLate(e, "2027-01-19")).toBe(4);
  });

  it("should put an expectation first for whoever it waits on, and again when an agreed one is due soon", () => {
    const made = expectation(1, "sam", "bruno", "2027-01-15");
    expect(isCriticalFor(made, "bruno", dec(17))).toBe(true);
    expect(isCriticalFor(made, "sam", dec(17))).toBe(false);
    expect(responseOverdue(made, dec(18))).toBe(false);
    expect(responseOverdue(made, dec(19))).toBe(true);
    const e = agreed(1, "2027-01-15");
    expect(responseOverdue(e, noon(2027, 1, 1))).toBe(false);
    expect(isCriticalFor(e, "bruno", noon(2027, 1, 11))).toBe(false);
    expect(isCriticalFor(e, "bruno", noon(2027, 1, 12))).toBe(true);
    expect(isCriticalFor(e, "bruno", noon(2027, 1, 20))).toBe(true);
    expect(isCriticalFor(e, "sam", noon(2027, 1, 20))).toBe(false);
  });
});

/**
 * Sam expects the feature of Bruno by 15 January; Bruno expects the signer
 * of Berenice by the 6th; Berenice expects a review of Petra by the 4th. All
 * agreed.
 */
function chain(): Expectation[] {
  const agree = (e: Expectation) => go(e, e.expectedOf.kind === "person" ? e.expectedOf.login : e.expectedOf.answers, dec(19), { move: "agree" });
  const top = agree(expectation(1, "sam", "bruno", "2027-01-15"));
  const signer = agree(sub(top, 2, "berenice", "2027-01-06"));
  const review = agree(sub(signer, 3, "petra", "2027-01-04"));
  return [top, signer, review];
}

describe("the tree of sub-expectations", () => {
  it("should list sub-expectations soonest first and count depth", () => {
    const all = chain();
    all.push(sub(all[0], 4, "petra", "2027-01-03"));
    const tree = new Tree(all);
    expect(tree.children("E-1").map((e) => e.id)).toEqual(["E-4", "E-2"]);
    expect(tree.children("E-3")).toEqual([]);
    expect(tree.depth("E-1")).toBe(0);
    expect(tree.depth("E-3")).toBe(2);
    expect(tree.get("E-9")).toBeNull();
  });

  it("should be on track while everything beneath is", () => {
    const tree = new Tree(chain());
    expect(tree.standing("E-1", "2027-01-03")).toBe("onTrack");
    const trace = tree.trace("E-1", "2027-01-03")!;
    expect(trace.steps).toHaveLength(1);
    expect(trace.causes).toEqual([]);
    expect(trace.truncated).toBe(false);
  });

  it("should be at risk as soon as a sub-expectation beneath is late, and end the trace at the deepest late one", () => {
    const tree = new Tree(chain());
    // The 5th: the review (due the 4th) is late, nothing else is yet.
    const today = "2027-01-05";
    expect(tree.standing("E-3", today)).toBe("late");
    expect(tree.standing("E-2", today)).toBe("atRisk");
    expect(tree.standing("E-1", today)).toBe("atRisk");
    const trace = tree.trace("E-1", today)!;
    expect(trace.steps.map((s) => [s.expectation, s.depth, s.standing, s.troubles])).toEqual([
      ["E-1", 0, "atRisk", []],
      ["E-2", 1, "atRisk", []],
      ["E-3", 2, "late", ["late"]],
    ]);
    expect(trace.causes).toEqual(["E-3"]);
    expect(trace.steps[2].daysLate).toBe(1);
  });

  it("should trace a missed expectation to where it slipped first", () => {
    const all = chain();
    // The review arrives on the 9th, five days late.
    all[2] = go(all[2], "petra", noon(2027, 1, 9), { move: "deliver", note: null });
    all[2] = go(all[2], "berenice", noon(2027, 1, 9), { move: "confirm" });
    // Berenice says why the signer is late, and names the review.
    all[1] = go(
      all[1],
      "berenice",
      noon(2027, 1, 10),
      { move: "explain", note: "The signer could not merge without the review.", because: { kind: "expectation", expectation: "E-3" } },
      { cause: all[2], decisionExists: false },
    );
    // Bruno names a decision too. Sam closes the feature as not met.
    all[0] = go(
      all[0],
      "bruno",
      noon(2027, 1, 16),
      { move: "explain", note: "We also waited on the key choice.", because: { kind: "decision", decision: "D-15" } },
      { cause: null, decisionExists: true },
    );
    all[0] = go(all[0], "sam", noon(2027, 1, 18), { move: "miss", note: null });

    const trace = new Tree(all).trace("E-1", "2027-01-20")!;
    expect(trace.steps.map((s) => [s.expectation, s.standing, s.troubles, s.named])).toEqual([
      ["E-1", "notMet", ["notMet"], false],
      ["E-2", "late", ["late"], false],
      ["E-3", "metLate", ["metLate"], true],
    ]);
    // It slipped first at the review.
    expect(trace.causes).toEqual(["E-3"]);
    expect(trace.decisions).toEqual(["D-15"]);
    expect(trace.steps[0].daysLate).toBe(3);
    expect(trace.steps[2].daysLate).toBe(5);
    expect(trace.steps[1].explanations[0].note).toBe("The signer could not merge without the review.");
  });

  it("should end the trace at the expectation itself when nothing beneath explains it", () => {
    const tree = new Tree(chain());
    const trace = tree.trace("E-3", "2027-01-08")!;
    expect(trace.steps).toHaveLength(1);
    expect(trace.causes).toEqual(["E-3"]);
    expect(tree.trace("E-9", "2027-01-08")).toBeNull();
  });

  it("should flag a sub-expectation due after the one it serves, declined, moved or never agreed, and leave a withdrawn one out", () => {
    const top = agreed(1, "2027-01-15");
    const after = sub(top, 2, "berenice", "2027-01-20");
    const declined = go(sub(top, 3, "petra", "2027-01-10"), "petra", dec(19), { move: "decline", reason: "Not mine." });
    const tree = new Tree([top, after, declined]);
    expect(tree.standing("E-1", "2026-12-20")).toBe("atRisk");
    const trace = tree.trace("E-1", "2026-12-20")!;
    expect(trace.steps.slice(1).map((s) => [s.expectation, s.troubles])).toEqual([
      ["E-3", ["declined"]],
      ["E-2", ["dueAfterParent"]],
    ]);
    expect(trace.causes).toEqual(["E-3", "E-2"]);

    let moved = go(sub(top, 2, "berenice", "2027-01-06"), "berenice", dec(19), { move: "counter", due: "2027-01-12", reason: null });
    moved = go(moved, "bruno", dec(19), { move: "accept" });
    const silent = sub(top, 3, "petra", "2026-12-22");
    const second = new Tree([top, moved, silent]);
    // A date the two agreed to move is shown, and is no risk by itself.
    expect(second.trace("E-1", "2026-12-21")!.steps.slice(1).map((s) => [s.expectation, s.troubles])).toEqual([["E-2", ["dateMoved"]]]);
    // A date the two agreed to move is shown, but nothing slipped there.
    expect(second.trace("E-1", "2026-12-21")!.causes).toEqual([]);
    expect(second.standing("E-1", "2026-12-21")).toBe("onTrack");
    expect(second.standing("E-1", "2026-12-23")).toBe("atRisk");
    expect(second.trace("E-1", "2026-12-23")!.steps.slice(1).map((s) => [s.expectation, s.troubles])).toEqual([
      ["E-3", ["neverAgreed"]],
      ["E-2", ["dateMoved"]],
    ]);

    const gone = go(sub(top, 2, "berenice", "2027-01-20"), "bruno", dec(19), { move: "withdraw", reason: null });
    const third = new Tree([top, gone]);
    expect(third.standing("E-1", "2027-01-01")).toBe("onTrack");
    expect(third.trace("E-1", "2027-01-01")!.steps).toHaveLength(1);
  });

  it("should stop at the depth limit and say so", () => {
    const all = [go(expectation(1, "sam", "bruno", "2027-03-01"), "bruno", dec(19), { move: "agree" })];
    const people = ["berenice", "bruno"];
    for (let depth = 1; depth <= 13; depth++) {
      const of = people[(depth + 1) % 2];
      all.push(go(sub(all[all.length - 1], depth + 1, of, "2027-01-10"), of, dec(19), { move: "agree" }));
    }
    const tree = new Tree(all);
    const trace = tree.trace("E-1", "2027-01-20")!;
    expect(trace.truncated).toBe(true);
    expect(trace.steps).toHaveLength(12);
    expect(tree.depth(all[all.length - 1].id)).toBe(12);
  });
});

describe("the view", () => {
  it("should say what the viewer can do and how it stands", () => {
    const top = agreed(1, "2027-01-15");
    const late = sub(top, 2, "berenice", "2026-12-20");
    const all = [top, late];
    const tree = new Tree(all);
    const now = dec(22);
    const forBrian = expectationViewOf(top, tree, "bruno", now);
    expect(forBrian).toMatchObject({
      standing: "atRisk",
      subExpectations: ["E-2"],
      waitsOn: null,
      criticalForMe: false,
      moves: ["counter", "deliver", "explain"],
      daysLate: null,
    });
    const forBartek = expectationViewOf(late, tree, "berenice", now);
    expect(forBartek).toMatchObject({ standing: "unanswered", waitsOn: "berenice", responseOverdue: true, criticalForMe: true });
  });
});

describe("core's fixture", () => {
  it("should come out of these rules exactly as core writes it", () => {
    // Core's `expectation/wire.rs`, move by move.
    const mobile: Team = { name: "mobile", title: "Mobile", lead: "bruno", members: ["berenice"] };
    const filed: NewExpectation = {
      what: "Post-quantum identity registration is complete on iOS.",
      why: "The 5.2 wallets cannot ship without it.",
      expectedOf: { kind: "team", team: "mobile" },
      due: "2027-01-15",
      parent: null,
      project: "dashpay/platform",
      about: [
        { kind: "epic", repo: "dashpay/platform", number: 7012 },
        { kind: "decision", decision: "D-5" },
      ],
    };
    let e = fromFiling(filed, "E-7", "sam", { parent: null, team: mobile }, dec(17));
    const known: MoveContext = { cause: null, decisionExists: true };
    const moves: [string, number, Move, MoveContext][] = [
      ["bruno", 18, { move: "ask", question: "Does that include the iPad layout?" }, NO_MOVE_CONTEXT],
      ["sam", 18, { move: "answer", text: "No, phones only." }, NO_MOVE_CONTEXT],
      ["bruno", 19, { move: "counter", due: "2027-01-20", reason: "The signer lands on the 16th." }, NO_MOVE_CONTEXT],
      ["sam", 19, { move: "accept" }, NO_MOVE_CONTEXT],
      ["bruno", 28, { move: "explain", note: "The key type for voting is still open.", because: { kind: "decision", decision: "D-15" } }, known],
      ["bruno", 28, { move: "counter", due: "2027-01-27", reason: null }, NO_MOVE_CONTEXT],
    ];
    for (const [who, day, move, context] of moves) e = go(e, who, dec(day), move, context);

    // Core writes a whole second as `12:00:00Z`; a browser writes `12:00:00.000Z`. They are the same time.
    const time = (iso: string) => new Date(iso).toISOString();
    const core = fixture as unknown as Expectation;
    const expected: Expectation = {
      ...core,
      createdAt: time(core.createdAt),
      updatedAt: time(core.updatedAt),
      exchange: core.exchange.map((step) => ({ ...step, at: time(step.at) })),
    };
    expect(e).toEqual(expected);
    // Field for field, in core's order.
    expect(Object.keys(e)).toEqual(Object.keys(core));
    expect(Object.keys(e.exchange[0])).toEqual(Object.keys(core.exchange[0]));
  });
});
