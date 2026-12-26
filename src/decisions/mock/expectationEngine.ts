// The mock backend's copy of core's rules for expectations
// (`crates/decisions-core/src/expectation/`): how one is filed (`mod.rs`),
// the one table of moves and whose each is (`moves.rs`), the tree of
// sub-expectations with "at risk" and the trace (`trace.rs`), and the view
// worked out for a caller (`api/expectations.rs`). Only the mock uses this;
// the UI shows what the backend's views say and never works a rule out
// itself. Every refusal carries core's code and core's sentence.
//
// A day is `YYYY-MM-DD`, so two days compare as text. The current time is
// always a parameter, as in core.

import { DecisionsError } from "../api";
// Core's `MoveKind::label`, which the screens show too.
import { MOVE_KIND_LABEL } from "../lib/expectationText";
import type {
  Cause,
  Expectation,
  ExpectationId,
  ExpectationView,
  Explanation,
  Login,
  Move,
  MoveKind,
  NewExpectation,
  Problem,
  Role,
  SetByAgent,
  Standing,
  State,
  Step,
  Team,
  Trace,
  TraceStep,
  Trouble,
} from "../types";

// Core's `limits.rs`.
export const MAX_EXPECTATION_CHARS = 300;
export const MAX_EXPECTATION_TEXT_CHARS = 2000;
export const MAX_EXPECTATION_ABOUT = 20;
export const MAX_EXPECTATION_STEPS = 200;
export const MAX_NAME_CHARS = 100;
export const MAX_TEAM_MEMBERS = 200;
export const EXPECTATION_RESPONSE_DAYS = 2;
export const EXPECTATION_DUE_SOON_DAYS = 3;
export const MAX_TRACE_DEPTH = 12;

const DAY_MS = 86_400_000;

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** The day it is in UTC, as core's `now.date_naive()`. */
export function dayOf(now: number): string {
  return new Date(now).toISOString().slice(0, 10);
}

/** Whole days from `from` to `to`; negative when `to` is the earlier day. */
export function daysBetween(from: string, to: string): number {
  return Math.round((Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / DAY_MS);
}

/** True for a day that exists, written `YYYY-MM-DD`. */
export function isDay(text: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text)) return false;
  const t = Date.parse(`${text}T00:00:00Z`);
  return !Number.isNaN(t) && new Date(t).toISOString().slice(0, 10) === text;
}

/** Core's `ExpectationId::number`. */
export function numberOf(id: ExpectationId): number {
  return Number(id.slice(2)) || 1;
}

// ---------------------------------------------------------------------------
// The record (mod.rs).
// ---------------------------------------------------------------------------

/** Core's `Party::answers`. */
export function answers(e: Pick<Expectation, "expectedOf">): Login {
  return e.expectedOf.kind === "person" ? e.expectedOf.login : e.expectedOf.answers;
}

/** Core's `State::label`. */
export function stateLabel(state: State): string {
  switch (state.state) {
    case "proposed":
      return "waiting for an answer";
    case "asked":
      return "waiting for a reply to a follow-up";
    case "countered":
      return "waiting on another date that was offered";
    case "agreed":
      return "agreed";
    case "delivered":
      return "reported done";
    case "met":
      return "met";
    case "notMet":
      return "not met";
    case "declined":
      return "declined";
    case "withdrawn":
      return "withdrawn";
  }
}

/** Core's `Expectation::is_open`. */
export function isOpen(e: Pick<Expectation, "state">): boolean {
  return ["proposed", "asked", "countered", "agreed", "delivered"].includes(e.state.state);
}

/** Core's `Expectation::is_parent_of`. */
function isParentOf(parent: Expectation, child: Expectation): boolean {
  return child.parent === parent.id;
}

/** Core's `Expectation::waits_on`. */
export function waitsOn(e: Expectation): Login | null {
  switch (e.state.state) {
    case "proposed":
      return answers(e);
    case "asked":
    case "countered":
    case "delivered":
      return e.expectedBy;
    default:
      return null;
  }
}

/** Core's `Expectation::waiting_since`: the time of the last step. */
export function waitingSince(e: Expectation): string {
  return e.exchange[e.exchange.length - 1]?.at ?? e.createdAt;
}

