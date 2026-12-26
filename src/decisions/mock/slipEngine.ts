// The mock backend's copy of core's rules for why an epic slipped
// (`crates/decisions-core/src/roadmap/slip.rs`): what is tied to the epic,
// the level, the causes with the chain of who waited on whom, who waits on
// whose answer now, and what happened in time order. Only the mock uses this;
// the UI shows the backend's `EpicSlip` as it is sent and never works any of
// it out. Held to core's fixture `epic-slip.json`.
//
// A day is `YYYY-MM-DD`; a time is passed through as the record holds it, or
// written as core writes the start of a day (`2027-01-05T00:00:00Z`). The
// current time is always a parameter, as in core.

import type {
  Decision,
  DecisionId,
  Epic,
  EpicSlip,
  EpicView,
  Expectation,
  ExpectationId,
  Login,
  SlipCause,
  SlipDecision,
  SlipEvent,
  SlipExpectation,
  SlipLevel,
  SlipWait,
  Standing,
  Trouble,
} from "../types";
import { isOpenStatus } from "./engine";
import {
  MAX_TRACE_DEPTH,
  Tree,
  answers,
  dayOf,
  daysBetween,
  daysLate,
  numberOf,
  ownStanding,
  responseOverdue,
  troublesOf,
  waitingSince,
  waitsOn,
} from "./expectationEngine";
import { askedPerson, isOpenQuestion, questionNumber, questionResponseOverdue, questionWaitingSince, questionWaitsOn } from "./questionEngine";
import { decisionIsTied, epicViewOf, expectationIsTied, itemStatesOf, questionIsTied, tasksOf, type RoadmapWorld } from "./roadmapEngine";

// Core's `limits.rs`.
export const MAX_SLIP_EVENTS = 200;

const DAY_MS = 86_400_000;
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const ms = (time: string) => Date.parse(time);
const decisionNumber = (id: DecisionId) => Number(id.slice(2)) || 0;

/** Core's `day_after`: the start of the day after `day`, in UTC, as core writes it. */
function dayAfter(day: string): string {
  return `${new Date(ms(`${day}T00:00:00Z`) + DAY_MS).toISOString().slice(0, 10)}T00:00:00Z`;
}

/** Core's `late_by`: whole days `day` is after `due`, when it is. */
function lateBy(due: string, day: string): number | null {
  const days = daysBetween(due, day);
  return days >= 1 ? days : null;
}

/** The earlier of two times, as the record wrote it. */
const earlier = (a: string, b: string) => (ms(b) < ms(a) ? b : a);
const later = (a: string, b: string) => (ms(b) > ms(a) ? b : a);

/** Core's `date_set_at`: when the date in force was last set. */
function dateSetAt(e: Expectation): string {
  for (let i = e.exchange.length - 1; i >= 0; i--) {
    const step = e.exchange[i];
    if (step.kind === "proposed" || step.kind === "accepted") return step.at;
  }
  return e.createdAt;
}

/** Core's `slipped_at`: the earliest moment among the troubles that are a risk. One late now slipped when the first of its dates passed (`firstPassed`). */
function slippedAt(e: Expectation, troubles: readonly Trouble[], parent: Expectation | null, firstPassed: string | null): string {
  let found: string | null = null;
  for (const trouble of troubles) {
    let at: string | null = null;
    switch (trouble) {
      case "late":
      case "notMet":
      case "metLate":
      case "neverAgreed":
        at = dayAfter(firstPassed != null && firstPassed < e.due ? firstPassed : e.due);
        break;
      case "declined":
        at = [...e.exchange].reverse().find((step) => step.kind === "declined")?.at ?? e.updatedAt;
        break;
      case "dueAfterParent":
        at = parent ? later(dateSetAt(e), dateSetAt(parent)) : null;
        break;
      case "dateMoved":
        break;
    }
    if (at != null) found = found == null ? at : earlier(found, at);
  }
  return found ?? e.updatedAt;
}

/** Core's `has_tied_ancestor`. */
function hasTiedAncestor(e: Expectation, tree: Tree, tied: ReadonlySet<ExpectationId>): boolean {
  let depth = 0;
  let at = e.parent;
  while (at && depth < MAX_TRACE_DEPTH) {
    if (tied.has(at)) return true;
    at = tree.get(at)?.parent ?? null;
    depth += 1;
  }
  return false;
}

/** Core's `chain`: from `root` down to `cause`. */
function chainOf(tree: Tree, root: ExpectationId, cause: ExpectationId): ExpectationId[] {
  const chain = [cause];
  let at = cause;
  while (at !== root && chain.length <= MAX_TRACE_DEPTH) {
    const parent = tree.get(at)?.parent;
    if (!parent) break;
    chain.push(parent);
    at = parent;
  }
  return chain.reverse();
}