/** Core's `Expectation::response_overdue`. */
export function responseOverdue(e: Expectation, now: number): boolean {
  return waitsOn(e) != null && Math.trunc((now - Date.parse(waitingSince(e))) / DAY_MS) >= EXPECTATION_RESPONSE_DAYS;
}

/** Core's `Expectation::is_commitment`: the two have agreed on it, whatever happened after. */
export function isCommitment(e: Pick<Expectation, "state">): boolean {
  const s = e.state;
  return s.state === "agreed" || s.state === "delivered" || (s.state === "countered" && s.agreed) || s.state === "met" || s.state === "notMet";
}

const agreedNow = (state: State) => state.state === "agreed" || (state.state === "countered" && state.agreed);

/** Core's `Expectation::is_critical_for`. */
export function isCriticalFor(e: Expectation, who: Login, now: number): boolean {
  const waits = waitsOn(e);
  if (waits != null && same(waits, who)) return true;
  return same(answers(e), who) && agreedNow(e.state) && daysBetween(dayOf(now), e.due) <= EXPECTATION_DUE_SOON_DAYS;
}

/** Core's `Expectation::delivered_on`. */
function deliveredOn(e: Expectation): string | null {
  for (let i = e.exchange.length - 1; i >= 0; i--) {
    if (e.exchange[i].kind === "delivered") return e.exchange[i].at.slice(0, 10);
  }
  return null;
}

/** Core's `Expectation::standing`: by itself, so never "at risk". */
export function ownStanding(e: Expectation, today: string): Standing {
  const s = e.state;
  switch (s.state) {
    case "proposed":
    case "asked":
      return "unanswered";
    case "countered":
      if (!s.agreed) return "unanswered";
      return today > e.due ? "late" : "onTrack";
    case "agreed":
      return today > e.due ? "late" : "onTrack";
    case "delivered":
      // Reported done: what counts is the day of the report.
      return (deliveredOn(e) ?? today) > e.due ? "late" : "onTrack";
    case "met":
      return s.on > e.due ? "metLate" : "met";
    case "notMet":
      return "notMet";
    case "declined":
      return "declined";
    case "withdrawn":
      return "withdrawn";
  }
}

/** Core's `Expectation::days_late`. */
export function daysLate(e: Expectation, today: string): number | null {
  let end: string;
  switch (ownStanding(e, today)) {
    case "late":
      end = e.state.state === "delivered" ? (deliveredOn(e) ?? today) : today;
      break;
    case "metLate":
      end = e.state.state === "met" ? e.state.on : today;
      break;
    case "notMet": {
      const missed = [...e.exchange].reverse().find((step) => step.kind === "missed");
      end = missed ? missed.at.slice(0, 10) : today;
      break;
    }
    default:
      return null;
  }
  return Math.max(0, daysBetween(e.due, end));
}

// ---------------------------------------------------------------------------
// Filing (mod.rs).
// ---------------------------------------------------------------------------

/** What a store looked up for a filing: the parent and the team it names, when it has them. */
export interface FilingContext {
  parent: Expectation | null;
  team: Team | null;
}

function tooLong(problems: Problem[], field: string, what: string, text: string, max: number) {
  const length = [...text].length;
  if (length > max) problems.push({ field, message: `${what} is ${length} characters long; the most is ${max}.` });
}

/** Core's `About::describe`. */
function aboutText(about: NewExpectation["about"][number]): string {
  switch (about.kind) {
    case "epic":
      return `epic ${about.repo}#${about.number}`;
    case "issue":
      return `issue ${about.repo}#${about.number}`;
    case "pullRequest":
      return `pull request ${about.repo}#${about.number}`;
    case "decision":
      return `decision ${about.decision}`;
  }
}

const sameAbout = (a: NewExpectation["about"][number], b: NewExpectation["about"][number]) =>
  a.kind === b.kind &&
  (a.kind === "decision" && b.kind === "decision"
    ? a.decision === b.decision
    : a.kind !== "decision" && b.kind !== "decision" && same(a.repo, b.repo) && a.number === b.number);

/** Core's `NewExpectation::problems`: everything wrong with the filing, not only the first thing. */
export function filingProblems(filing: NewExpectation, by: Login, context: FilingContext, now: number): Problem[] {
  const problems: Problem[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });

  const what = filing.what.trim();
  if (!what) add("what", "What is expected is empty.");
  else {
    if (what.includes("\n")) add("what", "What is expected must be one line.");
    tooLong(problems, "what", "What is expected", what, MAX_EXPECTATION_CHARS);
  }
  tooLong(problems, "why", "The context", filing.why, MAX_EXPECTATION_TEXT_CHARS);

  const of = filing.expectedOf;
  if (of.kind === "person") {
    if (same(of.login, by)) add("expectedOf", "An expectation is of someone else. Name another person or a team.");
  } else if (context.team && context.team.name === of.team) {
    if (same(context.team.lead, by)) {
      add("expectedOf", `You answer for the ${of.team} team yourself. Name the person you expect it of.`);
    }
  } else {
    add("expectedOf", `There is no team named ${of.team}.`);
  }

  if (filing.due < dayOf(now)) add("due", "The date has already passed.");

  if (filing.parent) {
    const found = context.parent && context.parent.id === filing.parent ? context.parent : null;
    if (!found) add("parent", `There is no expectation ${filing.parent}.`);
    else if (!isOpen(found)) add("parent", `${filing.parent} is ${stateLabel(found.state)} and takes no sub-expectation.`);
    else if (!same(answers(found), by)) {
      add("parent", `Only ${answers(found)}, whom ${filing.parent} is expected of, can add a sub-expectation to it.`);
    }
  }

  if (filing.about.length > MAX_EXPECTATION_ABOUT) {
    add("about", `There are ${filing.about.length} things it is about; the most is ${MAX_EXPECTATION_ABOUT}.`);
  }
  filing.about.forEach((about, index) => {
    if (about.kind !== "decision" && about.number === 0) add(`about[${index}].number`, "The number must be above zero.");
    if (filing.about.slice(0, index).some((earlier) => sameAbout(earlier, about))) {
      add(`about[${index}]`, `The ${aboutText(about)} is listed twice.`);
    }
  });
  return problems;
}

/** Core's `ApiError::invalid`. */
export function invalid(problems: Problem[]): DecisionsError {
  const first = problems[0] ? `${problems[0].field}: ${problems[0].message}` : "";
  const message =
    problems.length === 0
      ? "What was sent is not acceptable."
      : problems.length === 1
        ? first
        : `${problems.length} things need fixing. The first: ${first}`;
  return new DecisionsError({ code: "invalid_input", message, problems });
}

/**
 * Core's `Expectation::from_filing`: proposed at version 1, the proposal as
 * the first step, a team expectation addressed to the team's lead. The
 * caller has checked `filingProblems` first.
 */
export function fromFiling(filing: NewExpectation, id: ExpectationId, by: Login, context: FilingContext, now: number): Expectation {
  const at = new Date(now).toISOString();
  const of = filing.expectedOf;
  if (of.kind === "team" && !context.team) throw invalid([{ field: "expectedOf", message: `There is no team named ${of.team}.` }]);
  return {
    id,
    what: filing.what.trim(),
    why: filing.why.trim(),
    expectedBy: by,
    expectedOf: of.kind === "person" ? { kind: "person", login: of.login } : { kind: "team", team: of.team, answers: context.team!.lead },
    due: filing.due,
    firstDue: filing.due,
    parent: filing.parent,
    project: filing.project,
    about: filing.about,
    state: { state: "proposed" },
    exchange: [{ kind: "proposed", by, at, due: filing.due, note: null, because: null }],
    version: 1,
    createdAt: at,
    updatedAt: at,
  };
}

/**
 * Core's `Expectation::from_filing_by_agent`: the same expectation in every
 * way, with the mark of the agent that set it in `by`'s name. The register
 * makes it only for a call from an agent's device; the mock's own calls
 * are a person's, so only its made-up data uses this.
 */
export function fromFilingByAgent(filing: NewExpectation, id: ExpectationId, by: Login, agent: SetByAgent, context: FilingContext, now: number): Expectation {
  const made = fromFiling(filing, id, by, context, now);
  made.exchange[0].setByAgent = agent;
  return { ...made, setByAgent: agent };
}