/** Core's `below`: everything under `root`, down to the depth a trace follows, walking through withdrawn ones as the trace does. */
function below(tree: Tree, root: Expectation): Expectation[] {
  const found = [root];
  const seen = new Set([root.id]);
  for (let next = 0; next < found.length; next++) {
    const at = found[next];
    if (Math.max(0, tree.depth(at.id) - tree.depth(root.id)) + 1 >= MAX_TRACE_DEPTH) continue;
    for (const child of tree.children(at.id)) {
      if (!seen.has(child.id)) {
        seen.add(child.id);
        found.push(child);
      }
    }
  }
  return found;
}

const PAST_DUE: readonly Trouble[] = ["late", "notMet", "metLate", "neverAgreed"];

/** Core's `expectation_events`: what happened to it, read from its exchange. Returns the first of its dates that passed before it was met. */
function expectationEvents(e: Expectation, troubles: readonly Trouble[], events: SlipEvent[]): string | null {
  const id = e.id;
  let due: string | null = null;
  let agreed = false;
  // The date in force when its day ended, and whether it was agreed then.
  let ended = null as { day: string; agreed: boolean } | null;
  let offer: { by: Login; reason: string | null } | null = null;
  let delivered: string | null = null;
  const passed: string[] = [];
  const agreedWhenItEnded = (day: string) => (ended != null && ended.day === day ? ended.agreed : agreed);

  const moved = (from: string, to: string, at: string, by: Login, offeredBy: Login | null, reason: string | null) => {
    // A date replaced after its day is over passed before it was met, agreed or not as it was when its day ended.
    if (dayOf(ms(at)) > from && !passed.includes(from)) {
      passed.push(from);
      events.push({ kind: "datePassed", expectation: id, at: dayAfter(from), due: from, agreed: agreedWhenItEnded(from) });
    }
    events.push({ kind: "dateMoved", expectation: id, at, by, offeredBy, from, to, days: daysBetween(from, to), agreed, reason });
  };

  for (const step of e.exchange) {
    if (due != null && dayOf(ms(step.at)) > due && ended?.day !== due) ended = { day: due, agreed };
    switch (step.kind) {
      case "proposed": {
        const asked: string = step.due ?? e.firstDue;
        if (due != null && due !== asked) moved(due, asked, step.at, step.by, null, step.note);
        due = asked;
        agreed = false;
        offer = null;
        break;
      }
      case "countered":
        offer = { by: step.by, reason: step.note };
        break;
      case "accepted": {
        const to: string = step.due ?? due ?? e.due;
        if (due != null && due !== to) moved(due, to, step.at, step.by, offer?.by ?? null, offer?.reason ?? null);
        due = to;
        agreed = true;
        offer = null;
        break;
      }
      case "agreed":
        agreed = true;
        break;
      case "held":
        offer = null;
        break;
      case "declined":
        agreed = false;
        events.push({ kind: "declined", expectation: id, at: step.at, by: step.by, reason: step.note });
        break;
      case "delivered": {
        const day = dayOf(ms(step.at));
        delivered = day;
        events.push({ kind: "delivered", expectation: id, at: step.at, by: step.by, daysLate: due == null ? null : lateBy(due, day) });
        break;
      }
      case "notYet":
        delivered = null;
        events.push({ kind: "notYet", expectation: id, at: step.at, by: step.by, reason: step.note });
        break;
      case "confirmed": {
        const on = delivered ?? dayOf(ms(step.at));
        events.push({ kind: "met", expectation: id, at: step.at, by: step.by, on, daysLate: due == null ? null : lateBy(due, on) });
        break;
      }
      case "missed":
        events.push({ kind: "notMet", expectation: id, at: step.at, by: step.by, note: step.note });
        break;
      case "explained":
        events.push({ kind: "explained", expectation: id, at: step.at, by: step.by, note: step.note ?? "", because: step.because });
        break;
      case "asked":
      case "answered":
      case "withdrawn":
        break;
    }
  }

  // The date in force passed before it was met.
  if (troubles.some((trouble) => PAST_DUE.includes(trouble)) && !passed.includes(e.due)) {
    passed.push(e.due);
    events.push({ kind: "datePassed", expectation: id, at: dayAfter(e.due), due: e.due, agreed: agreedWhenItEnded(e.due) });
  }
  return passed.length === 0 ? null : passed.reduce((a, b) => (b < a ? b : a));
}

const causeRank = (cause: SlipCause): [number, number] =>
  cause.kind === "expectation" ? [0, numberOf(cause.expectation)] : [1, decisionNumber(cause.decision)];