// ---------------------------------------------------------------------------
// Moves (moves.rs).
// ---------------------------------------------------------------------------

/** Core's `MoveKind::ALL`: every kind, in the order a screen offers them. */
export const MOVE_KINDS: readonly MoveKind[] = [
  "agree",
  "counter",
  "ask",
  "decline",
  "answer",
  "accept",
  "hold",
  "propose",
  "deliver",
  "confirm",
  "notYet",
  "miss",
  "explain",
  "withdraw",
];

/** Core's `MoveKind::role`: whose move it is. */
export const MOVE_ROLE: Record<MoveKind, Role> = {
  agree: "expectedOf",
  decline: "expectedOf",
  ask: "expectedOf",
  counter: "expectedOf",
  deliver: "expectedOf",
  explain: "expectedOf",
  answer: "expectedBy",
  accept: "expectedBy",
  hold: "expectedBy",
  propose: "expectedBy",
  notYet: "expectedBy",
  confirm: "expectedBy",
  miss: "expectedBy",
  withdraw: "expectedBy",
};

/** Core's `MoveKind::fits`: whether an expectation in `state` takes the move at all. */
export function fits(kind: MoveKind, state: State): boolean {
  const s = state.state;
  const counteredAgreed = state.state === "countered" && state.agreed;
  switch (kind) {
    case "agree":
    case "decline":
    case "ask":
      return s === "proposed";
    case "counter":
      return s === "proposed" || s === "agreed" || s === "countered";
    case "answer":
      return s === "asked";
    case "accept":
    case "hold":
      return s === "countered";
    case "propose":
      return s === "proposed" || s === "asked" || (s === "countered" && !counteredAgreed) || s === "declined";
    case "deliver":
      return s === "agreed";
    case "notYet":
      return s === "delivered";
    case "confirm":
      return s === "agreed" || s === "delivered";
    case "miss":
      return s === "agreed" || s === "delivered" || counteredAgreed;
    case "explain":
      return s === "agreed" || s === "delivered" || counteredAgreed || s === "met" || s === "notMet";
    case "withdraw":
      return s !== "met" && s !== "notMet" && s !== "withdrawn";
  }
}

/** Core's `Expectation::person`. */
export function personOf(e: Expectation, role: Role): Login {
  return role === "expectedBy" ? e.expectedBy : answers(e);
}

/** Core's `Expectation::moves_for`. "Close as not met" is offered only once the date has passed. */
export function movesFor(e: Expectation, who: Login, now: number): MoveKind[] {
  return MOVE_KINDS.filter((kind) => same(personOf(e, MOVE_ROLE[kind]), who) && fits(kind, e.state))
    .filter((kind) => kind !== "miss" || dayOf(now) > e.due)
    .filter((kind) => kind !== "explain" || hasSomethingToExplain(e));
}

/** Core's `has_something_to_explain`: false for an expectation that was met in time. */
function hasSomethingToExplain(e: Expectation): boolean {
  return !(e.state.state === "met" && e.state.on <= e.due);
}

/** What a store looked up for a move: the expectation an explanation names, and whether the decision it names exists. */
export interface MoveContext {
  cause: Expectation | null;
  decisionExists: boolean;
}

export const NO_MOVE_CONTEXT: MoveContext = { cause: null, decisionExists: false };

/** Core's `apply_by_agent`. Only the newly appended step gets the mark. */
export function applyMoveByAgent(e: Expectation, move: Move, who: Login, agent: SetByAgent, expectedVersion: number, context: MoveContext, now: number): Expectation {
  const moved = applyMove(e, move, who, expectedVersion, context, now);
  moved.exchange[moved.exchange.length - 1].setByAgent = agent;
  return moved;
}

/**
 * Core's `Expectation::apply`, with the refusal already as the API says it
 * (`From<MoveError> for ApiError`). Answers with the expectation after the
 * move: the new state, the step at the end of the exchange, the version one
 * higher. On a refusal nothing has changed.
 */
export function applyMove(e: Expectation, move: Move, who: Login, expectedVersion: number, context: MoveContext, now: number): Expectation {
  if (e.version !== expectedVersion) {
    throw new DecisionsError({
      code: "version_conflict",
      message: `The expectation has changed since it was read: it is at version ${e.version}, not ${expectedVersion}.`,
      currentVersion: e.version,
    });
  }
  const kind = move.move;
  const role = MOVE_ROLE[kind];
  const owner = personOf(e, role);
  if (!same(owner, who)) {
    throw new DecisionsError({
      code: "not_allowed",
      message: `Only ${owner}, ${role === "expectedBy" ? "who expects it" : "whom it is expected of"}, can do this.`,
    });
  }
  if (!fits(kind, e.state)) {
    throw new DecisionsError({
      code: "invalid_transition",
      message: `"${MOVE_KIND_LABEL[kind]}" is not possible for an expectation that is ${stateLabel(e.state)}.`,
    });
  }
  const today = dayOf(now);
  if (kind === "miss" && today <= e.due) {
    throw new DecisionsError({ code: "invalid_transition", message: `It can be closed as not met only after ${e.due}.` });
  }
  if (kind === "explain" && !hasSomethingToExplain(e)) {
    throw new DecisionsError({ code: "invalid_transition", message: '"Say why" is not possible for an expectation that is met in time.' });
  }

  const problems: Problem[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });
  if (e.exchange.length >= MAX_EXPECTATION_STEPS) {
    add("exchange", `This expectation already has ${MAX_EXPECTATION_STEPS} steps. Withdraw it and file a new one.`);
  }
  /** Text that must be there. */
  const needed = (field: string, what: string, text: string): string => {
    if (!text.trim()) add(field, `${what} is empty.`);
    else tooLong(problems, field, what, text, MAX_EXPECTATION_TEXT_CHARS);
    return text.trim();
  };
  /** Text that may be left out. */
  const optional = (field: string, what: string, text: string | null): string | null => {
    const trimmed = text?.trim() ?? "";
    if (!trimmed) return null;
    tooLong(problems, field, what, trimmed, MAX_EXPECTATION_TEXT_CHARS);
    return trimmed;
  };

  // As the expectation spells the login.
  const step: Step = { kind: "agreed", by: owner, at: new Date(now).toISOString(), due: null, note: null, because: null };
  let due = e.due;
  let state: State;
  switch (move.move) {
    case "agree":
      step.kind = "agreed";
      step.due = e.due;
      state = { state: "agreed" };
      break;
    case "decline":
      step.kind = "declined";
      step.note = needed("reason", "The reason", move.reason);
      state = { state: "declined" };
      break;
    case "ask":
      step.kind = "asked";
      step.note = needed("question", "The follow-up", move.question);
      state = { state: "asked" };
      break;
    case "counter":
      step.kind = "countered";
      step.due = move.due;
      step.note = optional("reason", "The reason", move.reason);
      if (move.due === e.due) add("due", "That is the date already in force.");
      else if (move.due < today) add("due", "The date has already passed.");
      state = { state: "countered", due: move.due, agreed: agreedNow(e.state) };
      break;
    case "answer":
      step.kind = "answered";
      step.note = needed("text", "The reply", move.text);
      state = { state: "proposed" };
      break;
    case "accept":
      step.kind = "accepted";
      if (e.state.state === "countered") due = e.state.due;
      step.due = due;
      state = { state: "agreed" };
      break;
    case "hold":
      step.kind = "held";
      step.due = e.due;
      step.note = optional("reason", "The reason", move.reason);
      state = e.state.state === "countered" && e.state.agreed ? { state: "agreed" } : { state: "proposed" };
      break;
    case "propose":
      step.kind = "proposed";
      step.due = move.due;
      step.note = optional("note", "The note", move.note);
      if (move.due < today) add("due", "The date has already passed.");
      due = move.due;
      state = { state: "proposed" };
      break;
    case "deliver":
      step.kind = "delivered";
      step.note = optional("note", "The note", move.note);
      state = { state: "delivered" };
      break;
    case "notYet":
      step.kind = "notYet";
      step.note = needed("reason", "The reason", move.reason);
      state = { state: "agreed" };
      break;
    case "confirm":
      step.kind = "confirmed";
      state = { state: "met", on: e.state.state === "delivered" ? (deliveredOn(e) ?? today) : today };
      break;
    case "miss":
      step.kind = "missed";
      step.note = optional("note", "The note", move.note);
      state = { state: "notMet" };
      break;
    case "explain": {
      step.kind = "explained";
      step.note = needed("note", "What happened", move.note);
      const because = move.because;
      if (because?.kind === "expectation") {
        const found = context.cause && context.cause.id === because.expectation ? context.cause : null;
        if (!found) add("because", `There is no expectation ${because.expectation}.`);
        else if (!isParentOf(e, found)) add("because", `${because.expectation} is not a sub-expectation of ${e.id}.`);
      } else if (because?.kind === "decision" && !context.decisionExists) {
        add("because", `There is no decision ${because.decision}.`);
      }
      step.because = because;
      state = e.state;
      break;
    }
    case "withdraw":
      step.kind = "withdrawn";
      step.note = optional("reason", "The reason", move.reason);
      state = { state: "withdrawn" };
      break;
  }

  if (problems.length) throw invalid(problems);
  return { ...e, state, due, exchange: [...e.exchange, step], version: e.version + 1, updatedAt: step.at };
}