function waitRank(wait: SlipWait): [number, number] {
  switch (wait.about.kind) {
    case "expectation":
      return [0, numberOf(wait.about.expectation)];
    case "question":
      return [1, questionNumber(wait.about.question)];
    case "decision":
      return [2, decisionNumber(wait.about.decision)];
    default:
      return [3, wait.about.number];
  }
}

const byRank = (a: [number, number], b: [number, number]) => a[0] - b[0] || a[1] - b[1];

/** Core's `level`: never "on track" while the causes say where it slipped. */
function levelOf(
  tied: readonly Expectation[],
  tree: Tree,
  today: string,
  causes: readonly SlipCause[],
  listed: readonly SlipExpectation[],
  decisions: readonly SlipDecision[],
): SlipLevel {
  const standings: [Standing, Expectation][] = tied.map((e) => [tree.standing(e.id, today) ?? ownStanding(e, today), e]);
  const stillInTrouble = (cause: SlipCause) => {
    if (cause.kind === "expectation") {
      const found = listed.find((e) => e.id === cause.expectation);
      return found != null && found.standing !== "met" && found.standing !== "metLate";
    }
    return decisions.find((d) => d.id === cause.decision)?.open === true;
  };
  if (standings.some(([s]) => s === "late" || s === "notMet")) return "late";
  if (
    standings.some(([s, e]) => s === "atRisk" || s === "declined" || (s === "unanswered" && today > e.due)) ||
    decisions.some((d) => d.inTheWay && d.daysLate != null) ||
    causes.some(stillInTrouble)
  ) {
    return "atRisk";
  }
  if (standings.some(([s]) => s === "metLate") || causes.length > 0) return "metLate";
  return standings.length === 0 ? "noDates" : "onTrack";
}