// ---------------------------------------------------------------------------
// The tree of sub-expectations (trace.rs).
// ---------------------------------------------------------------------------

/** Core's `Trouble::is_risk`: a date that moved is no risk by itself. */
function isRisk(trouble: Trouble): boolean {
  return trouble !== "dateMoved";
}

/** Core's `Tree::troubles`: what is wrong with `child`, seen from the expectation it serves. */
export function troublesOf(child: Expectation, parent: Expectation | null, today: string): Trouble[] {
  const troubles: Trouble[] = [];
  switch (ownStanding(child, today)) {
    case "late":
      troubles.push("late");
      break;
    case "notMet":
      troubles.push("notMet");
      break;
    case "metLate":
      troubles.push("metLate");
      break;
    case "declined":
      troubles.push("declined");
      break;
    case "unanswered":
      if (today > child.due) troubles.push("neverAgreed");
      break;
  }
  if (child.state.state === "withdrawn") return troubles;
  if (child.due > child.firstDue) troubles.push("dateMoved");
  if (parent && isOpen(child) && child.due > parent.due) troubles.push("dueAfterParent");
  return troubles;
}

/** Core's `Tree`: a set of expectations, looked at together. */
export class Tree {
  private readonly byId = new Map<ExpectationId, Expectation>();
  private readonly below = new Map<ExpectationId, Expectation[]>();

  constructor(all: readonly Expectation[]) {
    for (const e of all) this.byId.set(e.id, e);
    for (const e of all) {
      if (!e.parent) continue;
      const list = this.below.get(e.parent) ?? [];
      list.push(e);
      this.below.set(e.parent, list);
    }
    for (const list of this.below.values()) {
      list.sort((a, b) => (a.due < b.due ? -1 : a.due > b.due ? 1 : numberOf(a.id) - numberOf(b.id)));
    }
  }

  get(id: ExpectationId): Expectation | null {
    return this.byId.get(id) ?? null;
  }

  /** The sub-expectations of `id`, soonest date first. */
  children(id: ExpectationId): Expectation[] {
    return this.below.get(id) ?? [];
  }

  /** How far below a root `id` is: 0 for a root. Stops at `MAX_TRACE_DEPTH`. */
  depth(id: ExpectationId): number {
    let depth = 0;
    let at = this.get(id);
    while (at?.parent && depth < MAX_TRACE_DEPTH) {
      depth += 1;
      at = this.get(at.parent);
    }
    return depth;
  }

  private troubleBeneath(e: Expectation, today: string, depth: number, risksOnly: boolean, seen: Set<ExpectationId>): boolean {
    if (depth >= MAX_TRACE_DEPTH) return false;
    return this.children(e.id).some((child) => {
      if (seen.has(child.id)) return false;
      seen.add(child.id);
      return (
        troublesOf(child, e, today).some((trouble) => !risksOnly || isRisk(trouble)) ||
        this.troubleBeneath(child, today, depth + 1, risksOnly, seen)
      );
    });
  }