/** Core's `EpicSlip::of`: why `epic` slipped among every record the register holds, at `now`. */
export function epicSlipOf(epic: Epic, world: RoadmapWorld, now: number, tree: Tree = new Tree(world.expectations)): EpicSlip {
  const today = dayOf(now);
  const nowText = new Date(now).toISOString();
  const tied = world.expectations
    .filter((e) => e.state.state !== "withdrawn" && expectationIsTied(epic, e))
    .sort((a, b) => numberOf(a.id) - numberOf(b.id));
  const tiedIds = new Set(tied.map((e) => e.id));
  // A tied expectation beneath another tied one is in that one's trace already.
  const roots = tied.filter((e) => !hasTiedAncestor(e, tree, tiedIds));

  let truncated = false;
  const listed: SlipExpectation[] = [];
  const listedIds = new Set<ExpectationId>();
  const causes: SlipCause[] = [];
  const named: { decision: DecisionId; by: ExpectationId; at: string }[] = [];
  let events: SlipEvent[] = [];

  for (const root of roots) {
    const trace = tree.trace(root.id, today);
    if (!trace) continue;
    truncated ||= trace.truncated;
    for (const step of trace.steps) {
      if (listedIds.has(step.expectation)) continue;
      listedIds.add(step.expectation);
      const record = tree.get(step.expectation);
      if (!record) continue;
      for (const explanation of step.explanations) {
        if (explanation.because?.kind === "decision") named.push({ decision: explanation.because.decision, by: record.id, at: explanation.at });
      }
      const firstPassed = expectationEvents(record, step.troubles, events);
      const parentRecord = step.depth === 0 || !record.parent ? null : tree.get(record.parent);
      if (trace.causes.includes(step.expectation)) {
        causes.push({ kind: "expectation", expectation: record.id, at: slippedAt(record, step.troubles, parentRecord, firstPassed), chain: chainOf(tree, root.id, record.id) });
      }
      listed.push({
        id: record.id,
        what: step.what,
        expectedBy: step.expectedBy,
        expectedOf: step.expectedOf,
        parent: record.parent ?? null,
        tied: tiedIds.has(record.id),
        due: step.due,
        firstDue: step.firstDue,
        standing: step.standing,
        daysLate: step.daysLate,
        troubles: step.troubles,
      });
    }
  }

  // Who waits on whose answer now, beneath each expectation tied to it. One listed only because it waits counts
  // below too: a decision it is about is one the epic waits on.
  const waits: SlipWait[] = [];
  for (const root of roots) {
    for (const e of below(tree, root)) {
      const on = waitsOn(e);
      if (on == null) continue;
      waits.push({
        about: { kind: "expectation", expectation: e.id },
        what: e.what,
        on,
        by: same(on, answers(e)) ? e.expectedBy : answers(e),
        since: waitingSince(e),
        overdue: responseOverdue(e, now),
      });
      if (!listedIds.has(e.id)) {
        listedIds.add(e.id);
        const parent = e.id === root.id || !e.parent ? null : tree.get(e.parent);
        listed.push({
          id: e.id,
          what: e.what,
          expectedBy: e.expectedBy,
          expectedOf: e.expectedOf,
          parent: e.parent ?? null,
          tied: tiedIds.has(e.id),
          due: e.due,
          firstDue: e.firstDue,
          standing: tree.standing(e.id, today) ?? ownStanding(e, today),
          daysLate: daysLate(e, today),
          troubles: troublesOf(e, parent, today),
        });
      }
    }
  }
  // The decisions that are in its way or held it up.
  const about = new Set<DecisionId>();
  for (const entry of listed) {
    for (const thing of tree.get(entry.id)?.about ?? []) if (thing.kind === "decision") about.add(thing.decision);
  }
  const held: SlipDecision[] = [];
  const ordered = world.decisions.filter((d) => d.id.startsWith("D-")).sort((a, b) => decisionNumber(a.id) - decisionNumber(b.id));
  for (const decision of ordered) {
    const isTied = decisionIsTied(epic, decision);
    const namedBy: ExpectationId[] = [];
    for (const entry of named) if (entry.decision === decision.id && !namedBy.includes(entry.by)) namedBy.push(entry.by);
    const isAbout = about.has(decision.id);
    if (!isTied && namedBy.length === 0 && !isAbout) continue;
    const open = isOpenStatus(decision.status);
    const decidedAt = decision.outcome?.decidedAt ?? null;
    const end = decidedAt ?? (open ? nowText : null);
    const lateDays = decision.dueAt && end ? lateBy(dayOf(ms(decision.dueAt)), dayOf(ms(end))) : null;
    const inTheWay = open && isTied;
    if (!(inTheWay || namedBy.length > 0 || lateDays != null || (open && isAbout))) continue;
    const firstNamed = named.filter((entry) => entry.decision === decision.id).reduce<string | null>((a, entry) => (a == null ? entry.at : earlier(a, entry.at)), null);
    const lateAt = decision.dueAt && lateDays != null ? dayAfter(dayOf(ms(decision.dueAt))) : null;
    const causeAt = lateAt ?? firstNamed;
    if (causeAt != null) causes.push({ kind: "decision", decision: decision.id, at: causeAt });
    if (lateAt != null && decision.dueAt) events.push({ kind: "decisionLate", decision: decision.id, at: lateAt, neededBy: decision.dueAt });
    if (decision.outcome) {
      events.push({ kind: "decided", decision: decision.id, at: decision.outcome.decidedAt, by: decision.outcome.decidedBy, daysLate: lateDays });
    }
    held.push({
      id: decision.id,
      question: decision.question,
      decider: decision.decider,
      open,
      inTheWay,
      namedBy,
      neededBy: decision.dueAt ?? null,
      decidedAt,
      daysLate: lateDays,
    });
  }

  for (const q of world.questions.filter((q) => isOpenQuestion(q) && questionIsTied(epic, q))) {
    const on = questionWaitsOn(q);
    if (on == null) continue;
    waits.push({
      about: { kind: "question", question: q.id },
      what: q.question,
      on,
      by: same(on, askedPerson(q)) ? q.askedBy : askedPerson(q),
      since: questionWaitingSince(q),
      overdue: questionResponseOverdue(q, now),
    });
  }
  for (const decision of held.filter((d) => d.open)) {
    const record: Decision | undefined = world.decisions.find((d) => d.id === decision.id);
    waits.push({
      about: { kind: "decision", decision: decision.id },
      what: decision.question,
      on: decision.decider,
      by: null,
      since: record?.createdAt ?? nowText,
      overdue: decision.daysLate != null,
    });
  }
  waits.sort((a, b) => ms(a.since) - ms(b.since) || byRank(waitRank(a), waitRank(b)));

  causes.sort((a, b) => ms(a.at) - ms(b.at) || byRank(causeRank(a), causeRank(b)));
  // Oldest first; what happened at the same time stays in the order it was read.
  events = events.map((event, index) => ({ event, index })).sort((a, b) => ms(a.event.at) - ms(b.event.at) || a.index - b.index).map(({ event }) => event);
  if (events.length > MAX_SLIP_EVENTS) {
    events = events.slice(events.length - MAX_SLIP_EVENTS);
    truncated = true;
  }

  return {
    level: levelOf(tied, tree, today, causes, listed, held),
    causes,
    waits,
    events,
    expectations: listed,
    decisions: held,
    truncated,
  };
}

/** Core's `EpicView::one`: the view of one epic as an answer about it gives it, with why it slipped. */
export function oneEpicViewOf(epic: Epic, world: RoadmapWorld, now: number): EpicView {
  const tree = new Tree(world.expectations);
  return {
    ...epicViewOf(epic, world, now, tree),
    itemStates: itemStatesOf(epic, world),
    tasks: tasksOf(epic, world),
    slip: epicSlipOf(epic, world, now, tree),
  };
}