  /** How `id` is doing with what it depends on taken into account: on track by itself, at risk when something beneath is in trouble. */
  standing(id: ExpectationId, today: string): Standing | null {
    const e = this.get(id);
    if (!e) return null;
    const own = ownStanding(e, today);
    if (own === "onTrack" && this.troubleBeneath(e, today, 0, true, new Set())) return "atRisk";
    return own;
  }

  /** Follows `id` down to why it is late or was not met. null when the tree does not hold it. */
  trace(id: ExpectationId, today: string): Trace | null {
    const root = this.get(id);
    if (!root) return null;
    const trace: Trace = { of: root.id, steps: [], causes: [], decisions: [], truncated: false };
    this.walk(root, null, false, 0, today, new Set([root.id]), trace);
    return trace;
  }

  /** Answers whether it, or something beneath it, is where it slipped. */
  private walk(e: Expectation, parent: Expectation | null, named: boolean, depth: number, today: string, seen: Set<ExpectationId>, trace: Trace): boolean {
    const troubles = troublesOf(e, depth === 0 ? null : parent, today);
    const namedBelow: ExpectationId[] = [];
    const explanations: Explanation[] = e.exchange
      .filter((step) => step.kind === "explained")
      .map((step) => {
        const because: Cause | null = step.because;
        if (because?.kind === "expectation") namedBelow.push(because.expectation);
        else if (because?.kind === "decision" && !trace.decisions.includes(because.decision)) trace.decisions.push(because.decision);
        return { by: step.by, at: step.at, note: step.note ?? "", because, ...(step.setByAgent && { setByAgent: step.setByAgent }) };
      });
    const step: TraceStep = {
      expectation: e.id,
      depth,
      what: e.what,
      expectedBy: e.expectedBy,
      expectedOf: e.expectedOf,
      due: e.due,
      firstDue: e.firstDue,
      standing: this.standing(e.id, today) ?? ownStanding(e, today),
      daysLate: daysLate(e, today),
      troubles,
      named,
      explanations,
    };
    trace.steps.push(step);

    // A date the two agreed to move is shown, and is never where it slipped.
    const atFault = troubles.some(isRisk);
    let causeBeneath = false;
    for (const child of this.children(e.id)) {
      const isNamed = namedBelow.includes(child.id);
      const follow = isNamed || troublesOf(child, e, today).length > 0 || this.troubleBeneath(child, today, depth + 1, false, new Set());
      if (!follow || seen.has(child.id)) continue;
      seen.add(child.id);
      if (depth + 1 >= MAX_TRACE_DEPTH) {
        trace.truncated = true;
        continue;
      }
      if (this.walk(child, e, isNamed, depth + 1, today, seen, trace)) causeBeneath = true;
    }
    if (atFault && !causeBeneath) trace.causes.push(e.id);
    return atFault || causeBeneath;
  }
}

// ---------------------------------------------------------------------------
// The view (api/expectations.rs).
// ---------------------------------------------------------------------------

/** Core's `ExpectationView::of`. */
export function expectationViewOf(e: Expectation, tree: Tree, viewer: Login, now: number): ExpectationView {
  const today = dayOf(now);
  return {
    expectation: e,
    standing: tree.standing(e.id, today) ?? ownStanding(e, today),
    daysLate: daysLate(e, today),
    waitsOn: waitsOn(e),
    responseOverdue: responseOverdue(e, now),
    criticalForMe: isCriticalFor(e, viewer, now),
    subExpectations: tree.children(e.id).map((child) => child.id),
    moves: movesFor(e, viewer, now),
  };
}

/** Core's `Team::problems`. */
export function teamProblems(team: Team): Problem[] {
  const problems: Problem[] = [];
  if (!team.title.trim()) problems.push({ field: "title", message: "The team's title is empty." });
  else tooLong(problems, "title", "The team's title", team.title, MAX_NAME_CHARS);
  if (team.members.length > MAX_TEAM_MEMBERS) {
    problems.push({ field: "members", message: `There are ${team.members.length} members; the most is ${MAX_TEAM_MEMBERS}.` });
  }
  team.members.forEach((member, index) => {
    if (team.members.slice(0, index).some((earlier) => same(earlier, member))) {
      problems.push({ field: `members[${index}]`, message: `${member} is listed twice.` });
    }
  });
  return problems;
}
